//! The Settings page: the "Close to tray" switch, the cache-management
//! buttons (all caches, artwork, resolve), and the song-recognition
//! section: output and microphone pickers (WASAPI device names, blank =
//! system default) and the AudD fallback key. Every choice persists in
//! settings.json through the settings store.

use egui::{Align, Layout, UiBuilder, Vec2};

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::components::switch::switch;

/// The section heading size (the tokens' section size).
const SECTION_SIZE: f32 = 17.0;
/// The pickers' width (device names run long; the dropdown scrolls).
const PICKER_WIDTH: f32 = 240.0;

/// Which device side a picker edits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Output,
    Input,
}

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
    // The device list is a few ms of WASAPI walking; walk it once per
    // page visit, then only on the refresh click.
    if app.audio_devices.is_none() {
        app.refresh_audio_devices();
    }
    device_picker(
        ui,
        palette,
        app,
        Side::Output,
        "Output device for recognition",
    );
    ui.add_space(10.0);
    device_picker(ui, palette, app, Side::Input, "Microphone");
    ui.add_space(10.0);
    audd_key_row(ui, palette, app);
    ui.add_space(6.0);
    ui.horizontal(|refresh_row| {
        if theme::pill_button(refresh_row, palette, "Refresh device list", false).clicked() {
            app.refresh_audio_devices();
        }
    });
    ui.add_space(6.0);
    theme::subtle(
        ui,
        palette,
        "Recognition asks Shazam after you click a listen chip; the AudD key only adds a fallback when Shazam has no answer. Loopback windows pause FasTUBE's own playback and resume after.",
    );
}

/// One device picker: the stored name (blank = the system default) with
/// every device the system offers. A name that later vanishes falls
/// back to the default at capture time too.
fn device_picker(
    ui: &mut egui::Ui,
    palette: &Palette,
    app: &mut FastubeApp,
    side: Side,
    title: &str,
) {
    let stored = match side {
        Side::Output => &app.settings.get().recognize_output,
        Side::Input => &app.settings.get().recognize_input,
    }
    .clone();
    let devices = app.audio_devices.clone().unwrap_or_default();
    let (names, default) = match side {
        Side::Output => (devices.outputs, devices.default_output),
        Side::Input => (devices.inputs, devices.default_input),
    };
    let shown = if stored.is_empty() {
        default
            .clone()
            .unwrap_or_else(|| "System default".to_owned())
    } else {
        stored.clone()
    };
    row(
        ui,
        palette,
        title,
        |note_ui| {
            theme::subtle(
                note_ui,
                palette,
                match side {
                    Side::Output => {
                        "What recognition listens to through the speakers (the system's own mix)."
                    }
                    Side::Input => "What recognition listens to through the microphone.",
                },
            );
        },
        |picker_row| {
            let id = egui::Id::NULL.with(match side {
                Side::Output => "recognize-output-picker",
                Side::Input => "recognize-input-picker",
            });
            let mut chosen = stored.clone();
            egui::ComboBox::from_id_salt(id)
                .selected_text(shown)
                .width(PICKER_WIDTH)
                .show_ui(picker_row, |menu| {
                    let default_label = default
                        .clone()
                        .unwrap_or_else(|| "System default".to_owned());
                    if menu
                        .selectable_label(chosen.is_empty(), default_label)
                        .clicked()
                    {
                        chosen.clear();
                    }
                    for name in &names {
                        if menu
                            .selectable_label(chosen.as_str() == name.as_str(), name.clone())
                            .clicked()
                        {
                            chosen = name.clone();
                        }
                    }
                });
            let changed = match side {
                Side::Output => chosen != app.settings.get().recognize_output,
                Side::Input => chosen != app.settings.get().recognize_input,
            };
            if changed {
                app.settings.set(move |s| match side {
                    Side::Output => s.recognize_output = chosen,
                    Side::Input => s.recognize_input = chosen,
                });
            }
        },
    );
}

/// The AudD fallback key: a free audd.io token, blank means off.
fn audd_key_row(ui: &mut egui::Ui, palette: &Palette, app: &mut FastubeApp) {
    let mut key = app.settings.get().audd_api_key.clone();
    row(
        ui,
        palette,
        "AudD fallback key",
        |note_ui| {
            theme::subtle(
                note_ui,
                palette,
                "A free API key from audd.io, tried only when Shazam comes up empty. Blank turns the fallback off.",
            );
        },
        |key_row| {
            let edit = egui::TextEdit::singleline(&mut key)
                .hint_text(egui::RichText::new("audd.io key").color(palette.dim))
                .font(theme::regular(13.0))
                .desired_width(PICKER_WIDTH);
            key_row.add(edit);
        },
    );
    if key != app.settings.get().audd_api_key {
        app.settings.set(move |s| s.audd_api_key = key);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_size_is_the_tokens_section() {
        assert_eq!(SECTION_SIZE, 17.0);
        assert_eq!(SECTION_SIZE, crate::tokens::TOKENS.type_.size_section);
    }
}
