//! The right drawer: the play queue or the lyrics placeholder, one at a
//! time (the player bar's toggles are exclusive). Width from the tokens
//! (340 default, 300..=720), persisted. The queue lists the queue with
//! the now-playing row on top; the lyrics drawer holds placeholder text
//! until M6.

use egui::{Align, Layout, Margin, Sense, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::settings::Drawer;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::util::format_duration_secs;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let drawer = app.settings.get().drawer;
    if drawer == Drawer::None {
        return;
    }
    let palette = app.palette();
    let width = app.settings.get().drawer_width.clamp(
        TOKENS.layout.drawer_width_min,
        TOKENS.layout.drawer_width_max,
    );
    let panel = egui::Panel::right("drawer")
        .resizable(true)
        .default_size(width)
        .size_range(TOKENS.layout.drawer_width_min..=TOKENS.layout.drawer_width_max)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(palette.window)
                .inner_margin(Margin {
                    left: 12,
                    right: 12,
                    top: 16,
                    bottom: 12,
                }),
        );
    let response = panel.show(ui, |ui| match drawer {
        Drawer::Queue => queue_contents(app, ui, &palette),
        Drawer::Lyrics => lyrics_contents(ui, &palette),
        Drawer::None => {}
    });
    let width = response.response.rect.width();
    if (width - app.settings.get().drawer_width).abs() > 1.0 {
        app.settings.set(|s| s.drawer_width = width);
    }
}

/// The queue: the now-playing row on top, up next below, inside a
/// scroll so a long queue never draws at or past the drawer's bottom
/// edge (rows escaping the panel were the stray-paint report above the
/// player bar). The M5 click split: the body click jumps to that entry,
/// the title opens the album page and the artist line the artist page
/// (when the queued track carries those navigations).
fn queue_contents(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    header(ui, palette, Icon::ListMusic, "Queue");
    ui.add_space(8.0);

    let current_index = app.playback.current;
    let Some(current) = current_index.and_then(|i| app.playback.queue.get(i).cloned()) else {
        theme::subtle(ui, palette, "Nothing queued. Play a song first.");
        return;
    };

    egui::ScrollArea::vertical()
        .id_salt("queue-scroll")
        .show(ui, |ui| {
            theme::subtle(ui, palette, "Now playing");
            ui.add_space(2.0);
            queue_row(ui, palette, app, &current, current_index, true);
            ui.add_space(10.0);
            theme::subtle(ui, palette, "Up next");
            ui.add_space(2.0);

            // The rows clone out of the queue first: the row drawing
            // needs the whole app (the click split navigates), so the
            // queue borrow must end before the rows draw.
            let upcoming: Vec<(usize, fastube_core::models::Track)> = app
                .playback
                .queue
                .iter()
                .enumerate()
                .skip(current_index.map(|c| c + 1).unwrap_or(0))
                .map(|(index, track)| (index, track.clone()))
                .collect();
            let mut rows = 0;
            for (index, track) in &upcoming {
                queue_row(ui, palette, app, track, Some(*index), false);
                rows += 1;
            }
            if rows == 0 {
                theme::subtle(ui, palette, "End of the queue.");
            }
        });
}

/// One queue row. The body click jumps to the entry (the now-playing
/// row restarts nothing); the title/artist overlays open their pages
/// when the queued track carries the ids.
fn queue_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    app: &mut FastubeApp,
    track: &fastube_core::models::Track,
    index: Option<usize>,
    now_playing: bool,
) {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 52.0),
        if index.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let painter = ui.painter();
    if now_playing || response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            palette.surface_hover.gamma_multiply(0.7),
        );
    }
    let art = egui::Rect::from_min_size(pos2(rect.left() + 4.0, cy - 18.0), Vec2::splat(36.0));
    painter.rect_filled(art, 4.0, palette.surface);
    crate::theme::paint_icon(
        ui,
        if now_playing {
            Icon::Music
        } else {
            Icon::ListMusic
        },
        art,
        16.0,
        if now_playing {
            palette.accent
        } else {
            palette.dim
        },
    );
    let text_left = art.right() + 10.0;
    let text_rect = egui::Rect::from_min_max(
        pos2(text_left, cy - 15.0),
        pos2((rect.right() - 44.0).max(text_left + 20.0), cy + 15.0),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    text_ui.spacing_mut().item_spacing.y = 1.0;
    let title = theme::text(
        &mut text_ui,
        &track.title,
        theme::medium(13.5),
        if now_playing {
            palette.accent
        } else {
            palette.text
        },
    );
    let artist = theme::text(
        &mut text_ui,
        &track.author,
        theme::regular(12.0),
        palette.secondary,
    );
    // The click overlays win their pixels over the row's hit target.
    if track.album_id.is_some() {
        let overlay = ui.allocate_rect(title.rect, Sense::click());
        if overlay.clicked()
            && let Some(album_id) = &track.album_id
        {
            app.nav
                .go(crate::state::nav::Route::Album(album_id.clone()));
        }
    }
    if track.artist_id.is_some() {
        let overlay = ui.allocate_rect(artist.rect, Sense::click());
        if overlay.clicked()
            && let Some(artist_id) = &track.artist_id
        {
            app.nav
                .go(crate::state::nav::Route::Artist(artist_id.clone()));
        }
    }
    ui.painter().text(
        pos2(rect.right() - 8.0, cy),
        egui::Align2::RIGHT_CENTER,
        format_duration_secs(track.duration_secs),
        theme::regular(12.0),
        palette.secondary,
    );
    theme::focus_ring(ui, &response);
    if response.clicked()
        && let Some(index) = index
    {
        app.jump_to_queue(index);
    }
}

/// The lyrics drawer's placeholder (the real lyrics land in M6).
fn lyrics_contents(ui: &mut egui::Ui, palette: &Palette) {
    header(ui, palette, Icon::Mic, "Lyrics");
    ui.add_space(16.0);
    theme::text(
        ui,
        "Lyrics land in M6: word-level karaoke through the signed-in session, with an LRCLIB fallback.",
        theme::regular(14.0),
        palette.secondary,
    );
}

fn header(ui: &mut egui::Ui, palette: &Palette, icon: Icon, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let icon_rect = egui::Rect::from_center_size(pos2(rect.left() + 10.0, cy), Vec2::splat(18.0));
    icon.paint_in(ui, icon_rect, 18.0, palette.secondary);
    ui.painter().text(
        pos2(rect.left() + 36.0, cy),
        egui::Align2::LEFT_CENTER,
        label,
        theme::semibold(TOKENS.type_.size_section),
        palette.text,
    );
}
