//! Read + Seek over an HTTP audio stream using byte-range requests, so
//! rodio/symphonia can decode and seek a remote m4a stream directly from the
//! blocking decode thread.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

const CHUNK: u64 = 256 * 1024;

fn io_err(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

pub struct HttpReader {
    client: Arc<reqwest::blocking::Client>,
    url: String,
    pos: u64,
    len: Option<u64>,
    buf: Vec<u8>,
    buf_start: u64,
}

impl HttpReader {
    pub fn new(client: Arc<reqwest::blocking::Client>, url: impl Into<String>) -> Self {
        Self {
            client,
            url: url.into(),
            pos: 0,
            len: None,
            buf: Vec::new(),
            buf_start: 0,
        }
    }

    fn get(&self, at: u64) -> std::io::Result<reqwest::blocking::Response> {
        // Always send Range: servers answer 206 with Content-Range, which
        // carries the total length even before any body byte is read.
        let resp = self
            .client
            .get(&self.url)
            .header(reqwest::header::RANGE, format!("bytes={at}-"))
            .send()
            .map_err(io_err)?
            .error_for_status()
            .map_err(io_err)?;
        Ok(resp)
    }

    fn read_total(&self, resp: &reqwest::blocking::Response) -> Option<u64> {
        resp.headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|cr| cr.rsplit('/').next())
            .and_then(|t| t.trim().parse::<u64>().ok())
    }

    fn fetch(&mut self, at: u64) -> std::io::Result<()> {
        let resp = self.get(at)?;
        if self.len.is_none() {
            self.len = self.read_total(&resp);
        }
        let mut buf = Vec::with_capacity(CHUNK as usize);
        resp.take(CHUNK).read_to_end(&mut buf)?;
        if buf.is_empty() {
            return Err(io_err("empty range response"));
        }
        tracing::debug!(at, bytes = buf.len(), first = ?buf.iter().take(4).collect::<Vec<_>>(), "http chunk");
        self.buf_start = at;
        self.buf = buf;
        Ok(())
    }

    /// Total stream length, discovered lazily: rodio/symphonia seek to End
    /// before reading anything, so length must be resolvable without a prior
    /// read.
    fn resolve_len(&mut self) -> std::io::Result<u64> {
        if let Some(l) = self.len {
            return Ok(l);
        }
        let resp = self.get(0)?;
        let len = self
            .read_total(&resp)
            .ok_or_else(|| io_err("server did not report stream length"))?;
        self.len = Some(len);
        Ok(len)
    }
}

impl Read for HttpReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.len.is_some_and(|l| self.pos >= l) {
            return Ok(0);
        }
        if !(self.pos >= self.buf_start && self.pos < self.buf_start + self.buf.len() as u64) {
            self.fetch(self.pos)?;
        }
        let offset = (self.pos - self.buf_start) as usize;
        let n = (self.buf.len() - offset).min(out.len());
        out[..n].copy_from_slice(&self.buf[offset..offset + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpReader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => self.resolve_len()? as i64 + d,
        };
        self.pos = pos.max(0) as u64;
        Ok(self.pos)
    }
}
