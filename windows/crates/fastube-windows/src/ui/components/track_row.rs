//! The track list row, at the tokens' metrics: 44px tall, a 40px rounded
//! thumbnail, the title in white over a gray artist line, the duration
//! right-aligned in tabular numerals, hover raise, and the playing row
//! tinted by the accent. Row mechanics ported from TubeFast; the
//! geometry comes from the tokens (the TubeFast row was 56px with a
//! number column - that column does not apply here).

use egui::{Align, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::cover::CoverStore;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::util::format_duration_secs;
use fastube_core::models::Track;

pub struct TrackRow<'a> {
    pub track: &'a Track,
    /// The track the player is on (the row tints toward the accent).
    pub current: bool,
    /// The player is actively playing it.
    pub playing: bool,
}

/// Draws one row; answers clicks anywhere on it (play intent).
pub fn track_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &CoverStore,
    row: TrackRow<'_>,
) -> egui::Response {
    let width = ui.available_width();
    let height = TOKENS.layout.row_height;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let hovered = response.hovered() || response.has_focus();
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().clone();
        if row.current {
            // The playing row: the accent quietly tinted over the surface.
            painter.rect_filled(
                rect,
                egui::CornerRadius::same(TOKENS.radius.card as u8),
                theme::blend(palette.surface, palette.accent, 0.16),
            );
        } else if hovered {
            painter.rect_filled(
                rect,
                egui::CornerRadius::same(TOKENS.radius.card as u8),
                palette.surface_hover,
            );
        }
        let cy = rect.center().y;
        let left = rect.left() + 8.0;

        // Thumbnail: 40px, the tokens' cover radius.
        let cover_rect = Rect::from_min_size(
            pos2(left, cy - TOKENS.layout.thumb_list / 2.0),
            Vec2::splat(TOKENS.layout.thumb_list),
        );
        crate::cover::paint_cover(
            ui,
            palette,
            covers,
            Some(row.track.video_id.as_str()),
            cover_rect,
            f32::from(TOKENS.radius.thumb),
            Icon::Music,
        );

        // Title block: two stacked lines starting after the cover column.
        let text_left = cover_rect.right() + 12.0;
        let right_reserved = rect.right() - (56.0 + 8.0);
        let text_rect = Rect::from_min_max(
            pos2(text_left, cy - 16.0),
            pos2(right_reserved.max(text_left + 40.0), cy + 16.0),
        );
        let mut text_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text_ui.spacing_mut().item_spacing = vec2(6.0, 1.0);
        text_ui.spacing_mut().interact_size.y = 16.0;
        let title_color = if row.current {
            palette.accent
        } else {
            palette.text
        };
        theme::text(
            &mut text_ui,
            &row.track.title,
            theme::medium(14.0),
            title_color,
        );
        let artist_color = if hovered || row.current {
            palette.secondary
        } else {
            palette.dim
        };
        theme::text(
            &mut text_ui,
            &row.track.author,
            theme::regular(12.5),
            artist_color,
        );

        // Duration, right-aligned. Inter's figures sit on a fixed tabular
        // grid, so durations line up in columns without a separate face.
        let duration_anchor = rect.right() - 8.0;
        painter.text(
            pos2(duration_anchor, cy),
            egui::Align2::RIGHT_CENTER,
            format_duration_secs(row.track.duration_secs),
            theme::regular(12.5),
            if row.current {
                palette.accent
            } else {
                palette.secondary
            },
        );

        // The now-playing marker at the row's left edge.
        if row.current && row.playing {
            theme::paint_icon(
                ui,
                Icon::Music,
                Rect::from_center_size(pos2(rect.right() - 8.0 - 14.0, cy), Vec2::splat(14.0)),
                14.0,
                palette.accent,
            );
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{} by {}", row.track.title, row.track.author),
        )
    });
    theme::focus_ring(ui, &response);
    response
}
