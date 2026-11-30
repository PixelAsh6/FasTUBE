//! The Home page: the greeting hero plus a hint line. The real feed
//! shelves land in M5; the hero gives the shell its shape now.

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(40.0);
    theme::text(
        ui,
        greeting(),
        theme::bold(TOKENS.type_.size_greeting),
        palette.text,
    );
    ui.add_space(8.0);
    if app.signed_in {
        theme::text(
            ui,
            "Search a song to start, or pick a playlist from the sidebar.",
            theme::regular(TOKENS.type_.size_body),
            palette.secondary,
        );
    } else {
        theme::text(
            ui,
            "Search a song to start listening. Sign in to bring your playlists.",
            theme::regular(TOKENS.type_.size_body),
            palette.secondary,
        );
    }
    ui.add_space(24.0);
    // The feed shelves arrive in M5.
    theme::subtle(ui, palette, "Your mix and recommendations arrive in M5.");
}

/// The hour-aware greeting. std has no local-timezone API, so the hour is
/// UTC; a proper local greeting rides the OS-integration milestone (M7).
fn greeting() -> String {
    let hour = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| (since.as_secs() / 3600) % 24)
        .unwrap_or(12);
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_greeting_is_one_of_four() {
        let g = super::greeting();
        assert!(
            [
                "Good morning",
                "Good afternoon",
                "Good evening",
                "Good night"
            ]
            .contains(&g.as_str()),
            "unexpected greeting {g}"
        );
    }
}
