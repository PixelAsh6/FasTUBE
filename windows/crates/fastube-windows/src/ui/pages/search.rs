//! The Search page on the M4.5 sectioned API: the filter chips row under
//! the title bar (All / Songs / Artists / Albums / Playlists; the active
//! chip an accent wash, hovers ambient - never grey), the All layout (the
//! Best match card as ambient glass left, a compact Songs column right,
//! then the Artists / Albums / Playlists / Videos shelves below), and the
//! per-chip filtered lists. The playback cards are live: song targets
//! compare the current video id, artist/album targets compare the
//! queue's origin tag, and their buttons toggle or fetch-and-play. Every
//! card navigates: album and playlist cards open their pages, and the
//! best-match card's artist line opens the artist.

use egui::{Align, Align2, Color32, Direction, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use fastube_core::models::{
    AlbumCard, ArtistCard, BestResult, BestResultKind, FilteredResults, PlaylistCard, SearchFilter,
    Track,
};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::track_row::{TrackRow, handle_clicks, track_row};

/// The chips row, in the spec's order (`Videos` stays a shelf of the All
/// layout, not a chip).
const CHIPS: [(SearchFilter, &str); 5] = [
    (SearchFilter::All, "All"),
    (SearchFilter::Songs, "Songs"),
    (SearchFilter::Artists, "Artists"),
    (SearchFilter::Albums, "Albums"),
    (SearchFilter::Playlists, "Playlists"),
];

/// The All layout's top band height (card and Songs column share it).
const TOP_BAND_HEIGHT: f32 = 214.0;
/// The headings row above the band ("Best match" over the card, the
/// "Songs" title over the column, the ytm-rs pairing).
const HEADING_HEIGHT: f32 = 24.0;
/// The Best match card's width.
const BEST_CARD_WIDTH: f32 = 360.0;
/// The Best match card's glass stops: the ambient tint strongest at the
/// top, fading toward the bottom, both alphas inside the spec's 30..70
/// translucent band (the backdrop beneath supplies the rest). The
/// round-5 white lift paints over this base.
const BEST_TOP_TINT: f32 = 0.5;
const BEST_TOP_ALPHA: u8 = 70;
const BEST_BOTTOM_TINT: f32 = 0.18;
const BEST_BOTTOM_ALPHA: u8 = 30;
/// The card's white lift over the ambient glass, the user's exact
/// numbers: 15% at rest, 30% hovered, eased on the tokens' hover fade.
const CARD_LIFT_IDLE: f32 = 0.15;
const CARD_LIFT_HOVER: f32 = 0.30;
/// The card's frosted play disc: ~50% white at rest, near-solid on
/// hover (the ytm-rs reference).
const DISC_WHITE_IDLE: u8 = 128;
const DISC_WHITE_HOVER: u8 = 235;
/// The dark ink the disc's glyph flips to on hover (over the near-solid
/// white fill).
const DISC_INK: Color32 = Color32::from_rgb(0x14, 0x11, 0x18);
/// The always-visible play disc on the artist circles and album cards
/// (the player bar's button language, sized for the small cards).
const CARD_DISC: f32 = 30.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(12.0);
    let query = app.nav.search_text.clone();
    if query.trim().is_empty() {
        theme::text(
            ui,
            "Search YouTube Music",
            theme::semibold(22.0),
            palette.text,
        );
        ui.add_space(6.0);
        theme::subtle(ui, palette, "Type in the field above. Results land here.");
        return;
    }

    chips(app, ui, palette);

    if app.search_pending() {
        ui.add_space(8.0);
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = 8.0;
            theme::spinner(row, 18.0, palette.accent);
            theme::subtle(row, palette, "Searching...");
        });
        // Results from the previous query still show below the spinner.
    }

    // The results clone keeps the borrow checker happy while `app` feeds
    // the rows; the answer is a few dozen small strings.
    let results = app.search_results.clone();
    match &results {
        FilteredResults::Sections(page) => all_layout(app, ui, palette, page),
        FilteredResults::Tracks(tracks) => track_list(app, ui, palette, tracks),
        FilteredResults::Artists(cards) => artist_grid(app, ui, palette, cards),
        FilteredResults::Albums(cards) => album_grid(app, ui, palette, cards),
        FilteredResults::Playlists(cards) => playlist_grid(app, ui, palette, cards),
    }
}

/// The filter chips: the active one a raised pill.
fn chips(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        let active = app.search_filter;
        for (filter, label) in CHIPS {
            let response = chip(row, palette, label, filter == active);
            if response.clicked() {
                app.set_search_filter(filter);
            }
        }
    });
    ui.add_space(10.0);
}

fn chip(ui: &mut egui::Ui, palette: &Palette, label: &str, selected: bool) -> egui::Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::semibold(13.0), Color32::WHITE);
    let size = galley.size() + vec2(24.0, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if ui.is_rect_visible(rect) {
        let radius = rect.height() / 2.0;
        // The round-4 verdict: chip fills carry the ambient accent, never
        // grey. The active chip sits on the accent wash with white text;
        // hovers brighten their state a touch.
        let fill = if selected {
            if response.hovered() {
                palette.ambient_active_hover()
            } else {
                palette.ambient_active()
            }
        } else if response.hovered() {
            palette.ambient_hover()
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, radius, fill);
        }
        let text_color = if selected || response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, text_color);
    }
    theme::focus_ring(ui, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The `All` chip's layout: the Best match card, the Songs column, then
/// the full-width shelves.
fn all_layout(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    page: &fastube_core::models::SearchPage,
) {
    if page.is_empty() {
        empty_state(ui, palette);
        return;
    }

    let width = ui.available_width();
    let card_width = BEST_CARD_WIDTH.min(width * 0.5);
    let songs_left = ui.cursor().left() + card_width + 24.0;
    let songs_width = (width - card_width - 24.0).clamp(200.0, 460.0);

    // The headings row: the "Best match" SECTION heading over the card
    // and the "Songs" section title over the column - same font, size
    // and colour, both on the band's shared row (the round-6 verdict:
    // Best match is a section heading, not a small-caps label).
    let heading_top = ui.cursor().top();
    let heading_rect = Rect::from_min_size(
        pos2(ui.cursor().left(), heading_top),
        vec2(width, HEADING_HEIGHT),
    );
    let heading = ui.new_child(
        UiBuilder::new()
            .max_rect(heading_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    if page.best_result.is_some() {
        heading.painter().text(
            pos2(heading_rect.left(), heading_rect.center().y),
            Align2::LEFT_CENTER,
            "Best match",
            theme::semibold(TOKENS.type_.size_section),
            palette.text,
        );
    }
    if !page.songs.is_empty() {
        heading.painter().text(
            pos2(songs_left, heading_rect.center().y),
            Align2::LEFT_CENTER,
            "Songs",
            theme::semibold(TOKENS.type_.size_section),
            palette.text,
        );
    }
    ui.add_space(HEADING_HEIGHT);

    // Top band: the card left, the compact Songs column right. The band's
    // room is allocated once; both halves paint inside it.
    let top_top = ui.cursor().top();
    let top_rect = Rect::from_min_size(
        pos2(ui.cursor().left(), top_top),
        vec2(width, TOP_BAND_HEIGHT),
    );
    if let Some(best) = &page.best_result {
        best_card(
            app,
            ui,
            palette,
            best,
            Rect::from_min_size(top_rect.min, vec2(card_width, TOP_BAND_HEIGHT)),
        );
    }
    if !page.songs.is_empty() {
        let col_rect = Rect::from_min_max(
            pos2(songs_left, top_top),
            pos2(
                (songs_left + songs_width).min(top_rect.right()),
                top_rect.bottom(),
            ),
        );
        let mut col = ui.new_child(
            UiBuilder::new()
                .max_rect(col_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        for track in page.songs.iter().take(5) {
            let clicks = track_row(&mut col, palette, &app.covers, row_model(app, track, true));
            handle_clicks(app, palette, clicks, track);
            col.add_space(4.0);
        }
    }
    ui.add_space(TOP_BAND_HEIGHT + 8.0);

    // The full-width shelves, in the spec's order (wrap grids: circular
    // artists, square albums, playlist cards).
    if !page.artists.is_empty() {
        shelf_title(ui, palette, "Artists");
        artist_grid(app, ui, palette, &page.artists);
        ui.add_space(14.0);
    }
    if !page.albums.is_empty() {
        shelf_title(ui, palette, "Albums");
        album_grid(app, ui, palette, &page.albums);
        ui.add_space(14.0);
    }
    if !page.playlists.is_empty() {
        shelf_title(ui, palette, "Playlists");
        playlist_grid(app, ui, palette, &page.playlists);
        ui.add_space(14.0);
    }
    if !page.videos.is_empty() {
        shelf_title(ui, palette, "Videos");
        // Rows like songs, durations hidden when the API words none.
        for track in &page.videos {
            play_video_row(app, ui, palette, track);
        }
    }
}

fn shelf_title(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.add_space(2.0);
    theme::section_title(ui, palette, label);
    ui.add_space(8.0);
}

/// A full track row with the video rules: durations hidden when 0.
fn play_video_row(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, track: &Track) {
    let mut row = row_model(app, track, false);
    row.show_duration = track.duration_secs > 0;
    let clicks = track_row(ui, palette, &app.covers, row);
    handle_clicks(app, palette, clicks, track);
}

/// The search rows' shared model: current/playing/resolving state, the
/// + picker signed-in.
fn row_model<'a>(app: &FastubeApp, track: &'a Track, compact: bool) -> TrackRow<'a> {
    let current_id = app.current_video_id();
    let playing = app.player.as_ref().is_some_and(|p| p.status().playing);
    TrackRow {
        track,
        current: current_id.as_deref() == Some(track.video_id.as_str()),
        playing,
        resolving: app.is_resolving(&track.video_id),
        compact,
        show_duration: true,
        number: None,
        show_add: app.signed_in,
    }
}

/// A plain list of tracks (the Songs chip).
fn track_list(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, tracks: &[Track]) {
    if tracks.is_empty() {
        empty_state(ui, palette);
        return;
    }
    for track in tracks {
        let clicks = track_row(ui, palette, &app.covers, row_model(app, track, false));
        handle_clicks(app, palette, clicks, track);
    }
}

fn empty_state(ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(8.0);
    theme::text(ui, "Nothing found", theme::semibold(17.0), palette.text);
    ui.add_space(4.0);
    theme::subtle(ui, palette, "Try a different query.");
}

/// The Best match card: the ambient glass (a translucent accent-tinted
/// vertical gradient over the backdrop, the way the side panels wash it -
/// the round-4 verdict) with the round-5 white lift over it (15% at
/// rest, 30% hovered, the user's numbers), larger art, title, subtitle,
/// and the frosted-white live play/pause disc bottom-right. A song
/// target plays that track; artist and album targets fetch their
/// listing and queue it under an origin tag, which is what makes the
/// button read live (pause while that card's playback is on). The glass
/// fills the whole band rect (drawn, not a shrink-wrapping frame), so
/// the play disc lands inside the card's corner.
fn best_card(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    best: &BestResult,
    rect: Rect,
) {
    let tint_rgb = theme::ambient_tint_rgb(palette);
    theme::paint_rounded_vertical_gradient(
        ui,
        rect,
        f32::from(TOKENS.radius.card),
        theme::ambient_gradient_stop(tint_rgb, BEST_TOP_TINT, BEST_TOP_ALPHA),
        theme::ambient_gradient_stop(tint_rgb, BEST_BOTTOM_TINT, BEST_BOTTOM_ALPHA),
    );
    // The card's own brightening (the round-5 verdict): a flat white
    // lift over the glass, eased between the user's 15% and 30% on the
    // tokens' hover fade. The pointer is read against the drawn rect
    // (the card is paint, not a widget; the disc inside carries the
    // click).
    let hovered = ui.rect_contains_pointer(rect);
    let lift = theme::fade(
        ui.ctx(),
        egui::Id::NULL.with("best-card-lift").with(best.id.as_str()),
        hovered,
        TOKENS.motion.hover_fade_ms,
    );
    let strength = CARD_LIFT_IDLE + (CARD_LIFT_HOVER - CARD_LIFT_IDLE) * lift;
    ui.painter().rect_filled(
        rect,
        f32::from(TOKENS.radius.card),
        Color32::from_white_alpha((strength * 255.0) as u8),
    );
    let inner = rect.shrink(16.0);
    let mut card = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    let art = 110.0_f32.min(inner.width());
    let art_rect = Rect::from_min_size(card.cursor().left_top(), Vec2::splat(art));
    // allocate_rect reserves the art's room (the cursor moves past it).
    card.allocate_rect(art_rect, Sense::hover());
    crate::cover::paint_cover(
        &card,
        palette,
        &app.covers,
        Some(best.id.as_str()),
        art_rect,
        f32::from(TOKENS.radius.card),
        Icon::Music,
    );
    card.add_space(10.0);
    let title = theme::text(&mut card, &best.title, theme::semibold(18.0), palette.text);
    // An artist card's title is the link into the artist page (the M5
    // note: the best match card joins the row click split where its
    // parser carries the browse id; song cards play, album cards play,
    // and their album opens from the Albums shelf instead).
    if best.kind == BestResultKind::Artist {
        let overlay = card.allocate_rect(title.rect, Sense::click());
        let overlay = overlay.on_hover_cursor(egui::CursorIcon::PointingHand);
        if overlay.clicked() {
            app.nav.go(Route::Artist(best.id.clone()));
        }
    }
    card.add_space(2.0);
    // The artist line is a link when the card's subtitle run names the
    // artist page (the click rule on every surface: the best-match
    // card's artist line opens the artist).
    match best.artist_browse_id.as_deref() {
        Some(browse_id) => {
            let line = theme::link(
                &mut card,
                &best.subtitle,
                theme::regular(12.5),
                palette.secondary,
            );
            if line.clicked() {
                app.nav.go(Route::Artist(browse_id.to_owned()));
            }
        }
        None => {
            theme::text(
                &mut card,
                &best.subtitle,
                theme::regular(12.5),
                palette.secondary,
            );
        }
    }

    // The live play/pause disc bottom-right. Playlist cards open the
    // playlist page from the same spot.
    let play_rect = Rect::from_center_size(
        pos2(rect.right() - 38.0, rect.bottom() - 38.0),
        Vec2::splat(40.0),
    );
    let mut disc = ui.new_child(
        UiBuilder::new()
            .max_rect(play_rect)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    let playable = match best.kind {
        BestResultKind::Song => Some(PlayOrigin::Song(best.id.clone())),
        BestResultKind::Artist => Some(PlayOrigin::Artist(best.id.clone())),
        BestResultKind::Album => Some(PlayOrigin::Album(best.id.clone())),
        BestResultKind::Playlist => None,
    };
    let Some(target) = playable else {
        let open = theme::circle_button(
            &mut disc,
            Icon::ListMusic,
            40.0,
            palette.accent,
            palette.accent_hover,
            palette.on_accent,
            "Open playlist",
        );
        if open.clicked() {
            app.nav.go(Route::Collection(best.id.clone()));
        }
        return;
    };
    let (response, is_target) =
        best_card_play_button(app, &mut disc, palette, 40.0, &target, &best.id);
    if response.clicked() {
        if is_target {
            app.toggle_current_playback();
        } else {
            match best.kind {
                BestResultKind::Song => app.play_track(best_result_track(best)),
                BestResultKind::Artist => app.play_artist_top_songs(&best.id),
                _ => app.play_album_tracks(&best.id),
            }
        }
    }
}

/// The live play/pause disc the artist circles, album cards and feed
/// cards show (the ambient accent language, the round-4 verdict): a
/// spinner while the card's fetch or resolve is in flight, then the
/// accent disc with the pause glyph while its target is the playing
/// thing and the play glyph otherwise. Answers (response, is_target):
/// the caller toggles playback when `is_target` and starts the target
/// otherwise.
pub(crate) fn card_play_button(
    app: &FastubeApp,
    disc: &mut egui::Ui,
    palette: &Palette,
    diameter: f32,
    target: &PlayOrigin,
    id: &str,
) -> (egui::Response, bool) {
    let is_target = match target {
        // A song target names its video; an artist/album target names the
        // queue's origin tag.
        PlayOrigin::Song(_) => app.current_video_id().as_deref() == Some(id),
        _ => &app.playback.origin == target,
    };
    let busy = match target {
        PlayOrigin::Song(_) => app.is_resolving(id),
        _ => app.is_fetching_collection(id),
    };
    if busy {
        let response =
            theme::circle_spinner(disc, diameter, palette.surface, palette.accent, "Loading");
        return (response, is_target);
    }
    let playing = app.player.as_ref().is_some_and(|p| p.status().playing);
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
    let response = theme::circle_button(
        disc,
        icon,
        diameter,
        palette.accent,
        palette.accent_hover,
        palette.on_accent,
        tip,
    );
    (response, is_target)
}

/// The Best match card's own play disc, the round-5 verdict per the
/// ytm-rs reference: a frosted-white disc, roughly 50% white at rest
/// with a white glyph, near-solid white on hover with the glyph flipped
/// dark. Shares the live target and spinner logic with
/// [`card_play_button`]; only the fills and the ink differ (the accent
/// disc stays the smaller cards' language).
fn best_card_play_button(
    app: &FastubeApp,
    disc: &mut egui::Ui,
    palette: &Palette,
    diameter: f32,
    target: &PlayOrigin,
    id: &str,
) -> (egui::Response, bool) {
    let is_target = match target {
        // A song target names its video; an artist/album target names the
        // queue's origin tag.
        PlayOrigin::Song(_) => app.current_video_id().as_deref() == Some(id),
        _ => &app.playback.origin == target,
    };
    let busy = match target {
        PlayOrigin::Song(_) => app.is_resolving(id),
        _ => app.is_fetching_collection(id),
    };
    if busy {
        let response = theme::circle_spinner(
            disc,
            diameter,
            Color32::from_white_alpha(DISC_WHITE_IDLE),
            palette.accent,
            "Loading",
        );
        return (response, is_target);
    }
    let playing = app.player.as_ref().is_some_and(|p| p.status().playing);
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
    let (rect, response) = disc.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, disc.is_enabled(), tip));
    if disc.is_rect_visible(rect) {
        let hovered = response.hovered();
        let grow = if hovered { 1.05 } else { 1.0 };
        let fill = if hovered {
            Color32::from_white_alpha(DISC_WHITE_HOVER)
        } else {
            Color32::from_white_alpha(DISC_WHITE_IDLE)
        };
        let glyph = if hovered { DISC_INK } else { Color32::WHITE };
        disc.painter()
            .circle_filled(rect.center(), diameter / 2.0 * grow, fill);
        let icon_size = diameter * 0.46;
        theme::paint_icon(disc, icon, rect, icon_size, glyph);
    }
    theme::focus_ring(disc, &response);
    let response = response.on_hover_text(tip);
    (response, is_target)
}

/// The playable Track a song Best match card stands for (its subtitle
/// words "Song • artist • year"; the artist is the second part when
/// present).
fn best_result_track(best: &BestResult) -> Track {
    let author = best
        .subtitle
        .split(" • ")
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    Track {
        video_id: best.id.clone(),
        title: best.title.clone(),
        author,
        duration_secs: 0,
        thumbnail_url: best.thumbnail_url.clone(),
        is_music: true,
        is_episode: false,
        album_id: None,
        artist_id: None,
        album: None,
    }
}

fn card_subtitle(primary: &str, year: Option<&str>) -> String {
    match year {
        Some(year) if !year.is_empty() => format!("{primary} • {year}"),
        _ => primary.to_owned(),
    }
}

/// One square card: art on top, title, subtitle. `playable` cards (the
/// album cards, the round-4 verdict) carry the always-visible play disc
/// and clicking the card plays it; every card opens its page on click
/// (the card nav is wired by the caller) - the old hover-only sense left
/// the playlist cards dead, so the sense is click for all of them now.
/// The hover fill carries the ambient accent (never grey) and the text
/// stays white over it.
#[allow(clippy::too_many_arguments)]
fn collection_card(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    subtitle: String,
    id: &str,
    size: f32,
    playable: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size + 44.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, f32::from(TOKENS.radius.card), palette.ambient_hover());
        }
        let art = Rect::from_min_size(rect.left_top(), Vec2::splat(size));
        crate::cover::paint_cover(
            ui,
            palette,
            &app.covers,
            Some(id),
            art,
            f32::from(TOKENS.radius.card),
            Icon::Music,
        );
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 2.0, art.bottom() + 6.0),
            pos2(rect.right() - 2.0, rect.bottom()),
        );
        let mut text = ui.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text.spacing_mut().item_spacing.y = 1.0;
        theme::text(&mut text, title, theme::medium(13.0), palette.text);
        theme::text(&mut text, subtitle, theme::regular(11.5), palette.secondary);

        // The always-visible play disc, on the art's bottom-right corner
        // (registered after the cell, so it wins the hit test on its own
        // pixels). Only album cards are playable this round.
        if playable {
            let target = PlayOrigin::Album(id.to_owned());
            let disc_rect = Rect::from_center_size(
                pos2(art.right() - 18.0, art.bottom() - 18.0),
                Vec2::splat(CARD_DISC),
            );
            let mut disc = ui.new_child(
                UiBuilder::new()
                    .max_rect(disc_rect)
                    .layout(Layout::centered_and_justified(Direction::LeftToRight)),
            );
            let (disc_response, is_target) =
                card_play_button(app, &mut disc, palette, CARD_DISC, &target, id);
            if disc_response.clicked() {
                if is_target {
                    app.toggle_current_playback();
                } else {
                    app.play_album_tracks(id);
                }
            }
        }
    }
    theme::focus_ring(ui, &response);
    response
}

/// Artists chip: ONE horizontal circle strip (the round-6 verdict, the
/// ytm-rs circle row) - every artist on a single line, scrolling
/// sideways when the strip runs wider than the page. The disc plays the
/// artist's top songs (tagged so its button reads live); the circle
/// opens the artist page. The vertical wheel keeps paging the page over
/// the strip; the strip itself scrolls by drag, horizontal wheel or
/// shift+wheel.
fn artist_grid(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, artists: &[ArtistCard]) {
    if artists.is_empty() {
        empty_state(ui, palette);
        return;
    }
    let cell = 140.0;
    let cell_height = cell + 30.0;
    egui::ScrollArea::horizontal()
        .id_salt("artists-strip")
        .max_height(cell_height)
        .show(ui, |strip| {
            strip.horizontal(|row| {
                row.spacing_mut().item_spacing.x = 16.0;
                for artist in artists {
                    let (rect, response) =
                        row.allocate_exact_size(vec2(cell, cell_height), Sense::click());
                    if row.is_rect_visible(rect) {
                        let art = Rect::from_center_size(
                            pos2(rect.center().x, rect.top() + (cell - 20.0) / 2.0),
                            Vec2::splat(cell - 20.0),
                        );
                        crate::cover::paint_cover(
                            row,
                            palette,
                            &app.covers,
                            Some(artist.browse_id.as_str()),
                            art,
                            art.width() / 2.0,
                            Icon::User,
                        );
                        row.painter().text(
                            pos2(rect.center().x, rect.bottom() - 10.0),
                            Align2::CENTER_CENTER,
                            &artist.name,
                            theme::medium(12.5),
                            palette.text,
                        );
                        // The play disc sits on the circle's bottom-right
                        // edge, the same corner placement the album cards
                        // use.
                        let disc_rect = Rect::from_center_size(
                            pos2(art.right() - 18.0, art.bottom() - 18.0),
                            Vec2::splat(CARD_DISC),
                        );
                        let mut disc = row.new_child(
                            UiBuilder::new()
                                .max_rect(disc_rect)
                                .layout(Layout::centered_and_justified(Direction::LeftToRight)),
                        );
                        let target = PlayOrigin::Artist(artist.browse_id.clone());
                        let (disc_response, is_target) = card_play_button(
                            app,
                            &mut disc,
                            palette,
                            CARD_DISC,
                            &target,
                            &artist.browse_id,
                        );
                        if disc_response.clicked() {
                            if is_target {
                                app.toggle_current_playback();
                            } else {
                                app.play_artist_top_songs(&artist.browse_id);
                            }
                        }
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            row.is_enabled(),
                            format!("Open artist {}", artist.name),
                        )
                    });
                    if response.clicked() {
                        app.nav.go(Route::Artist(artist.browse_id.clone()));
                    }
                    let response = response.on_hover_text("Open artist");
                    response.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            });
        });
}

/// Albums chip: a wrapping grid of square cards. The disc plays the
/// album's tracks, origin-tagged; the card opens the album page.
fn album_grid(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, albums: &[AlbumCard]) {
    if albums.is_empty() {
        empty_state(ui, palette);
        return;
    }
    let size = 160.0;
    let per_row = (ui.available_width() / (size + 16.0)).floor().max(1.0) as usize;
    egui::Grid::new("albums-grid")
        .spacing(vec2(16.0, 16.0))
        .show(ui, |grid| {
            for group in albums.chunks(per_row) {
                for album in group {
                    let response = collection_card(
                        app,
                        grid,
                        palette,
                        &album.title,
                        card_subtitle(&album.artist, album.year.as_deref()),
                        &album.browse_id,
                        size,
                        true,
                    );
                    if response.clicked() {
                        app.nav.go(Route::Album(album.browse_id.clone()));
                    }
                    let response = response.on_hover_text("Open album");
                    response.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                grid.end_row();
            }
        });
}

/// Playlists chip: a wrapping grid of square cards; a click opens the
/// playlist page (the hero's disc queues it from there).
fn playlist_grid(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    playlists: &[PlaylistCard],
) {
    if playlists.is_empty() {
        empty_state(ui, palette);
        return;
    }
    let size = 160.0;
    let per_row = (ui.available_width() / (size + 16.0)).floor().max(1.0) as usize;
    egui::Grid::new("playlists-grid")
        .spacing(vec2(16.0, 16.0))
        .show(ui, |grid| {
            for group in playlists.chunks(per_row) {
                for playlist in group {
                    let response = collection_card(
                        app,
                        grid,
                        palette,
                        &playlist.title,
                        playlist.author.clone(),
                        &playlist.id,
                        size,
                        false,
                    );
                    if response.clicked() {
                        app.nav.go(Route::Collection(playlist.id.clone()));
                    }
                    response.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                grid.end_row();
            }
        });
}
