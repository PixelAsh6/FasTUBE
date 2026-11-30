//! The track list row, at the tokens' metrics: a 40px rounded thumbnail,
//! the title in white over a gray artist line, the duration right-aligned
//! in tabular numerals, hover raise, and the playing row tinted by the
//! accent. The M4.5 spec adds the hover play overlay (a dimmed art plus a
//! play disc while hovered, click still plays the row) and the inline
//! resolving spinner. Row mechanics ported from TubeFast; the geometry
//! comes from the tokens.

use egui::{Align, Color32, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::cover::CoverStore;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::util::format_duration_secs;
use fastube_core::models::Track;

/// The compact row's height (the search page's Songs column).
pub const COMPACT_ROW_HEIGHT: f32 = 36.0;

pub struct TrackRow<'a> {
    pub track: &'a Track,
    /// The track the player is on (the row tints toward the accent).
    pub current: bool,
    /// The player is actively playing it.
    pub playing: bool,
    /// A resolve for this row is in flight (an inline spinner stands in
    /// for the duration until the swap).
    pub resolving: bool,
    /// The compact row of the search page's Songs column.
    pub compact: bool,
    /// Rows whose API duration is 0 (some videos) hide the label.
    pub show_duration: bool,
}

impl<'a> TrackRow<'a> {
    /// The plain list row, everything at the M4 defaults.
    pub fn plain(track: &'a Track, current: bool, playing: bool) -> Self {
        Self {
            track,
            current,
            playing,
            resolving: false,
            compact: false,
            show_duration: true,
        }
    }
}

/// Draws one row; answers clicks anywhere on it (play intent).
pub fn track_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &CoverStore,
    row: TrackRow<'_>,
) -> egui::Response {
    let width = ui.available_width();
    let height = if row.compact {
        COMPACT_ROW_HEIGHT
    } else {
        TOKENS.layout.row_height
    };
    let thumb = if row.compact {
        TOKENS.layout.thumb_list * 0.8
    } else {
        TOKENS.layout.thumb_list
    };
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
            // The round-4 verdict: hovers carry the ambient accent, never
            // grey, and the text stays white over the wash.
            painter.rect_filled(
                rect,
                egui::CornerRadius::same(TOKENS.radius.card as u8),
                palette.ambient_hover(),
            );
        }
        let cy = rect.center().y;
        let left = rect.left() + 8.0;

        // Thumbnail: rounded, the tokens' cover radius.
        let cover_rect = Rect::from_min_size(pos2(left, cy - thumb / 2.0), Vec2::splat(thumb));
        crate::cover::paint_cover(
            ui,
            palette,
            covers,
            Some(row.track.video_id.as_str()),
            cover_rect,
            f32::from(TOKENS.radius.thumb),
            Icon::Music,
        );
        // Row hover play (the M4.5 spec): the art dims slightly and a
        // play disc sits over it - the accent disc, a step brighter than
        // the accent, with the player bar's dark ink glyph (the round-4
        // verdict: no grey discs). Paint only: the art overlay is not a
        // separate hit target, the whole row plays.
        if hovered {
            painter.rect_filled(
                cover_rect,
                egui::CornerRadius::same(f32::from(TOKENS.radius.thumb) as u8),
                Color32::from_black_alpha(70),
            );
            let disc = thumb * 0.66;
            painter.circle_filled(cover_rect.center(), disc / 2.0, palette.accent_hover);
            theme::paint_icon(
                ui,
                Icon::PlayFilled,
                cover_rect,
                disc * 0.5,
                palette.on_accent,
            );
        }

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
        let line_gap = if row.compact { 4.0 } else { 6.0 };
        text_ui.spacing_mut().item_spacing = vec2(line_gap, 1.0);
        text_ui.spacing_mut().interact_size.y = 16.0;
        let title_size = if row.compact { 13.0 } else { 14.0 };
        let title_color = if row.current {
            palette.accent
        } else {
            palette.text
        };
        theme::text(
            &mut text_ui,
            &row.track.title,
            theme::medium(title_size),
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
            theme::regular(title_size - 1.5),
            artist_color,
        );

        // Duration, right-aligned; the resolving spinner takes its place
        // while the keep-playing swap waits for the new stream. Inter's
        // figures sit on a fixed tabular grid, so durations line up in
        // columns without a separate face.
        let duration_anchor = rect.right() - 8.0;
        if row.resolving {
            let mut spinner_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_center_size(
                        pos2(duration_anchor - 9.0, cy),
                        Vec2::splat(18.0),
                    ))
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            theme::spinner(&mut spinner_ui, 14.0, palette.accent);
        } else if row.show_duration && row.track.duration_secs > 0 {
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
        }

        // The now-playing marker at the row's left edge.
        if row.current && row.playing && !row.compact {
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
