use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::Result;
use crate::models::{ResolvedAudio, Track};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Persists resolve results so playback restarts and seeks skip the 1.5-4 s
/// yt-dlp round-trip while the stream URLs are still valid.
pub struct ResolveCache {
    conn: Connection,
}

impl ResolveCache {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS resolve_cache (
                video_id   TEXT PRIMARY KEY,
                track_json TEXT NOT NULL,
                audio_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL
            );",
        )?;
        Ok(Self { conn })
    }

    /// Returns the cached pair only while fresher than `ttl_secs`.
    pub fn get(&self, video_id: &str, ttl_secs: u64) -> Result<Option<(Track, ResolvedAudio)>> {
        let row = self.conn.query_row(
            "SELECT track_json, audio_json, fetched_at FROM resolve_cache WHERE video_id = ?1",
            rusqlite::params![video_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        );
        match row {
            Ok((t, a, fetched)) if fetched + (ttl_secs as i64) > now_secs() as i64 => {
                Ok(Some((serde_json::from_str(&t)?, serde_json::from_str(&a)?)))
            }
            Ok(_) => Ok(None),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn put(&self, track: &Track, audio: &ResolvedAudio) -> Result<()> {
        // Prune entries older than a day to keep the cache small.
        self.conn.execute(
            "DELETE FROM resolve_cache WHERE fetched_at < ?1",
            rusqlite::params![(now_secs().saturating_sub(24 * 3600)) as i64],
        )?;
        self.conn.execute(
            "INSERT INTO resolve_cache (video_id, track_json, audio_json, fetched_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(video_id) DO UPDATE
             SET track_json = ?2, audio_json = ?3, fetched_at = ?4",
            rusqlite::params![
                track.video_id,
                serde_json::to_string(track)?,
                serde_json::to_string(audio)?,
                now_secs() as i64
            ],
        )?;
        Ok(())
    }

    /// Drops every cached resolve (the settings page's cache-management
    /// button). The connection stays open; later resolves refill the
    /// table as they run.
    pub fn clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM resolve_cache", ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("fastube-test-{tag}-{nanos}.db"))
    }

    fn sample(id: &str) -> (Track, ResolvedAudio) {
        let track = Track {
            video_id: id.to_string(),
            title: "Test Track".into(),
            author: "Test Author".into(),
            duration_secs: 180,
            thumbnail_url: Some("https://example.invalid/t.jpg".into()),
            is_music: true,
            is_episode: false,
            album_id: None,
            artist_id: None,
            album: None,
        };
        let audio = ResolvedAudio {
            video_id: id.to_string(),
            stream_url: "https://example.invalid/stream".into(),
            ext: "m4a".into(),
            average_bitrate: 128_000,
            fetched_at_secs: now_secs(),
        };
        (track, audio)
    }

    #[test]
    fn fresh_entry_returns_some() {
        let db = temp_db("fresh");
        let cache = ResolveCache::open(&db).unwrap();
        let (t, a) = sample("abc12345678");
        cache.put(&t, &a).unwrap();
        let got = cache.get("abc12345678", 3600).unwrap().expect("fresh hit");
        assert_eq!(got.0.title, "Test Track");
        assert_eq!(got.1.ext, "m4a");
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn expired_entry_returns_none() {
        let db = temp_db("expired");
        let cache = ResolveCache::open(&db).unwrap();
        let (t, a) = sample("xyz98765432");
        cache.put(&t, &a).unwrap();
        assert!(cache.get("xyz98765432", 0).unwrap().is_none());
        assert!(cache.get("missing00001", 3600).unwrap().is_none());
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn put_overwrites() {
        let db = temp_db("overwrite");
        let cache = ResolveCache::open(&db).unwrap();
        let (t, mut a) = sample("over0000001");
        cache.put(&t, &a).unwrap();
        a.stream_url = "https://example.invalid/new".into();
        cache.put(&t, &a).unwrap();
        let got = cache.get("over0000001", 3600).unwrap().unwrap();
        assert_eq!(got.1.stream_url, "https://example.invalid/new");
        let _ = std::fs::remove_file(db);
    }

    /// The settings page's clear: every entry drops, and the connection
    /// keeps working (later puts land and read back).
    #[test]
    fn clear_drops_every_entry_and_stays_usable() {
        let db = temp_db("clear");
        let cache = ResolveCache::open(&db).unwrap();
        let (t1, a1) = sample("clear000001");
        let (t2, a2) = sample("clear000002");
        cache.put(&t1, &a1).unwrap();
        cache.put(&t2, &a2).unwrap();
        cache.clear().unwrap();
        assert!(cache.get("clear000001", 3600).unwrap().is_none());
        assert!(cache.get("clear000002", 3600).unwrap().is_none());
        cache.put(&t1, &a1).unwrap();
        assert!(cache.get("clear000001", 3600).unwrap().is_some());
        let _ = std::fs::remove_file(db);
    }
}
