//! FasTUBE domain core, platform-agnostic: no UI, no Windows APIs, no Android.
//! Everything here must compile for Windows, Android and the watch.
//!
//! Modules land with their milestones (see HANDOVER.md): catalog (InnerTube),
//! engine (yt-dlp), library (SQLite), lyrics, downloads, session.

/// Placeholder so the crate has a public item before M1 lands.
pub const APP_NAME: &str = "FasTUBE";

#[cfg(test)]
mod tests {
    #[test]
    fn name_is_set() {
        assert_eq!(super::APP_NAME, "FasTUBE");
    }
}
