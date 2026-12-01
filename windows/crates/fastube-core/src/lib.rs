//! FasTUBE domain core, platform-agnostic: no UI, no Windows APIs, no Android.
//! Everything here must compile for Windows, Android and the watch.
//!
//! Modules land with their milestones (see HANDOVER.md): catalog (InnerTube),
//! engine (yt-dlp), library (SQLite), lyrics, downloads, session. M1 landed
//! the catalog ([`innertube`]), its domain types ([`models`]) and the local
//! library ([`library`]); M2 lands the resolve engine ([`engine`]), its
//! resolve cache ([`cache`]) and the byte-range stream reader
//! ([`http_source`]); M3 lands the signed-in session ([`session`]).

pub mod cache;
pub mod engine;
pub mod http_source;
pub mod innertube;
pub mod library;
pub mod models;
pub mod recognize;
pub mod resolver;
pub mod session;

/// Placeholder so the crate has a public item before M1 lands.
pub const APP_NAME: &str = "FasTUBE";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("innertube: {0}")]
    Innertube(String),
    #[error("extractor: {0}")]
    Extractor(String),
    #[error("yt-dlp not found: {0}")]
    YtDlpNotFound(String),
    #[error("db: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    #[test]
    fn name_is_set() {
        assert_eq!(super::APP_NAME, "FasTUBE");
    }
}
