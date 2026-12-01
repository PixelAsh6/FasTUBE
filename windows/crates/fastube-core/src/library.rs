use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::Result;
use crate::models::{DownloadRecord, DownloadState, Track};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS tracks (
    video_id      TEXT PRIMARY KEY,
    title         TEXT NOT NULL,
    author        TEXT NOT NULL,
    duration_secs INTEGER NOT NULL,
    thumbnail_url TEXT,
    is_music      INTEGER NOT NULL DEFAULT 0,
    added_at_secs INTEGER NOT NULL,
    play_count    INTEGER NOT NULL DEFAULT 0,
    liked         INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS playlists (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name            TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at_secs INTEGER NOT NULL,
    updated_at_secs INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id   INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    video_id      TEXT NOT NULL REFERENCES tracks(video_id) ON DELETE CASCADE,
    position      REAL NOT NULL,
    added_at_secs INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, video_id)
);
CREATE INDEX IF NOT EXISTS idx_playlist_pos ON playlist_tracks(playlist_id, position);
CREATE TABLE IF NOT EXISTS downloads (
    video_id       TEXT PRIMARY KEY REFERENCES tracks(video_id) ON DELETE CASCADE,
    state          TEXT NOT NULL,
    path           TEXT,
    format         TEXT,
    progress       REAL NOT NULL DEFAULT 0,
    error          TEXT,
    updated_at_secs INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// Library storage: tracks, playlists, downloads, settings. Owns the SQLite
/// schema and migrations; callers never see SQL.
pub struct Library {
    conn: Connection,
}

impl Library {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    // -- tracks ------------------------------------------------------------

    pub fn upsert_track(&self, t: &Track) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tracks (video_id, title, author, duration_secs, thumbnail_url, is_music, added_at_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(video_id) DO UPDATE SET
                title = ?2, author = ?3, duration_secs = ?4,
                thumbnail_url = ?5, is_music = ?6",
            rusqlite::params![
                t.video_id,
                t.title,
                t.author,
                t.duration_secs as i64,
                t.thumbnail_url,
                t.is_music as i64,
                now_secs() as i64
            ],
        )?;
        Ok(())
    }

    pub fn get_track(&self, video_id: &str) -> Result<Option<Track>> {
        let row = self.conn.query_row(
            "SELECT video_id, title, author, duration_secs, thumbnail_url, is_music
             FROM tracks WHERE video_id = ?1",
            rusqlite::params![video_id],
            row_to_track,
        );
        match row {
            Ok(t) => Ok(Some(t)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_liked(&self, video_id: &str, liked: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE tracks SET liked = ?2 WHERE video_id = ?1",
            rusqlite::params![video_id, liked as i64],
        )?;
        Ok(())
    }

    pub fn liked_tracks(&self) -> Result<Vec<Track>> {
        self.query_tracks(
            "SELECT video_id, title, author, duration_secs, thumbnail_url, is_music
                           FROM tracks WHERE liked = 1 ORDER BY added_at_secs DESC",
        )
    }

    /// False for unknown tracks (the like state lives on the tracks row).
    pub fn is_liked(&self, video_id: &str) -> Result<bool> {
        match self.conn.query_row(
            "SELECT liked FROM tracks WHERE video_id = ?1",
            rusqlite::params![video_id],
            |r| r.get::<_, i64>(0),
        ) {
            Ok(v) => Ok(v != 0),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn bump_play(&self, video_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tracks SET play_count = play_count + 1 WHERE video_id = ?1",
            rusqlite::params![video_id],
        )?;
        Ok(())
    }

    // -- playlists ---------------------------------------------------------

    pub fn playlists(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM playlists ORDER BY updated_at_secs DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub fn create_playlist(&self, name: &str) -> Result<i64> {
        let now = now_secs() as i64;
        self.conn.execute(
            "INSERT INTO playlists (name, created_at_secs, updated_at_secs) VALUES (?1, ?2, ?2)",
            rusqlite::params![name, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE playlists SET name = ?2, updated_at_secs = ?3 WHERE id = ?1",
            rusqlite::params![id, name, now_secs() as i64],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Appends (position None) or places at an explicit fractional position.
    /// The track row is upserted first so the foreign key always holds,
    /// even for a track the library has never seen. Returns the final
    /// position.
    pub fn add_to_playlist(
        &self,
        playlist_id: i64,
        track: &Track,
        position: Option<f64>,
    ) -> Result<f64> {
        self.upsert_track(track)?;
        let pos = match position {
            Some(p) => p,
            None => {
                self.conn.query_row(
                    "SELECT COALESCE(MAX(position), 0.0) + 1.0 FROM playlist_tracks WHERE playlist_id = ?1",
                    rusqlite::params![playlist_id],
                    |r| r.get::<_, f64>(0),
                )?
            }
        };
        self.conn.execute(
            "INSERT INTO playlist_tracks (playlist_id, video_id, position, added_at_secs)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(playlist_id, video_id) DO UPDATE SET position = ?3",
            rusqlite::params![playlist_id, track.video_id, pos, now_secs() as i64],
        )?;
        self.conn.execute(
            "UPDATE playlists SET updated_at_secs = ?2 WHERE id = ?1",
            rusqlite::params![playlist_id, now_secs() as i64],
        )?;
        Ok(pos)
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, video_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND video_id = ?2",
            rusqlite::params![playlist_id, video_id],
        )?;
        Ok(())
    }

    pub fn playlist_tracks(&self, playlist_id: i64) -> Result<Vec<(Track, f64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.video_id, t.title, t.author, t.duration_secs, t.thumbnail_url, t.is_music, pt.position
             FROM playlist_tracks pt JOIN tracks t ON t.video_id = pt.video_id
             WHERE pt.playlist_id = ?1 ORDER BY pt.position",
        )?;
        let rows = stmt.query_map(rusqlite::params![playlist_id], |r| {
            Ok((row_to_track(r)?, r.get::<_, f64>(6)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    // -- downloads ---------------------------------------------------------

    pub fn set_download(
        &self,
        video_id: &str,
        state: DownloadState,
        path: Option<&str>,
        format: Option<&str>,
        progress: f32,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO downloads (video_id, state, path, format, progress, error, updated_at_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(video_id) DO UPDATE SET
                state = ?2, path = ?3, format = ?4, progress = ?5, error = ?6, updated_at_secs = ?7",
            rusqlite::params![
                video_id,
                state.as_str(),
                path,
                format,
                progress,
                error,
                now_secs() as i64
            ],
        )?;
        Ok(())
    }

    pub fn get_download(&self, video_id: &str) -> Result<Option<DownloadRecord>> {
        let row = self.conn.query_row(
            "SELECT video_id, state, path, format, progress, error, updated_at_secs
             FROM downloads WHERE video_id = ?1",
            rusqlite::params![video_id],
            row_to_download,
        );
        match row {
            Ok(d) => Ok(Some(d)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn downloads_in(&self, state: DownloadState) -> Result<Vec<DownloadRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT video_id, state, path, format, progress, error, updated_at_secs
             FROM downloads WHERE state = ?1 ORDER BY updated_at_secs",
        )?;
        let rows = stmt.query_map(rusqlite::params![state.as_str()], row_to_download)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    // -- settings ----------------------------------------------------------

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let row = self.conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params![key],
            |r| r.get::<_, String>(0),
        );
        match row {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            rusqlite::params![key, value],
        )?;
        Ok(())
    }

    // -- internals ---------------------------------------------------------

    fn query_tracks(&self, sql: &str) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], row_to_track)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }
}

fn row_to_track(r: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        video_id: r.get(0)?,
        title: r.get(1)?,
        author: r.get(2)?,
        duration_secs: r.get::<_, i64>(3)?.max(0) as u64,
        thumbnail_url: r.get(4)?,
        is_music: r.get::<_, i64>(5)? != 0,
        is_episode: false,
        album_id: None,
        artist_id: None,
        album: None,
    })
}

fn row_to_download(r: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    let state_str: String = r.get(1)?;
    Ok(DownloadRecord {
        video_id: r.get(0)?,
        state: DownloadState::parse(&state_str).unwrap_or(DownloadState::Failed),
        path: r.get(2)?,
        format: r.get(3)?,
        progress: r.get::<_, f64>(4)? as f32,
        error: r.get(5)?,
        updated_at_secs: r.get::<_, i64>(6)?.max(0) as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("fastube-lib-{tag}-{nanos}.db"))
    }

    fn track(id: &str, title: &str) -> Track {
        Track {
            video_id: id.to_string(),
            title: title.to_string(),
            author: "Author".into(),
            duration_secs: 100,
            thumbnail_url: None,
            is_music: false,
            is_episode: false,
            album_id: None,
            artist_id: None,
            album: None,
        }
    }

    #[test]
    fn upsert_and_get_track() {
        let db = temp_db("upsert");
        let lib = Library::open(&db).unwrap();
        lib.upsert_track(&track("vidAAAAAAAA", "One")).unwrap();
        lib.upsert_track(&track("vidAAAAAAAA", "One Renamed"))
            .unwrap();
        let got = lib.get_track("vidAAAAAAAA").unwrap().unwrap();
        assert_eq!(got.title, "One Renamed");
        assert!(lib.get_track("missingXXXXX").unwrap().is_none());
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn likes_and_play_count() {
        let db = temp_db("likes");
        let lib = Library::open(&db).unwrap();
        lib.upsert_track(&track("likeAAAAAAA", "Liked")).unwrap();
        lib.upsert_track(&track("nopeAAAAAAAA", "Not")).unwrap();
        lib.set_liked("likeAAAAAAA", true).unwrap();
        lib.bump_play("likeAAAAAAA").unwrap();
        let liked = lib.liked_tracks().unwrap();
        assert_eq!(liked.len(), 1);
        assert_eq!(liked[0].video_id, "likeAAAAAAA");
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn playlist_append_and_fractional_order() {
        let db = temp_db("playlist");
        let lib = Library::open(&db).unwrap();
        let pid = lib.create_playlist("Mix").unwrap();

        lib.add_to_playlist(pid, &track("p1AAAAAAAAA", "A"), None)
            .unwrap();
        lib.add_to_playlist(pid, &track("p2AAAAAAAAA", "B"), None)
            .unwrap();
        lib.add_to_playlist(pid, &track("p3AAAAAAAAA", "C"), None)
            .unwrap();

        let items = lib.playlist_tracks(pid).unwrap();
        let titles: Vec<_> = items.iter().map(|(t, _)| t.title.as_str()).collect();
        assert_eq!(titles, ["A", "B", "C"]);
        assert_eq!(items[2].1, 3.0);

        // Insert between A and B via a fractional position.
        lib.add_to_playlist(pid, &track("p2AAAAAAAAA", "B"), Some(1.5))
            .unwrap();
        let items = lib.playlist_tracks(pid).unwrap();
        let titles: Vec<_> = items.iter().map(|(t, _)| t.title.as_str()).collect();
        assert_eq!(titles, ["A", "B", "C"]);
        assert!((items[1].1 - 1.5).abs() < f64::EPSILON);

        lib.remove_from_playlist(pid, "p1AAAAAAAAA").unwrap();
        assert_eq!(lib.playlist_tracks(pid).unwrap().len(), 2);
        lib.delete_playlist(pid).unwrap();
        assert!(lib.playlist_tracks(pid).unwrap().is_empty());
        let _ = std::fs::remove_file(db);
    }

    /// Regression: add_to_playlist must upsert the track row itself, so a
    /// track the library has never seen still lands (foreign key holds).
    #[test]
    fn add_to_playlist_upserts_unknown_track() {
        let db = temp_db("fkupsert");
        let lib = Library::open(&db).unwrap();
        let pid = lib.create_playlist("Cold").unwrap();
        let fresh = track("freshAAAAAAA", "Never Upserted");
        lib.add_to_playlist(pid, &fresh, None).unwrap();
        let items = lib.playlist_tracks(pid).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].0.title, "Never Upserted");
        assert!(lib.get_track("freshAAAAAAA").unwrap().is_some());
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn download_lifecycle() {
        let db = temp_db("downloads");
        let lib = Library::open(&db).unwrap();
        lib.upsert_track(&track("dl AAAAAAAA", "Song")).unwrap();
        lib.set_download(
            "dl AAAAAAAA",
            DownloadState::Downloading,
            None,
            Some("m4a"),
            0.4,
            None,
        )
        .unwrap();
        let d = lib.get_download("dl AAAAAAAA").unwrap().unwrap();
        assert_eq!(d.state, DownloadState::Downloading);
        assert!((d.progress - 0.4).abs() < 1e-6);

        lib.set_download(
            "dl AAAAAAAA",
            DownloadState::Done,
            Some("C:/music/Song.m4a"),
            Some("m4a"),
            1.0,
            None,
        )
        .unwrap();
        assert_eq!(lib.downloads_in(DownloadState::Done).unwrap().len(), 1);
        assert_eq!(lib.downloads_in(DownloadState::Pending).unwrap().len(), 0);
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn settings_roundtrip() {
        let db = temp_db("settings");
        let lib = Library::open(&db).unwrap();
        assert!(lib.setting("download_format").unwrap().is_none());
        lib.set_setting("download_format", "native").unwrap();
        lib.set_setting("download_format", "mp3").unwrap();
        assert_eq!(
            lib.setting("download_format").unwrap().as_deref(),
            Some("mp3")
        );
        let _ = std::fs::remove_file(db);
    }
}
