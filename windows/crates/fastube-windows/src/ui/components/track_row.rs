//! The track list row, at the tokens' metrics: a 40px rounded thumbnail,
//! the title in white over a gray artist line, a right cluster (the
//! duration and the now-playing marker) that hugs the text block, hover
//! raise, and the playing row tinted by the accent. The M4.5 spec adds
//! the hover play overlay (a dimmed art plus a play disc while hovered,
//! click still plays the row) and the inline resolving spinner. Row
//! mechanics ported from TubeFast; the geometry comes from the tokens.

use egui::{Align, Color32, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::cover::CoverStore;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::util::format_duration_secs;
use fastube_core::models::Track;

/// The compact row's height (the search page's Songs column).
pub const COMPACT_ROW_HEIGHT: f32 = 36.0;

/// The fixed gap between the text block and its right cluster (duration,
/// now-playing marker): the "hug the title" verdict's modest spacing.
const CLUSTER_GAP: f32 = 16.0;
/// The row width the cluster may need at its widest (the gap, a tabular
/// duration, the marker, and the row's right inset). A title that runs
/// this wide truncates against the window instead of the raw edge, so
/// the cluster always fits; a shorter title pulls the cluster in.
const CLUSTER_WINDOW: f32 = 88.0;
/// The gap between the duration and the now-playing marker.
const MARKER_GAP: f32 = 8.0;
/// The now-playing marker's icon size.
const MARKER_SIZE: f32 = 14.0;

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
        // Row hover play (the round-5 verdict): the art dims slightly and
        // a plain white triangle at 80% opacity stands over it - no disc
        // behind it. (The frosted disc is the best-match card's own
        // language; plain rows take the bare glyph.) Paint only: the art
        // overlay is not a separate hit target, the whole row plays.
        if hovered {
            painter.rect_filled(
                cover_rect,
                egui::CornerRadius::same(f32::from(TOKENS.radius.thumb) as u8),
                Color32::from_black_alpha(70),
            );
            theme::paint_icon(
                ui,
                Icon::PlayFilled,
                cover_rect,
                thumb * 0.55,
                Color32::from_white_alpha(204),
            );
        }

        // Title block: two stacked lines starting after the cover column.
        // The block ends one cluster window short of the row's edge, so a
        // truncating title stops where the cluster still fits.
        let text_left = cover_rect.right() + 12.0;
        let right_reserved = rect.right() - CLUSTER_WINDOW;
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
        let title = theme::text(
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
        let artist = theme::text(
            &mut text_ui,
            &row.track.author,
            theme::regular(title_size - 1.5),
            artist_color,
        );

        // The right cluster hugs the text: it starts one fixed gap past
        // whatever the title and artist lines actually used (the labels
        // elide inside the reserved window, so a long title parks the
        // cluster at the window's edge while a short one pulls it in).
        // Ragged right edge, nothing pinned to the row's far side.
        let text_right = title.rect.right().max(artist.rect.right()).max(text_left);
        let mut cluster_x = text_right + CLUSTER_GAP;

        // Duration first in the cluster; the resolving spinner takes its
        // place while the keep-playing swap waits for the new stream.
        // Inter's figures sit on a fixed tabular grid, so durations line
        // up in columns without a separate face.
        if row.resolving {
            let mut spinner_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        pos2(cluster_x, cy - 8.0),
                        vec2(18.0, 16.0),
                    ))
                    .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
            );
            theme::spinner(&mut spinner_ui, 14.0, palette.accent);
            cluster_x += 18.0;
        } else if row.show_duration && row.track.duration_secs > 0 {
            let duration_color = if row.current {
                palette.accent
            } else {
                palette.secondary
            };
            let duration = painter.layout_no_wrap(
                format_duration_secs(row.track.duration_secs),
                theme::regular(12.5),
                duration_color,
            );
            let duration_size = duration.size();
            painter.galley(
                pos2(cluster_x, cy - duration_size.y / 2.0),
                duration,
                duration_color,
            );
            cluster_x += duration_size.x;
        }

        // The now-playing marker rides the cluster's tail (it used to pin
        // to the row's far edge; nothing pins there any more).
        if row.current && row.playing && !row.compact {
            cluster_x += MARKER_GAP;
            theme::paint_icon(
                ui,
                Icon::Music,
                Rect::from_center_size(
                    pos2(cluster_x + MARKER_SIZE / 2.0, cy),
                    Vec2::splat(MARKER_SIZE),
                ),
                MARKER_SIZE,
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
