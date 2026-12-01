//! Playback: rodio owns the default output stream, symphonia decodes (via
//! rodio's `Decoder`). Ported from TubeFast's audio module onto the stock
//! rodio stack; the fastframe device tracking (output-device picker,
//! reopen on change) is not in M4.

use std::sync::Arc;
use std::time::Duration;

use rodio::source::Source;

use fastube_core::http_source::HttpReader;

#[derive(Debug, Clone, Default)]
pub struct PlaybackStatus {
    pub playing: bool,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub video_id: Option<String>,
}

/// Owns the output stream and the current sink. UI-thread only; decoding
/// happens on the sink's audio thread.
pub struct Player {
    stream: rodio::OutputStream,
    sink: Option<rodio::Sink>,
    volume: f32,
    track_len: Option<Duration>,
    video_id: Option<String>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(old) = self.sink.take() {
            old.stop();
        }
    }
}

impl Player {
    /// Opens the default output device.
    pub fn open() -> Result<Self, String> {
        let stream = rodio::OutputStreamBuilder::open_default_stream()
            .map_err(|e| format!("audio output: {e}"))?;
        Ok(Self {
            stream,
            sink: None,
            volume: 1.0,
            track_len: None,
            video_id: None,
        })
    }

    pub fn play(
        &mut self,
        client: Arc<reqwest::blocking::Client>,
        video_id: &str,
        stream_url: &str,
    ) -> Result<(), String> {
        if let Some(old) = self.sink.take() {
            old.stop();
        }
        let sink = rodio::Sink::connect_new(self.stream.mixer());
        sink.set_volume(self.volume);
        // The read-ahead filler keeps a multi-MB window of the stream in
        // memory ahead of the decoder, so the callback thread never
        // blocks on the byte-range reader's network refills (the
        // split-second dips every 10-30 s). Reads that still underrun
        // log a warning; seeks stay in-place and instant.
        let reader = crate::readahead::ReadAhead::new(HttpReader::new(client, stream_url));
        let decoder = rodio::Decoder::new(std::io::BufReader::with_capacity(64 * 1024, reader))
            .map_err(|e| format!("decode: {e:?}"))?;
        self.track_len = decoder.total_duration();
        sink.append(decoder);
        sink.play();
        self.sink = Some(sink);
        self.video_id = Some(video_id.to_string());
        Ok(())
    }

    pub fn pause(&mut self) {
        if let Some(s) = &self.sink {
            s.pause();
        }
    }

    /// Un-pauses (the recognition window's resume). A drained or empty
    /// sink stays quiet.
    pub fn resume(&mut self) {
        if let Some(s) = &self.sink {
            s.play();
        }
    }

    pub fn toggle(&mut self) -> bool {
        let Some(s) = &self.sink else {
            return false;
        };
        if s.is_paused() {
            s.play();
            true
        } else {
            s.pause();
            false
        }
    }

    pub fn stop(&mut self) {
        if let Some(old) = self.sink.take() {
            old.stop();
        }
        self.track_len = None;
        self.video_id = None;
    }

    /// True when the sink has no sources left (track drained, nothing queued
    /// after it) - a Play press should then reload the current track.
    pub fn drained(&self) -> bool {
        self.sink.as_ref().is_none_or(|s| s.empty())
    }

    /// Seek, resuming playback if the track was playing before the jump:
    /// a failed or mid-decode seek must not leave the sink paused.
    pub fn seek(&mut self, to: Duration) {
        let Some(s) = &self.sink else {
            return;
        };
        let was_playing = !s.empty() && !s.is_paused();
        let _ = s.try_seek(to);
        if was_playing {
            s.play();
        }
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        if let Some(s) = &self.sink {
            s.set_volume(self.volume);
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn status(&self) -> PlaybackStatus {
        let sink = self.sink.as_ref();
        PlaybackStatus {
            playing: sink.is_some_and(|s| !s.empty() && !s.is_paused()),
            position: sink.map(|s| s.get_pos()).unwrap_or_default(),
            duration: self.track_len,
            video_id: self.video_id.clone(),
        }
    }
}
