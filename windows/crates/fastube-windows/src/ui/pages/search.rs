//! The Search page on the M4.5 sectioned API: the filter chips row under
//! the title bar (All / Songs / Artists / Albums / Playlists; active chip
//! a raised pill), the All layout (the Best result card left, a compact
//! Songs column right, then the Artists / Albums / Playlists / Videos
//! shelves below), and the per-chip filtered lists. Inert navigations
//! (artist/album/playlist cards) say so on hover; the pages milestone
//! opens them.

use egui::{Align, Align2, Color32, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use fastube_core::models::{
    AlbumCard, ArtistCard, BestResult, BestResultKind, FilteredResults, PlaylistCard, SearchFilter,
    Track,
};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::track_row::{TrackRow, track_row};

/// The chips row, in the spec's order (`Videos` stays a shelf of the All
/// layout, not a chip).
const CHIPS: [(SearchFilter, &str); 5] = [
    (SearchFilter::All, "All"),
    (SearchFilter::Songs, "Songs"),
    (SearchFilter::Artists, "Artists"),
    (SearchFilter::Albums, "Albums"),
    (SearchFilter::Playlists, "Playlists"),
];

/// The inert cards' shared tooltip (pages are a later milestone).
const PAGES_TOOLTIP: &str = "Opens with the pages milestone";

/// The All layout's top band height (card and Songs column share it).
const TOP_BAND_HEIGHT: f32 = 214.0;
/// The headings row above the band ("Best result" over the card, the
/// "Songs" title over the column, the ytm-rs pairing).
const HEADING_HEIGHT: f32 = 24.0;
/// The Best result card's width.
const BEST_CARD_WIDTH: f32 = 360.0;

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
        FilteredResults::Artists(cards) => artist_grid(ui, palette, &app.covers, cards),
        FilteredResults::Albums(cards) => album_grid(ui, palette, &app.covers, cards),
        FilteredResults::Playlists(cards) => playlist_grid(ui, palette, &app.covers, cards),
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
        // The active chip is a raised pill at rest; hover lifts either
        // state a touch.
        let fill = if selected {
            if response.hovered() {
                palette.surface_raised.lerp_to_gamma(Color32::WHITE, 0.05)
            } else {
                palette.surface_raised
            }
        } else if response.hovered() {
            palette.surface_hover.gamma_multiply(0.6)
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, radius, fill);
        }
        let text_color = if selected {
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

/// The `All` chip's layout: the Best result card, the Songs column, then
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

    // The headings row: the small-caps "BEST RESULT" label over the card
    // (the sidebar section headers' treatment), the "Songs" section
    // title over the column, both on the band's shared row.
    let heading_top = ui.cursor().top();
    let heading_rect = Rect::from_min_size(
        pos2(ui.cursor().left(), heading_top),
        vec2(width, HEADING_HEIGHT),
    );
    let mut heading = ui.new_child(
        UiBuilder::new()
            .max_rect(heading_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    if page.best_result.is_some() {
        small_caps_title(&mut heading, palette, "Best result", card_width);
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
        for track in page.songs.iter().take(4) {
            let response = track_row(&mut col, palette, &app.covers, row_model(app, track, true));
            if response.clicked() {
                let track = track.clone();
                app.play_track(track);
            }
            col.add_space(4.0);
        }
    }
    ui.add_space(TOP_BAND_HEIGHT + 8.0);

    // The full-width shelves, in the spec's order (wrap grids: circular
    // artists, square albums, playlist cards).
    if !page.artists.is_empty() {
        shelf_title(ui, palette, "Artists");
        artist_grid(ui, palette, &app.covers, &page.artists);
        ui.add_space(14.0);
    }
    if !page.albums.is_empty() {
        shelf_title(ui, palette, "Albums");
        album_grid(ui, palette, &app.covers, &page.albums);
        ui.add_space(14.0);
    }
    if !page.playlists.is_empty() {
        shelf_title(ui, palette, "Playlists");
        playlist_grid(ui, palette, &app.covers, &page.playlists);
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

/// The small-caps section label (the sidebar's "PLAYLISTS" treatment):
/// uppercase, small, faint.
fn small_caps_title(ui: &mut egui::Ui, palette: &Palette, label: &str, max_width: f32) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(max_width.min(ui.available_width()), HEADING_HEIGHT),
        Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        ui.painter().text(
            pos2(rect.left() + 2.0, rect.center().y),
            Align2::LEFT_CENTER,
            label.to_ascii_uppercase(),
            theme::medium(11.5),
            palette.dim,
        );
    }
}

/// A full track row with the video rules: durations hidden when 0.
fn play_video_row(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    track: &Track,
) -> egui::Response {
    let mut row = row_model(app, track, false);
    row.show_duration = track.duration_secs > 0;
    let response = track_row(ui, palette, &app.covers, row);
    if response.clicked() {
        let track = track.clone();
        app.play_track(track);
    }
    response
}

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
    }
}

/// A plain list of tracks (the Songs chip).
fn track_list(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, tracks: &[Track]) {
    if tracks.is_empty() {
        empty_state(ui, palette);
        return;
    }
    for track in tracks {
        let response = track_row(ui, palette, &app.covers, row_model(app, track, false));
        if response.clicked() {
            let track = track.clone();
            app.play_track(track);
        }
    }
}

fn empty_state(ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(8.0);
    theme::text(ui, "Nothing found", theme::semibold(17.0), palette.text);
    ui.add_space(4.0);
    theme::subtle(ui, palette, "Try a different query.");
}

/// The Best result card: larger art, title, subtitle, and the round play
/// button bottom-right when the card is a song (playable). Artists and
/// albums are inert until the pages milestone. The surface fills the
/// whole band rect (drawn, not a shrink-wrapping frame), so the play
/// disc lands inside the card's corner.
fn best_card(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    best: &BestResult,
    rect: Rect,
) {
    ui.painter()
        .rect_filled(rect, f32::from(TOKENS.radius.card), palette.surface);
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
    theme::text(&mut card, &best.title, theme::semibold(18.0), palette.text);
    card.add_space(2.0);
    theme::text(
        &mut card,
        &best.subtitle,
        theme::regular(12.5),
        palette.secondary,
    );

    // The round play button bottom-right: songs play at once; the rest
    // is inert for now (the tooltip says so).
    let play_rect = Rect::from_center_size(
        pos2(rect.right() - 38.0, rect.bottom() - 38.0),
        Vec2::splat(40.0),
    );
    let mut disc = ui.new_child(
        UiBuilder::new()
            .max_rect(play_rect)
            .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    match best.kind {
        BestResultKind::Song => {
            let clicked = theme::circle_button(
                &mut disc,
                Icon::PlayFilled,
                40.0,
                palette.accent,
                palette.accent_hover,
                palette.on_accent,
                "Play",
            )
            .clicked();
            if clicked {
                app.play_track(best_result_track(best));
            }
        }
        _ => {
            let (_, response) = disc.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            response.on_hover_text(PAGES_TOOLTIP);
        }
    }
}

/// The playable Track a song Best result stands for (its subtitle words
/// "Song • artist • year"; the artist is the second part when present).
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
    }
}

fn card_subtitle(primary: &str, year: Option<&str>) -> String {
    match year {
        Some(year) if !year.is_empty() => format!("{primary} • {year}"),
        _ => primary.to_owned(),
    }
}

/// One square card: art on top, title, subtitle. The cover comes from the
/// store by the card's id (a placeholder until the artwork lands). Inert
/// (hover says so).
fn collection_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    title: &str,
    subtitle: String,
    id: &str,
    size: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size + 44.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(
                rect,
                f32::from(TOKENS.radius.card),
                palette.surface_hover.gamma_multiply(0.5),
            );
        }
        let art = Rect::from_min_size(rect.left_top(), Vec2::splat(size));
        crate::cover::paint_cover(
            ui,
            palette,
            covers,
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
    }
    response
}

/// Artists chip: a wrapping grid of circles.
fn artist_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    artists: &[ArtistCard],
) {
    if artists.is_empty() {
        empty_state(ui, palette);
        return;
    }
    let cell = 140.0;
    let per_row = (ui.available_width() / (cell + 16.0)).floor().max(1.0) as usize;
    egui::Grid::new("artists-grid")
        .spacing(vec2(16.0, 16.0))
        .show(ui, |grid| {
            for group in artists.chunks(per_row) {
                for artist in group {
                    let (rect, response) =
                        grid.allocate_exact_size(vec2(cell, cell + 30.0), Sense::hover());
                    if grid.is_rect_visible(rect) {
                        let art = Rect::from_center_size(
                            pos2(rect.center().x, rect.top() + (cell - 20.0) / 2.0),
                            Vec2::splat(cell - 20.0),
                        );
                        crate::cover::paint_cover(
                            grid,
                            palette,
                            covers,
                            Some(artist.browse_id.as_str()),
                            art,
                            art.width() / 2.0,
                            Icon::User,
                        );
                        grid.painter().text(
                            pos2(rect.center().x, rect.bottom() - 10.0),
                            Align2::CENTER_CENTER,
                            &artist.name,
                            theme::medium(12.5),
                            palette.text,
                        );
                    }
                    response.on_hover_text(PAGES_TOOLTIP);
                }
                grid.end_row();
            }
        });
}

/// Albums chip: a wrapping grid of square cards.
fn album_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    albums: &[AlbumCard],
) {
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
                        grid,
                        palette,
                        covers,
                        &album.title,
                        card_subtitle(&album.artist, album.year.as_deref()),
                        &album.browse_id,
                        size,
                    );
                    response.on_hover_text(PAGES_TOOLTIP);
                }
                grid.end_row();
            }
        });
}

/// Playlists chip: a wrapping grid of square cards.
fn playlist_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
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
                        grid,
                        palette,
                        covers,
                        &playlist.title,
                        playlist.author.clone(),
                        &playlist.id,
                        size,
                    );
                    response.on_hover_text(PAGES_TOOLTIP);
                }
                grid.end_row();
            }
        });
}
