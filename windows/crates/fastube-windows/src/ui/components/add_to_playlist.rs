//! The add-to-playlist picker: the popup the track row's + button
//! opens. The "New playlist" field sits at the top (create seeds the
//! picker's track into the fresh playlist), the account playlists list
//! below (click adds); the row that is receiving the track words its
//! progress, the last completed one words "Added".

use egui::{Align, Layout, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// The popup's content width (the picker frame sets the same).
pub const PICKER_WIDTH: f32 = 280.0;

/// The picker rows' squircle radius (the shared cover token).
const ROW_RADIUS: f32 = 12.0;

/// The picker body inside the row's popup: playlists list with the
/// "New playlist" field on top. Runs every frame the popup is open.
pub fn picker_contents(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, video_id: &str) {
    new_playlist_field(app, ui, palette, video_id);
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    if app.playlists_loading() {
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = 8.0;
            theme::spinner(row, 14.0, palette.accent);
            theme::subtle(row, palette, "Loading playlists...");
        });
        return;
    }
    if app.playlists.is_empty() {
        theme::subtle(
            ui,
            palette,
            "No playlists yet: name one above to create it.",
        );
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("add-to-playlist-scroll")
        .max_height(240.0)
        .show(ui, |list| {
            let playlists = app.playlists.clone();
            for playlist in &playlists {
                playlist_row(app, list, palette, playlist, video_id);
            }
        });
}

/// The "New playlist" field + create pill. Enter in the field creates
/// too. Creating seeds the picker's track into the fresh playlist.
fn new_playlist_field(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, video_id: &str) {
    let mut create_requested = false;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        let mut title = std::mem::take(&mut app.new_playlist_title);
        let field_width = PICKER_WIDTH - 92.0;
        let edit = egui::TextEdit::singleline(&mut title)
            .hint_text(egui::RichText::new("New playlist name").color(palette.dim))
            .font(theme::regular(13.0))
            .desired_width(field_width);
        let response = row.add(edit);
        if response.lost_focus() && row.input(|input| input.key_pressed(egui::Key::Enter)) {
            create_requested = true;
        }
        if theme::pill_button(row, palette, "Create", true).clicked() {
            create_requested = true;
        }
        app.new_playlist_title = title;
    });
    if create_requested {
        let title = app.new_playlist_title.clone();
        app.create_playlist(title, Some(video_id.to_owned()));
    }
}

/// One playlist row: squircle cover, title, count; the row receiving
/// the track shows its spinner, the last completed one shows "Added".
fn playlist_row(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    playlist: &fastube_core::models::PlaylistSummary,
    video_id: &str,
) {
    let adding = app.is_adding_to(&playlist.id, video_id);
    let added = app.last_added.as_ref() == Some(&(playlist.id.to_owned(), video_id.to_owned()));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("Add to {}", playlist.title),
        )
    });
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                f32::from(TOKENS.radius.cover),
                palette.ambient_hover(),
            );
        }
        let cy = rect.center().y;
        let art = egui::Rect::from_min_size(pos2(rect.left() + 4.0, cy - 15.0), Vec2::splat(30.0));
        crate::cover::paint_cover(
            ui,
            palette,
            &app.covers,
            Some(playlist.id.as_str()),
            art,
            ROW_RADIUS,
            Icon::ListMusic,
        );
        let text_left = art.right() + 10.0;
        let mut text_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    pos2(text_left, cy - 15.0),
                    pos2(rect.right() - 64.0, cy + 15.0),
                ))
                .layout(Layout::top_down(Align::Min)),
        );
        text_ui.spacing_mut().item_spacing.y = 0.0;
        theme::text(
            &mut text_ui,
            &playlist.title,
            theme::medium(13.0),
            palette.text,
        );
        if playlist.count > 0 {
            theme::text(
                &mut text_ui,
                format!("{} tracks", playlist.count),
                theme::regular(11.0),
                palette.dim,
            );
        }
        // The right slot: spinner while this row is receiving the track,
        // a quiet "Added" for the one that just took it.
        if adding {
            let mut spinner_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(
                        pos2(rect.right() - 58.0, cy - 9.0),
                        pos2(rect.right() - 8.0, cy + 9.0),
                    ))
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            theme::spinner(&mut spinner_ui, 14.0, palette.accent);
        } else if added {
            ui.painter().text(
                pos2(rect.right() - 8.0, cy),
                egui::Align2::RIGHT_CENTER,
                "Added",
                theme::medium(11.5),
                palette.accent,
            );
        }
    }
    theme::focus_ring(ui, &response);
    if response.clicked() {
        app.add_to_playlist(playlist.id.clone(), video_id.to_owned());
    }
}
