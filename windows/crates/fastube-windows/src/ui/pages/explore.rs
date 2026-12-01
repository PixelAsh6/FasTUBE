//! The Explore page: the moods & genres tile grid with the
//! new-releases row stacked under it (the spec's order). The same
//! content is the signed-out home page's body, so `content` is shared.

use egui::{Color32, Sense, vec2};

use crate::app::FastubeApp;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::card_strip::shelf_strip;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(12.0);
    theme::text(ui, "Explore", theme::semibold(22.0), palette.text);
    ui.add_space(12.0);
    content(app, ui, palette);
}

/// The explore content: moods & genres tiles, then the new-releases
/// row. Shared with the signed-out home page. Both lists clone out of
/// the app first: the tiles and cards need the whole app (they
/// navigate and play), so the state borrows must end first.
pub fn content(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    app.ensure_moods();
    app.ensure_new_releases();

    moods_grid(app, ui, palette);

    ui.add_space(16.0);
    let albums = app.new_releases.clone();
    match albums {
        Some(albums) => {
            // The strip lays the shared card model out: the release cards
            // project onto it (artist/year subtitle, ready to open).
            let cards: Vec<fastube_core::models::MediaCard> = albums
                .iter()
                .map(fastube_core::models::MediaCard::from)
                .collect();
            shelf_strip(app, ui, palette, "New releases", &cards);
        }
        None if app.new_releases_pending => loading_line(ui, palette, "Loading new releases..."),
        None => {}
    }
}

/// The moods & genres tile grid: accent-washed squircle tiles; a click
/// opens the mood's playlist list (its own route, so back returns
/// here).
fn moods_grid(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let moods = app.moods.clone();
    match moods {
        Some(moods) if moods.is_empty() => {
            theme::subtle(ui, palette, "No moods and genres listed right now.");
        }
        Some(moods) => {
            theme::section_title(ui, palette, "Moods & genres");
            ui.add_space(8.0);
            let per_row = ((ui.available_width() + 12.0) / (TILE_MIN_WIDTH + 12.0))
                .floor()
                .max(1.0) as usize;
            egui::Grid::new("moods-grid")
                .spacing(vec2(12.0, 12.0))
                .show(ui, |grid| {
                    for group in moods.chunks(per_row) {
                        for mood in group {
                            mood_tile(app, grid, palette, &mood.title, &mood.params);
                        }
                        grid.end_row();
                    }
                });
        }
        None if app.moods_pending => loading_line(ui, palette, "Loading moods & genres..."),
        None => {
            theme::subtle(
                ui,
                palette,
                "Moods & genres could not load. Refresh retries.",
            );
        }
    }
}

/// One mood tile: a squircle with the accent wash over the surface, the
/// title centered-left, hover brightening (the ambient rule).
fn mood_tile(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    params: &str,
) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(TILE_MIN_WIDTH, TILE_HEIGHT), Sense::click());
    let response = response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title));
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            palette.ambient_active_hover()
        } else {
            palette.ambient_active()
        };
        ui.painter()
            .rect_filled(rect, f32::from(TOKENS.radius.card), fill);
        ui.painter().text(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            theme::semibold(13.0),
            Color32::WHITE,
        );
    }
    theme::focus_ring(ui, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        app.nav.go(Route::Mood(params.to_owned(), title.to_owned()));
    }
}

fn loading_line(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        theme::spinner(row, 16.0, palette.accent);
        theme::subtle(row, palette, label);
    });
    ui.add_space(6.0);
}

const TILE_MIN_WIDTH: f32 = 168.0;
const TILE_HEIGHT: f32 = 64.0;
