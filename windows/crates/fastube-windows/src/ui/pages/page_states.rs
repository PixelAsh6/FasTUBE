//! The catalog pages' shared waiting / missing states.

use crate::app::FastubeApp;
use crate::theme::{self, Palette};

/// The page's waiting or missing state: the spinner while the fetch is
/// in flight, an honest empty state when it landed nothing (the refresh
/// button retries).
pub(crate) fn loading_or_missing(
    app: &FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    id: &str,
    kind: &str,
) {
    if app.is_page_loading(id) {
        ui.add_space(16.0);
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = 8.0;
            theme::spinner(row, 18.0, palette.accent);
            theme::subtle(row, palette, &format!("Loading {kind}..."));
        });
    } else {
        ui.add_space(16.0);
        theme::text(
            ui,
            "Nothing found here",
            theme::semibold(17.0),
            palette.text,
        );
        ui.add_space(4.0);
        theme::subtle(
            ui,
            palette,
            "The page came back empty or the fetch failed. The refresh button retries.",
        );
    }
}

/// The mood page's own waiting state (moods fetch by params, not page
/// id, so the shared page state does not cover them).
pub(crate) fn mood_loading(ui: &mut egui::Ui, palette: &Palette, loading: bool) {
    if loading {
        ui.add_space(16.0);
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = 8.0;
            theme::spinner(row, 18.0, palette.accent);
            theme::subtle(row, palette, "Loading playlists...");
        });
    } else {
        ui.add_space(16.0);
        theme::subtle(ui, palette, "This mood carries no playlists right now.");
    }
}
