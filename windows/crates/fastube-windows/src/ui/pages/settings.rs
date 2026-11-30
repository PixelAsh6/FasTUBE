//! The Settings page: the "Close to tray" switch, the cache-management
//! buttons (all caches, artwork, resolve), and the disabled
//! song-recognition device rows (they wire up in the recognition
//! milestone, with device pickers). Every toggle persists in
//! settings.json through the settings store.

use egui::{Align, Layout, UiBuilder, Vec2, pos2};

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::components::switch::switch;

/// The section heading size (the tokens' section size).
const SECTION_SIZE: f32 = 17.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(12.0);
    theme::text(ui, "Settings", theme::semibold(22.0), palette.text);
    ui.add_space(16.0);

    // Close to tray: the title bar's X hides to the notification area
    // instead of exiting, and playback keeps going. Off by default.
    let mut close_to_tray = app.settings.get().close_to_tray;
    row(
        ui,
        palette,
        "Close to tray",
        |note_ui| {
            theme::subtle(
                note_ui,
                palette,
                "Keep FasTUBE running in the notification area when the window closes. Playback continues.",
            );
        },
        |row| {
            switch(row, palette, &mut close_to_tray);
        },
    );
    if close_to_tray != app.settings.get().close_to_tray {
        app.settings.set(|s| s.close_to_tray = close_to_tray);
    }

    ui.add_space(24.0);
    theme::text(
        ui,
        "Cache management",
        theme::semibold(SECTION_SIZE),
        palette.text,
    );
    ui.add_space(8.0);
    // The sweep-all button first, then one per cache type (the round-6
    // verdict): the disk cover art and the resolve database. In-memory
    // state deliberately survives the session.
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        if theme::pill_button(row, palette, "Clear all caches", true).clicked() {
            app.clear_artwork_cache();
            app.clear_resolve_cache();
        }
        if theme::pill_button(row, palette, "Clear artwork cache", false).clicked() {
            app.clear_artwork_cache();
        }
        if theme::pill_button(row, palette, "Clear resolve cache", false).clicked() {
            app.clear_resolve_cache();
        }
    });
    ui.add_space(6.0);
    theme::subtle(
        ui,
        palette,
        "Frees the disk copies (cover art, resolved streams). Playback state keeps for this session.",
    );

    ui.add_space(24.0);
    theme::text(
        ui,
        "Song recognition",
        theme::semibold(SECTION_SIZE),
        palette.text,
    );
    ui.add_space(8.0);
    disabled_row(ui, palette, "Output device for recognition");
    disabled_row(ui, palette, "Microphone");
    ui.add_space(6.0);
    theme::subtle(ui, palette, "Both arrive with song recognition.");
}

/// One settings row: title and note on the left, a control on the right.
fn row(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    note: impl FnOnce(&mut egui::Ui),
    trailing: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 16.0;
        let text_width = (row.available_width() - 60.0).max(120.0);
        let text_rect =
            egui::Rect::from_min_size(row.cursor().left_top(), Vec2::new(text_width, 44.0));
        let mut text_ui = row.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text_ui.spacing_mut().item_spacing.y = 2.0;
        theme::text(&mut text_ui, title, theme::medium(14.0), palette.text);
        note(&mut text_ui);
        trailing(row);
    });
}

/// A disabled placeholder row: dim title, the milestone note, and an
/// inert switch-shaped pill on the right.
fn disabled_row(ui: &mut egui::Ui, palette: &Palette, title: &str) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 16.0;
        let text_width = (row.available_width() - 100.0).max(120.0);
        let text_rect =
            egui::Rect::from_min_size(row.cursor().left_top(), Vec2::new(text_width, 40.0));
        let mut text_ui = row.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text_ui.spacing_mut().item_spacing.y = 2.0;
        theme::text(&mut text_ui, title, theme::medium(14.0), palette.dim);
        theme::text(
            &mut text_ui,
            "Coming with song recognition",
            theme::regular(12.0),
            palette.dim.gamma_multiply(0.8),
        );

        // The switch-shaped pill, inert and dimmed.
        let pill_rect = egui::Rect::from_center_size(
            pos2(row.max_rect().right() - 22.0, row.max_rect().center().y),
            Vec2::new(44.0, 24.0),
        );
        let painter = row.painter();
        painter.rect_filled(
            pill_rect,
            pill_rect.height() / 2.0,
            palette.surface.gamma_multiply(0.6),
        );
        painter.circle_filled(
            pos2(pill_rect.left() + 12.0, pill_rect.center().y),
            8.0,
            palette.dim.gamma_multiply(0.5),
        );
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_section_size_is_the_tokens_section() {
        assert_eq!(super::SECTION_SIZE, 17.0);
        assert_eq!(
            super::SECTION_SIZE,
            crate::tokens::TOKENS.type_.size_section
        );
    }
}
