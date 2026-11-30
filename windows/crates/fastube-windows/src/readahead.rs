//! Read-ahead buffer between the HTTP byte-range source and the decoder.
//!
//! rodio decodes on the audio callback thread; a decode read that hits
//! the network (the byte-range reader refilling) blocks the callback and
//! playback audibly dips. This module moves every network read onto a
//! dedicated filler thread: it keeps a multi-megabyte window of the
//! stream buffered ahead of the decoder position, and the decoder's
//! reads are served straight from memory. A read that still catches up
//! with the network fill (an underrun) waits and is counted with a
//! `tracing` warning, so playback logs tell a stutter apart from a
//! buffer that never fills.
//!
//! Seeking stays instant: `seek` only repositions and drops the buffer,
//! never touches the network; the filler refetches from the new
//! position in the background. The total stream length is resolved once
//! by the filler at startup, so the decoder's `seek(End)` probes answer
//! from memory too.

use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fastube_core::http_source::HttpReader;

/// The buffer's target size (the spec's 8 MB start). A 160 kbps stream
/// runs about seven minutes of audio through 8 MB, so the filler thread
/// wakes a handful of times per song.
pub const CAPACITY: usize = 8 * 1024 * 1024;
/// One fill step, sized to the byte-range reader's own chunk: one range
/// request per wake-up at full rate.
const CHUNK_BYTES: usize = 256 * 1024;
/// Compaction point: consumed bytes left behind the read position
/// before the buffer front is trimmed.
const COMPACT_BELOW: usize = 1024 * 1024;
/// A read waits this long for the fill before it fails honestly
/// instead of hanging the audio callback forever.
const UNDERRUN_LIMIT: Duration = Duration::from_secs(30);
/// Minimum spacing between underrun warnings (one per episode plus a
/// slow-drip line while a stall lasts).
const UNDERRUN_LOG_INTERVAL: Duration = Duration::from_secs(5);
/// How long a `seek(End)` waits for the filler's length probe.
const LEN_WAIT_LIMIT: Duration = Duration::from_secs(10);
/// The idle filler's poll (it also waits on the condvar; this bounds
/// how long a stop flag can go unnoticed).
const FILLER_POLL: Duration = Duration::from_millis(500);

/// What the decoder sees: `Read + Seek` over the shared buffer.
pub struct ReadAhead {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    signal: Condvar,
}

#[derive(Default)]
struct State {
    /// Buffered bytes starting at the stream offset `buffer_pos`.
    buffer: Vec<u8>,
    buffer_pos: u64,
    /// The decoder's logical position (what reads and seeks serve).
    read_pos: u64,
    /// Total stream length, resolved by the filler at startup.
    len: Option<u64>,
    /// Every byte up to `len` (or the stream's end) is in the buffer.
    eof: bool,
    /// The fill failed and nothing buffered remains; reads surface it.
    failed: Option<String>,
    /// A seek landed: the filler must drop everything and refill from
    /// here (the buffer is already cleared).
    refill_from: Option<u64>,
    /// Set on drop: the filler exits at its next check.
    stop: bool,
    /// A read is waiting for the fill (underrun episode tracking).
    underrunning: bool,
    last_underrun: Option<Instant>,
}

impl Shared {
    /// Locks the state, surviving a poisoned mutex (a panic in one
    /// thread must not take playback down with it).
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Waits (holding the lock, released inside the condvar wait) until the
/// filler has resolved the stream length. `End` seeks need it, and the
/// decoder's format probe issues one before anything else. Returns the
/// length and the guard back.
fn wait_for_len<'a>(
    shared: &Shared,
    mut st: MutexGuard<'a, State>,
) -> std::io::Result<(u64, MutexGuard<'a, State>)> {
    let deadline = Instant::now() + LEN_WAIT_LIMIT;
    while st.len.is_none() {
        if st.stop {
            return Err(io_err("read-ahead stopped"));
        }
        if let Some(msg) = st.failed.clone() {
            return Err(io_err(&msg));
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(io_err(
                "the stream length was never resolved by the fill thread",
            ));
        }
        let timeout = LEN_WAIT_LIMIT.min(deadline - now);
        let (guard, _) = shared
            .signal
            .wait_timeout(st, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        st = guard;
    }
    let len = st.len.expect("just waited for it");
    Ok((len, st))
}

impl ReadAhead {
    /// Buffers `reader` (the byte-range source) through a filler thread.
    pub fn new(reader: HttpReader) -> Self {
        Self::from_reader(reader, CAPACITY)
    }

    /// The generic core; tests feed a `Cursor` so the state machine is
    /// verified without a network.
    fn from_reader<R: Read + Seek + Send + 'static>(reader: R, capacity: usize) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            signal: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("fastube-readahead".into())
            .spawn(move || filler_loop(reader, worker, capacity))
            .expect("spawn the read-ahead fill thread");
        Self { shared }
    }
}

fn io_err(msg: &str) -> std::io::Error {
    std::io::Error::other(msg.to_owned())
}

/// The filler thread: keeps the buffer topped up ahead of the decoder.
fn filler_loop<R: Read + Seek + Send>(mut reader: R, shared: Arc<Shared>, capacity: usize) {
    // Resolve the total length once (a headers-only probe on the range
    // reader), so decoder `seek(End)` probes never block on the network.
    let total = reader.seek(SeekFrom::End(0)).ok();
    {
        let mut st = shared.lock();
        st.len = total;
        shared.signal.notify_all();
    }
    loop {
        // Wait until there is something to fill: room in the buffer, a
        // pending reposition, or a state change worth re-checking.
        let mut st = shared.lock();
        loop {
            if st.stop {
                return;
            }
            if st.refill_from.is_some() {
                break;
            }
            let buffered = st.buffer.len();
            let at_end = st
                .len
                .is_some_and(|len| st.buffer_pos + buffered as u64 >= len);
            if st.eof || at_end || st.failed.is_some() || buffered >= capacity {
                // Nothing to do until the decoder consumes, a seek
                // lands, or the stop flag turns up.
                let (guard, _) = shared
                    .signal
                    .wait_timeout(st, FILLER_POLL)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                st = guard;
                continue;
            }
            break;
        }
        if st.stop {
            return;
        }
        if let Some(pos) = st.refill_from.take() {
            // The seek already cleared the buffer and moved buffer_pos;
            // nothing else to undo here.
            debug_assert_eq!(st.buffer_pos, pos);
        }
        let at = st.buffer_pos + st.buffer.len() as u64;
        drop(st);

        let chunk = fetch_chunk(&mut reader, at, CHUNK_BYTES);

        let mut st = shared.lock();
        if st.stop {
            return;
        }
        if st.refill_from.take().is_some() {
            // A seek landed while the chunk was on the wire: the buffer
            // was repositioned under it, so this chunk is stale.
            continue;
        }
        match chunk {
            Ok(bytes) if bytes.is_empty() => {
                st.eof = true;
                shared.signal.notify_all();
            }
            Ok(bytes) => {
                st.buffer.extend_from_slice(&bytes);
                if st
                    .len
                    .is_some_and(|len| st.buffer_pos + st.buffer.len() as u64 >= len)
                {
                    st.eof = true;
                }
                st.underrunning = false;
                shared.signal.notify_all();
            }
            Err(e) => {
                if st.len.is_some_and(|len| at >= len) {
                    // A tail range answered with an error at or after
                    // the end: the stream is drained.
                    st.eof = true;
                } else {
                    st.failed = Some(e.to_string());
                }
                shared.signal.notify_all();
            }
        }
    }
}

/// Reads up to `max` bytes of the stream at absolute offset `at`.
fn fetch_chunk<R: Read + Seek>(reader: &mut R, at: u64, max: usize) -> std::io::Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(at))?;
    let mut chunk = Vec::with_capacity(max);
    reader.take(max as u64).read_to_end(&mut chunk)?;
    Ok(chunk)
}

fn log_underrun(st: &mut State, buffered: usize) {
    let now = Instant::now();
    let should_log = !st.underrunning
        || st
            .last_underrun
            .is_none_or(|at| now.duration_since(at) >= UNDERRUN_LOG_INTERVAL);
    if should_log {
        tracing::warn!(
            read_pos = st.read_pos,
            buffered,
            "read-ahead underrun: decode caught up with the network fill"
        );
        st.last_underrun = Some(now);
    }
    st.underrunning = true;
}

impl Read for ReadAhead {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + UNDERRUN_LIMIT;
        let mut st = self.shared.lock();
        loop {
            if st.stop {
                return Err(io_err("read-ahead stopped"));
            }
            let buffered = st.buffer.len() as u64;
            let buffer_end = st.buffer_pos + buffered;
            if st.read_pos >= st.buffer_pos && st.read_pos < buffer_end {
                let offset = (st.read_pos - st.buffer_pos) as usize;
                let n = (buffered as usize - offset).min(out.len());
                out[..n].copy_from_slice(&st.buffer[offset..offset + n]);
                st.read_pos += n as u64;
                let consumed = (st.read_pos - st.buffer_pos) as usize;
                if consumed >= COMPACT_BELOW {
                    st.buffer.drain(..consumed);
                    st.buffer_pos += consumed as u64;
                }
                self.shared.signal.notify_all();
                return Ok(n);
            }
            // Nothing buffered at the read position.
            if st.len.is_some_and(|len| st.read_pos >= len) {
                return Ok(0);
            }
            if st.eof && st.refill_from.is_none() {
                return Ok(0);
            }
            if let Some(msg) = st.failed.clone() {
                return Err(io_err(&msg));
            }
            if Instant::now() >= deadline {
                return Err(io_err(
                    "read-ahead stalled: the network fill never caught up",
                ));
            }
            log_underrun(&mut st, buffered as usize);
            let (guard, _) = self
                .shared
                .signal
                .wait_timeout(st, Duration::from_secs(1))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st = guard;
        }
    }
}

impl Seek for ReadAhead {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let mut st = self.shared.lock();
        if st.stop {
            return Err(io_err("read-ahead stopped"));
        }
        let target = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => st.read_pos as i64 + d,
            SeekFrom::End(d) => {
                let (len, guard) = wait_for_len(&self.shared, st)?;
                st = guard;
                len as i64 + d
            }
        };
        if target < 0 {
            return Err(io_err("seek before the start of the stream"));
        }
        let pos = target as u64;
        st.read_pos = pos;
        st.underrunning = false;
        // Inside the buffered range (a small backward seek, which the
        // decoder's parsers do all the time): keep the buffer, reposition
        // only. Anything else: drop the buffer and have the filler
        // refetch from the new offset. Either way no network happens
        // here, so the sink's in-place seek stays instant.
        let buffer_end = st.buffer_pos + st.buffer.len() as u64;
        let inside = st.refill_from.is_none() && st.buffer_pos <= pos && pos < buffer_end;
        if !inside {
            st.buffer.clear();
            st.buffer_pos = pos;
            st.eof = false;
            st.failed = None;
            st.refill_from = Some(pos);
        }
        self.shared.signal.notify_all();
        Ok(pos)
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        let mut st = self.shared.lock();
        st.stop = true;
        self.shared.signal.notify_all();
        // The filler thread is detached: it notices the flag at its next
        // check and exits; if it is mid-fetch, that fetch completes
        // first. Nothing joins it (matching the jobs thread pattern).
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic pseudo-stream: byte i holds `i % 251`.
    fn pattern_stream(len: usize) -> std::io::Cursor<Vec<u8>> {
        let data = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        std::io::Cursor::new(data)
    }

    fn read_exact_n(source: &mut ReadAhead, n: usize) -> Vec<u8> {
        let mut out = vec![0u8; n];
        let mut filled = 0;
        while filled < n {
            let read = source.read(&mut out[filled..]).expect("read");
            assert!(read > 0, "read-ahead returned EOF early at {filled}");
            filled += read;
        }
        out
    }

    #[test]
    fn reads_serve_the_fill_from_the_start() {
        let mut source = ReadAhead::from_reader(pattern_stream(1024 * 1024), 64 * 1024);
        let bytes = read_exact_n(&mut source, 5000);
        assert_eq!(bytes[0], 0);
        assert_eq!(bytes[4999], (4999 % 251) as u8);
    }

    #[test]
    fn seek_then_read_lands_on_the_new_position() {
        let mut source = ReadAhead::from_reader(pattern_stream(1024 * 1024), 64 * 1024);
        let _ = read_exact_n(&mut source, 1000);
        source
            .seek(SeekFrom::Start(500_000))
            .expect("seek to the middle");
        let bytes = read_exact_n(&mut source, 300);
        assert_eq!(bytes[0], (500_000 % 251) as u8);
        assert_eq!(bytes[299], ((500_000 + 299) % 251) as u8);
    }

    #[test]
    fn eof_is_zero_read_at_the_end() {
        let mut source = ReadAhead::from_reader(pattern_stream(4096), 64 * 1024);
        source.seek(SeekFrom::Start(4096)).expect("seek to end");
        let mut out = [0u8; 16];
        assert_eq!(source.read(&mut out).expect("eof read"), 0);
    }

    #[test]
    fn end_seeks_answer_from_the_resolved_length() {
        let mut source = ReadAhead::from_reader(pattern_stream(4096), 64 * 1024);
        source.seek(SeekFrom::End(-10)).expect("seek from end");
        let bytes = read_exact_n(&mut source, 10);
        assert_eq!(bytes[0], ((4096 - 10) % 251) as u8);
        // And the stream is over.
        let mut out = [0u8; 4];
        assert_eq!(source.read(&mut out).expect("eof read"), 0);
    }

    #[test]
    fn relative_seek_tracks_the_read_position() {
        let mut source = ReadAhead::from_reader(pattern_stream(1024 * 1024), 64 * 1024);
        let _ = read_exact_n(&mut source, 100);
        source.seek(SeekFrom::Current(50)).expect("relative seek");
        let bytes = read_exact_n(&mut source, 5);
        assert_eq!(bytes[0], (150 % 251) as u8);
    }

    #[test]
    fn a_small_backward_seek_rereads_the_same_bytes() {
        let mut source = ReadAhead::from_reader(pattern_stream(1024 * 1024), 64 * 1024);
        let first = read_exact_n(&mut source, 1000);
        source.seek(SeekFrom::Current(-500)).expect("backward seek");
        let again = read_exact_n(&mut source, 500);
        assert_eq!(&first[500..], &again[..], "the rewound bytes match");
    }

    #[test]
    fn a_read_past_the_stop_flag_fails_instead_of_hanging() {
        let mut source = ReadAhead::from_reader(pattern_stream(1024 * 1024), 64 * 1024);
        // Simulate the Drop path without dropping: reads must fail, not
        // block, once the stop flag is set and the buffer runs dry.
        {
            let shared = source.shared.clone();
            let mut st = shared.lock();
            st.stop = true;
        }
        assert!(
            source.seek(SeekFrom::Start(900_000)).is_err(),
            "a stopped seek errors"
        );
        let mut out = [0u8; 8];
        assert!(source.read(&mut out).is_err(), "stopped reads error");
    }
}
