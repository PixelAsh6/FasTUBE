//! The track list row, at the tokens' metrics: a 40px rounded thumbnail
//! (or a playlist-style ordinal), the title in white over a gray artist
//! line, a right cluster (duration, the add-to-playlist button, the
//! now-playing marker) that hugs the text block, hover raise, and the
//! playing row tinted by the accent. The M5 click split: the body click
//! plays, the title click opens the album page, the artist line click
//! opens the artist page (each only when the row carries that
//! navigation), and the + opens the add-to-playlist picker. Row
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
/// the + button, the now-playing marker): the "hug the title" verdict's
/// modest spacing.
const CLUSTER_GAP: f32 = 16.0;
/// The row width the cluster may need at its widest (the gap, a tabular
/// duration, the + button, the marker, and the row's right inset). A
/// title that runs this wide truncates against the window instead of the
/// raw edge, so the cluster always fits; a shorter title pulls the
/// cluster in.
const CLUSTER_WINDOW: f32 = 108.0;
/// The gap between the duration and the + button.
const MARKER_GAP: f32 = 8.0;
/// The + button's square hit area.
const ADD_SIZE: f32 = 18.0;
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
    /// The 1-based ordinal of a collection page's listing: drawn in the
    /// cover column instead of the thumbnail, the way album pages
    /// number their tracks.
    pub number: Option<u32>,
    /// Whether the + (add to playlist) button renders. Signed-in only;
    /// the picker itself is the caller's (it needs the app).
    pub show_add: bool,
}

/// What one row click meant: the body plays, the title opens the album
/// (when the row carries the browse id), the artist line opens the
/// artist page, and the + toggles the add-to-playlist picker. `None`
/// responses mean the row words no such navigation (or the button is
/// hidden); callers skip them.
pub struct TrackRowClicks {
    pub body: egui::Response,
    pub title: Option<egui::Response>,
    pub artist: Option<egui::Response>,
    pub add: Option<egui::Response>,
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
            number: None,
            show_add: false,
        }
    }

    /// Whether the row can link its title somewhere (the album page).
    fn title_links(&self) -> bool {
        self.track.album_id.is_some()
    }

    /// Whether the row can link its artist line somewhere.
    fn artist_links(&self) -> bool {
        self.track.artist_id.is_some()
    }
}

/// Draws one row; answers the M5 click split through [`TrackRowClicks`].
pub fn track_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &CoverStore,
    row: TrackRow<'_>,
) -> TrackRowClicks {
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
    let mut title_click = None;
    let mut artist_click = None;
    let mut add_click = None;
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

        // Lead column: the ordinal for a numbered listing, else the
        // rounded thumbnail.
        let lead_rect = Rect::from_min_size(pos2(left, cy - thumb / 2.0), Vec2::splat(thumb));
        if let Some(number) = row.number {
            painter.text(
                pos2(lead_rect.center().x, cy),
                egui::Align2::CENTER_CENTER,
                number.to_string(),
                theme::regular(13.0),
                if row.current {
                    palette.accent
                } else {
                    palette.dim
                },
            );
        } else {
            crate::cover::paint_cover(
                ui,
                palette,
                covers,
                Some(row.track.video_id.as_str()),
                lead_rect,
                f32::from(TOKENS.radius.thumb),
                Icon::Music,
            );
            // Row hover play (the round-5 verdict): the art dims slightly
            // and a plain white triangle at 80% opacity stands over it -
            // no disc behind it. (The frosted disc is the best-match
            // card's own language; plain rows take the bare glyph.)
            // Paint only: the art overlay is not a separate hit target,
            // the whole row plays.
            if hovered {
                painter.rect_filled(
                    lead_rect,
                    egui::CornerRadius::same(f32::from(TOKENS.radius.thumb) as u8),
                    Color32::from_black_alpha(70),
                );
                theme::paint_icon(
                    ui,
                    Icon::PlayFilled,
                    lead_rect,
                    thumb * 0.55,
                    Color32::from_white_alpha(204),
                );
            }
        }

        // Title block: two stacked lines starting after the cover column.
        // The block ends one cluster window short of the row's edge, so a
        // truncating title stops where the cluster still fits.
        let text_left = lead_rect.right() + 12.0;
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
        // The artist line doubles as a link when the row navigates to an
        // artist: tinted like a link and underlined on hover.
        let artist_is_link = row.artist_links();
        let artist_color = if row.current {
            palette.accent
        } else if artist_is_link && hovered {
            palette.text
        } else if hovered || row.current {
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

        // The click overlays register after the row's own hit target, so
        // they win the pixels they cover: the title opens the album, the
        // artist line the artist page. Rows without the navigation keep
        // those clicks falling through to the body (play). The overlay's
        // own hover drives the link underline (the label's hover is
        // shadowed by the overlay on those pixels).
        if row.title_links() {
            title_click = Some(overlay_click(ui, title.rect, "album page"));
        }
        if artist_is_link {
            let overlay = overlay_click(ui, artist.rect, "artist page");
            if overlay.hovered() {
                ui.painter().hline(
                    artist.rect.x_range(),
                    artist.rect.bottom() - 1.0,
                    egui::Stroke::new(1.0, artist_color),
                );
            }
            artist_click = Some(overlay);
        }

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

        // The + button (signed-in rows): hover-raised out of the cluster
        // next to the duration; the click toggles the add-to-playlist
        // picker the caller attaches.
        if row.show_add {
            cluster_x += MARKER_GAP;
            let desired =
                Rect::from_min_size(pos2(cluster_x, cy - ADD_SIZE / 2.0), Vec2::splat(ADD_SIZE));
            let add_response = ui.allocate_rect(desired, Sense::click());
            add_response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("Add {} to a playlist", row.track.title),
                )
            });
            let reveal = theme::fade(
                ui.ctx(),
                egui::Id::NULL
                    .with("track-row-add")
                    .with(&row.track.video_id),
                hovered,
                TOKENS.motion.hover_fade_ms,
            );
            if reveal > 0.02 {
                let tint = if add_response.hovered() {
                    palette.text
                } else {
                    palette.secondary
                };
                theme::paint_icon(ui, Icon::Plus, desired, 14.0, tint.gamma_multiply(reveal));
            }
            add_click = Some(add_response.on_hover_text("Add to playlist"));
            cluster_x += ADD_SIZE;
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
    TrackRowClicks {
        body: response,
        title: title_click,
        artist: artist_click,
        add: add_click,
    }
}

/// A click target laid over an already-painted label: registered after
/// the row's hit target, so it wins its pixels without disturbing the
/// layout (`allocate_rect` reserves nothing, the rect is already in the
/// row).
fn overlay_click(ui: &mut egui::Ui, rect: Rect, label: &str) -> egui::Response {
    let response = ui.allocate_rect(rect, Sense::click());
    let response = response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response
}

/// The M5 click wiring every row surface shares (search, the queue
/// drawer, the album / artist / playlist pages): the body click plays,
/// the title click opens the album page, the artist line opens the
/// artist page, and the + toggles the add-to-playlist picker. Rows
/// without a navigation fall through to the body (play).
pub fn handle_clicks(
    app: &mut crate::app::FastubeApp,
    palette: &Palette,
    clicks: TrackRowClicks,
    track: &Track,
) {
    if clicks.body.clicked() {
        app.play_track(track.clone());
    }
    if let Some(title) = &clicks.title
        && title.clicked()
        && let Some(album_id) = &track.album_id
    {
        app.nav
            .go(crate::state::nav::Route::Album(album_id.clone()));
    }
    if let Some(artist) = &clicks.artist
        && artist.clicked()
        && let Some(artist_id) = &track.artist_id
    {
        app.nav
            .go(crate::state::nav::Route::Artist(artist_id.clone()));
    }
    if let Some(add) = clicks.add {
        let video_id = track.video_id.clone();
        egui::Popup::menu(&add)
            .align(egui::RectAlign::TOP_START)
            .gap(6.0)
            .width(crate::ui::components::add_to_playlist::PICKER_WIDTH)
            .show(|ui| {
                crate::ui::components::add_to_playlist::picker_contents(app, ui, palette, &video_id)
            });
    }
}

/// Whether a row shows the + button: signed-in only (the picker works
/// against the account's playlists).
pub fn show_add_for(app: &crate::app::FastubeApp) -> bool {
    app.signed_in
}
