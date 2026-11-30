//! The Search page: the result list. The query drives from the top bar's
//! field (debounced); a spinner stands in while results are in flight.

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::components::track_row::{TrackRow, track_row};

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(16.0);
    let query = app.nav.search_text.clone();
    if query.trim().is_empty() {
        theme::text(
            ui,
            "Search YouTube Music",
            theme::semibold(22.0),
            palette.text,
        );
        ui.add_space(6.0);
        theme::subtle(ui, palette, "Type in the field above. Results land here.");
        return;
    }

    if app.search_pending() {
        ui.add_space(8.0);
        theme::spinner(ui, 18.0, palette.accent);
        ui.add_space(4.0);
        theme::subtle(ui, palette, "Searching...");
        // Results from the previous query still show below the spinner.
    }

    let songs = app.visible_songs();
    if songs.is_empty() {
        if !app.search_pending() {
            ui.add_space(8.0);
            theme::text(ui, "Nothing found", theme::semibold(17.0), palette.text);
            ui.add_space(4.0);
            theme::subtle(ui, palette, "Try a different query.");
        }
        return;
    }

    let current_id = app.current_video_id();
    let playing = app.player.as_ref().is_some_and(|p| p.status().playing);
    for track in &songs {
        let row = TrackRow {
            track,
            current: current_id.as_deref() == Some(track.video_id.as_str()),
            playing,
        };
        let response = track_row(ui, palette, &app.covers, row);
        if response.clicked() {
            let track = track.clone();
            app.play_track(track);
        }
    }
}
