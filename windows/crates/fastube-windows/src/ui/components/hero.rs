//! The collection hero shared by the album, artist and playlist pages:
//! the ambient-tinted cover (square, or a round photo for artists), the
//! small-caps kind label, the big title, the clickable links line (the
//! artist / owner), the meta line (year, counts), and the big play disc
//! that queues the whole collection. One helper, three pages: the spec's
//! "same pattern" is this module.

use egui::{Align, Align2, Direction, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// The hero band's height (cover, text column, the disc).
const BAND_HEIGHT: f32 = 216.0;
/// The cover square.
const COVER: f32 = 168.0;
/// The hero glass stops, the best-match card's translucent ambient
/// language (strongest at the top, fading down).
const TOP_TINT: f32 = 0.5;
const TOP_ALPHA: u8 = 60;
const BOTTOM_TINT: f32 = 0.14;
const BOTTOM_ALPHA: u8 = 34;
/// The big play disc's diameter.
const DISC: f32 = 52.0;

/// One clickable run of the hero's links line: the display text plus the
/// browse id it opens (None renders plain dim text).
pub struct HeroLink<'a> {
    pub label: &'a str,
    /// The channel id the link opens (an artist page).
    pub browse_id: Option<&'a str>,
}

/// What the hero paints, supplied by the page.
pub struct HeroSpec<'a> {
    /// The small-caps kind ("Album", "Playlist", "Artist").
    pub kind: &'a str,
    pub title: &'a str,
    /// The links line's runs.
    pub links: Vec<HeroLink<'a>>,
    /// The dim meta line (year, song count, audience).
    pub meta: Option<&'a str>,
    /// The cover store key (browse id or video id).
    pub cover_key: &'a str,
    /// A round photo (the artist page) instead of the square cover.
    pub round: bool,
    /// The queue origin tag this hero's disc reads (Pause while its own
    /// collection is playing).
    pub origin: PlayOrigin,
}

/// What the hero's clicks meant: the disc plays (or pauses) the
/// collection, each link opens its artist page.
pub struct HeroClicks {
    pub play: egui::Response,
    pub links: Vec<(String, egui::Response)>,
}

/// Draws the hero band. The glass band paints first (the backdrop shows
/// through), the cover sits left, the text column right, the disc under
/// the text column's tail.
pub fn hero(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    spec: HeroSpec<'_>,
) -> HeroClicks {
    let width = ui.available_width();
    let band = Rect::from_min_size(ui.cursor().left_top(), vec2(width, BAND_HEIGHT));
    ui.allocate_rect(band, Sense::hover());

    let tint_rgb = theme::ambient_tint_rgb(palette);
    theme::paint_rounded_vertical_gradient(
        ui,
        band,
        f32::from(TOKENS.radius.panel),
        theme::ambient_gradient_stop(tint_rgb, TOP_TINT, TOP_ALPHA),
        theme::ambient_gradient_stop(tint_rgb, BOTTOM_TINT, BOTTOM_ALPHA),
    );

    // The cover: the ambient tint's lift behind it (the "ambient-tinted
    // cover"), square or round per the page.
    let cover_rect = Rect::from_min_size(
        pos2(band.left() + 24.0, band.top() + 24.0),
        Vec2::splat(COVER),
    );
    let radius = if spec.round {
        cover_rect.width() / 2.0
    } else {
        f32::from(TOKENS.radius.panel)
    };
    // The soft ambient glow behind the art.
    let glow = cover_rect.expand(10.0);
    ui.painter()
        .rect_filled(glow, radius + 6.0, palette.ambient_hover());
    crate::cover::paint_cover(
        ui,
        palette,
        &app.covers,
        Some(spec.cover_key),
        cover_rect,
        radius,
        if spec.round {
            Icon::User
        } else {
            Icon::ListMusic
        },
    );

    // The text column: kind label, title, links line, meta line.
    let text_left = cover_rect.right() + 24.0;
    let text_right = band.right() - 24.0;
    let column = Rect::from_min_max(
        pos2(text_left, band.top() + 26.0),
        pos2(text_right, band.bottom() - 26.0),
    );
    let mut text = ui.new_child(
        UiBuilder::new()
            .max_rect(column)
            .layout(Layout::top_down(Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 4.0;
    text.painter().text(
        pos2(column.left(), column.top() + 7.0),
        Align2::LEFT_CENTER,
        spec.kind.to_ascii_uppercase(),
        theme::semibold(11.5),
        palette.dim,
    );
    text.allocate_rect(
        Rect::from_min_size(
            pos2(column.left(), column.top()),
            vec2(column.width(), 15.0),
        ),
        Sense::hover(),
    );
    text.add_space(16.0);
    theme::text(&mut text, spec.title, theme::bold(28.0), palette.text);
    text.add_space(6.0);

    // The links line: clickable runs registered in flow order.
    let mut link_clicks = Vec::new();
    let mut links_row = text.new_child(
        UiBuilder::new()
            .layout(Layout::left_to_right(Align::Center))
            .max_rect(Rect::from_min_size(
                text.cursor().left_top(),
                vec2(column.width(), 22.0),
            )),
    );
    links_row.spacing_mut().item_spacing.x = 0.0;
    for (index, link) in spec.links.iter().enumerate() {
        if index > 0 {
            links_row.painter().text(
                links_row.cursor().left_top() + vec2(4.0, 10.0),
                Align2::LEFT_CENTER,
                "•",
                theme::regular(12.0),
                palette.dim,
            );
            links_row.add_space(8.0);
            links_row.add_space(4.0);
        }
        match link.browse_id {
            Some(browse_id) => {
                let response = theme::link(
                    &mut links_row,
                    link.label,
                    theme::semibold(14.0),
                    palette.secondary,
                );
                link_clicks.push((browse_id.to_owned(), response));
            }
            None => {
                theme::text(
                    &mut links_row,
                    link.label,
                    theme::semibold(14.0),
                    palette.secondary,
                );
                links_row.add_space(4.0);
            }
        }
    }
    if let Some(meta) = spec.meta
        && !meta.is_empty()
    {
        text.add_space(4.0);
        theme::text(&mut text, meta, theme::regular(12.5), palette.dim);
    }

    // The big play disc, under the text column: whole-collection play.
    let disc_rect = Rect::from_center_size(
        pos2(
            column.left() + DISC / 2.0 + 2.0,
            column.bottom() - DISC / 2.0 - 2.0,
        ),
        Vec2::splat(DISC),
    );
    let mut disc = ui.new_child(
        UiBuilder::new()
            .max_rect(disc_rect)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    let is_target = &app.playback.origin == &spec.origin;
    let playing = app
        .player
        .as_ref()
        .is_some_and(|player| player.status().playing);
    // The disc spins only while its own collection's first track is
    // resolving (the keep-playing swap), never for another queue.
    let busy = is_target
        && app
            .current_video_id()
            .is_some_and(|id| app.is_resolving(&id));
    let play_response = if busy {
        theme::circle_spinner(
            &mut disc,
            DISC,
            palette.accent,
            palette.on_accent,
            "Loading",
        )
    } else {
        let icon = if is_target && playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        };
        let tip = if is_target && playing {
            "Pause"
        } else {
            "Play"
        };
        theme::circle_button(
            &mut disc,
            icon,
            DISC,
            palette.accent,
            palette.accent_hover,
            palette.on_accent,
            tip,
        )
    };

    HeroClicks {
        play: play_response,
        links: link_clicks,
    }
}

/// The hero's play intent resolved the way the pages word it: `true`
/// when the disc is pausing its own collection (the caller toggles),
/// `false` when it starts it.
pub fn play_is_toggle(app: &FastubeApp, origin: &PlayOrigin) -> bool {
    &app.playback.origin == origin
        && app
            .player
            .as_ref()
            .is_some_and(|player| player.status().playing)
}
