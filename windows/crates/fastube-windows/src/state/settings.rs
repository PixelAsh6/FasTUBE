//! Persistent per-machine settings: one JSON file, tolerant of missing and
//! unknown keys (ported from TubeFast's settings store, trimmed to the M4
//! surface: volume, last page, drawer width, dynamic accent).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::state::nav::Route;
use crate::tokens::TOKENS;

/// Written through only after this much quiet, so slider drags do not spam
/// the disk.
const FLUSH_DEBOUNCE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Dynamic album-art accent (the palette engine). Off = the fixed
    /// fallback purple.
    #[serde(default = "default_true")]
    pub dynamic_accent: bool,
    /// 0.0..=1.0.
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// The right drawer's width (queue/lyrics share the edge).
    #[serde(default = "default_drawer_width")]
    pub drawer_width: f32,
    /// Which drawer is open, if either: "queue", "lyrics", or none.
    #[serde(default)]
    pub drawer: Drawer,
    /// The page the app closed on.
    #[serde(default)]
    pub last_page: String,
    /// The title bar's close hides to the tray instead of exiting (only
    /// while the tray exists). Off: close really exits.
    #[serde(default)]
    pub close_to_tray: bool,
    /// The sidebar collapsed to its 64 px rail.
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// Song recognition: the capture device names. Empty string = the
    /// system default; a vanished name falls back to the default too.
    #[serde(default)]
    pub recognize_output: String,
    #[serde(default)]
    pub recognize_input: String,
    /// The AudD.io fallback key (a free one from audd.io). Blank =
    /// the fallback is off.
    #[serde(default)]
    pub audd_api_key: String,
}

/// Which right-hand drawer shows, one at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drawer {
    #[default]
    None,
    Queue,
    Lyrics,
}

fn default_true() -> bool {
    true
}

fn default_volume() -> f32 {
    0.8
}

fn default_drawer_width() -> f32 {
    TOKENS.layout.drawer_width_default
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dynamic_accent: true,
            volume: default_volume(),
            drawer_width: default_drawer_width(),
            drawer: Drawer::None,
            last_page: String::new(),
            close_to_tray: false,
            sidebar_collapsed: false,
            recognize_output: String::new(),
            recognize_input: String::new(),
            audd_api_key: String::new(),
        }
    }
}

pub struct SettingsStore {
    settings: Settings,
    path: PathBuf,
    dirty: bool,
    last_edit: Option<Instant>,
}

impl SettingsStore {
    /// Loads from `path`; a missing or unreadable file falls back to
    /// defaults rather than failing the launch.
    pub fn load(path: PathBuf) -> Self {
        let settings = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            settings,
            path,
            dirty: false,
            last_edit: None,
        }
    }

    /// `%LOCALAPPDATA%/FasTUBE-rework/settings.json`.
    pub fn default_path() -> Option<PathBuf> {
        data_dir().map(|d| d.join("settings.json"))
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Mutates the settings and marks them dirty.
    pub fn set(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.dirty = true;
        self.last_edit = Some(Instant::now());
    }

    /// Writes when dirty and the debounce has elapsed. Answers whether it
    /// wrote; a failed write stays dirty for the next frame.
    pub fn maybe_flush(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        if self
            .last_edit
            .is_some_and(|at| at.elapsed() < FLUSH_DEBOUNCE)
        {
            return false;
        }
        self.flush()
    }

    /// Writes immediately (shutdown path).
    pub fn flush(&mut self) -> bool {
        let Ok(json) = serde_json::to_vec_pretty(&self.settings) else {
            return false;
        };
        let Some(parent) = self.path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_err() || std::fs::rename(&tmp, &self.path).is_err() {
            return false;
        }
        self.dirty = false;
        true
    }
}

/// The app's data directory: `%LOCALAPPDATA%/FasTUBE-rework`.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("FasTUBE-rework"))
}

/// Persists the route across runs.
pub fn route_setting(route: &Route) -> String {
    route.key().to_owned()
}

pub fn route_from_setting(key: &str) -> Route {
    Route::from_key(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_in(path: PathBuf) -> SettingsStore {
        SettingsStore::load(path)
    }

    #[test]
    fn settings_round_trip_through_the_file() {
        let path = std::env::temp_dir().join(format!("fastube-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = store_in(path.clone());
        store.set(|s| {
            s.dynamic_accent = false;
            s.drawer_width = 300.0;
            s.last_page = "search".into();
        });
        assert!(store.flush());

        let reloaded = store_in(path.clone());
        assert!(!reloaded.get().dynamic_accent);
        assert!((reloaded.get().drawer_width - 300.0).abs() < 0.01);
        assert_eq!(reloaded.get().last_page, "search");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_partial_file_keeps_its_values_and_defaults_the_rest() {
        let path =
            std::env::temp_dir().join(format!("fastube-partial-{}.json", std::process::id()));
        std::fs::write(&path, br#"{"volume": 0.37}"#).expect("write partial settings");
        let store = store_in(path.clone());
        assert!((store.get().volume - 0.37).abs() < 0.001);
        assert!(store.get().dynamic_accent, "unset fields take defaults");
        assert_eq!(store.get().drawer, Drawer::None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_file_is_quiet_defaults() {
        let path =
            std::env::temp_dir().join(format!("fastube-missing-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = store_in(path);
        assert_eq!(store.get(), &Settings::default());
    }

    #[test]
    fn drawer_width_defaults_to_the_token() {
        let settings = Settings::default();
        assert!((settings.drawer_width - TOKENS.layout.drawer_width_default).abs() < 0.01);
    }

    #[test]
    fn close_really_exits_and_the_sidebar_starts_expanded() {
        let settings = Settings::default();
        assert!(!settings.close_to_tray, "close-to-tray is off by default");
        assert!(!settings.sidebar_collapsed);
        // The round trip carries both through the file.
        let path =
            std::env::temp_dir().join(format!("fastube-restyle-{}.json", std::process::id()));
        let mut store = store_in(path.clone());
        store.set(|s| {
            s.close_to_tray = true;
            s.sidebar_collapsed = true;
        });
        assert!(store.flush());
        let reloaded = store_in(path.clone());
        assert!(reloaded.get().close_to_tray);
        assert!(reloaded.get().sidebar_collapsed);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn routes_survive_the_settings_round_trip() {
        let key = route_setting(&Route::Explore);
        assert_eq!(route_from_setting(&key), Route::Explore);
    }
}
