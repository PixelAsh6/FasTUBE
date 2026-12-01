//! The feed card surfaces: the media card (square cover, title,
//! subtitle, the play disc on playable kinds) plus the two layouts the
//! pages lay them out in - the titled horizontal strip (home shelves,
//! new releases, the artist page's discography rows) and the wrapping
//! grid (the moods' playlist lists). Card clicks navigate (album ->
//! album page, artist -> artist page, playlist -> playlist page); the
//! disc plays the target, tagged so its button reads live.

use egui::{Align, Direction, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use fastube_core::models::{CardKind, MediaCard};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// The card cell's cover square (the tokens' shelf size).
const CARD: f32 = 168.0;
/// The artist circle's diameter inside its cell.
const CIRCLE: f32 = 140.0;
/// The card's play disc (the search page's card language).
const DISC: f32 = 30.0;
/// The strip card's text band under the art.
const TEXT_BAND: f32 = 44.0;

/// One titled horizontal strip: the section heading and the cards
/// scrolling sideways (the vertical wheel keeps paging the page).
pub fn shelf_strip(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    items: &[MediaCard],
) {
    if items.is_empty() {
        return;
    }
    theme::section_title(ui, palette, title);
    ui.add_space(8.0);
    egui::ScrollArea::horizontal()
        .id_salt(egui::Id::NULL.with("shelf-strip").with(title))
        .max_height(CARD + TEXT_BAND + 8.0)
        .show(ui, |strip| {
            strip.horizontal(|row| {
                row.spacing_mut().item_spacing.x = 16.0;
                for card in items {
                    media_card(app, row, palette, card);
                }
            });
        });
    ui.add_space(14.0);
}

/// A wrapping grid of cards (the mood pages' playlist lists).
pub fn card_grid(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, items: &[MediaCard]) {
    if items.is_empty() {
        return;
    }
    let per_row = ((ui.available_width() + 16.0) / (CARD + 16.0))
        .floor()
        .max(1.0) as usize;
    egui::Grid::new(egui::Id::NULL.with("card-grid"))
        .spacing(vec2(16.0, 16.0))
        .show(ui, |grid| {
            for group in items.chunks(per_row) {
                for card in group {
                    media_card(app, grid, palette, card);
                }
                grid.end_row();
            }
        });
}

/// One media card, shaped by its kind: square art for albums and
/// playlists (play disc on albums), a circle for artists (play disc),
/// a square with a play disc for tracks and videos. Click opens the
/// card's page (tracks and videos play instead); the disc always plays.
pub fn media_card(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, card: &MediaCard) {
    let round = card.kind == CardKind::Artist;
    let art = if round { CIRCLE } else { CARD };
    let cell = Rect::from_min_size(
        ui.cursor().left_top(),
        vec2(art, if round { art + 30.0 } else { art + TEXT_BAND }),
    );
    let response = ui.allocate_rect(cell, Sense::click());
    if ui.is_rect_visible(cell) {
        if response.hovered() {
            ui.painter()
                .rect_filled(cell, f32::from(TOKENS.radius.card), palette.ambient_hover());
        }
        let art_rect = if round {
            Rect::from_center_size(
                pos2(cell.center().x, cell.top() + art / 2.0),
                Vec2::splat(art),
            )
        } else {
            Rect::from_min_size(cell.left_top(), Vec2::splat(art))
        };
        let radius = if round {
            art / 2.0
        } else {
            f32::from(TOKENS.radius.card)
        };
        crate::cover::paint_cover(
            ui,
            palette,
            &app.covers,
            Some(card.id.as_str()),
            art_rect,
            radius,
            match card.kind {
                CardKind::Artist => Icon::User,
                CardKind::Playlist => Icon::ListMusic,
                _ => Icon::Music,
            },
        );

        // The title/subtitle band under the art (a centered name for the
        // artist circles, two stacked lines for the squares).
        let text_rect = Rect::from_min_max(
            pos2(cell.left(), art_rect.bottom() + 5.0),
            pos2(cell.right(), cell.bottom()),
        );
        let mut text = ui.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(if round {
                    Align::Center
                } else {
                    Align::Min
                })),
        );
        text.spacing_mut().item_spacing.y = 1.0;
        theme::text(&mut text, &card.title, theme::medium(13.0), palette.text);
        if !round && !card.subtitle.is_empty() {
            theme::text(
                &mut text,
                &card.subtitle,
                theme::regular(11.5),
                palette.secondary,
            );
        }

        // The play disc on the art's bottom-right corner (registered
        // after the cell, so it wins the hit test on its own pixels).
        // Playlists carry no disc: their page is the destination (YTM
        // queues playlists from inside the page).
        let playable = match card.kind {
            CardKind::Album => Some(PlayOrigin::Album(card.id.clone())),
            CardKind::Artist => Some(PlayOrigin::Artist(card.id.clone())),
            CardKind::Track | CardKind::Video => Some(PlayOrigin::Song(card.id.clone())),
            CardKind::Playlist => None,
        };
        if let Some(target) = playable {
            let disc_rect = Rect::from_center_size(
                pos2(art_rect.right() - 18.0, art_rect.bottom() - 18.0),
                Vec2::splat(DISC),
            );
            let mut disc = ui.new_child(
                UiBuilder::new()
                    .max_rect(disc_rect)
                    .layout(Layout::centered_and_justified(Direction::LeftToRight)),
            );
            let (disc_response, is_target) = crate::ui::pages::search::card_play_button(
                app, &mut disc, palette, DISC, &target, &card.id,
            );
            if disc_response.clicked() && !is_target {
                match target {
                    PlayOrigin::Album(_) => app.play_album_tracks(&card.id),
                    PlayOrigin::Artist(_) => app.play_artist_top_songs(&card.id),
                    PlayOrigin::Song(_) | PlayOrigin::Playlist(_) => {
                        app.play_track(card_to_track(card))
                    }
                    PlayOrigin::None => {}
                }
            } else if disc_response.clicked() {
                app.toggle_current_playback();
            }
        }
    }
    // The card's own click navigates (tracks and videos play instead).
    if response.clicked() {
        match card.kind {
            CardKind::Album => app.nav.go(Route::Album(card.id.clone())),
            CardKind::Artist => app.nav.go(Route::Artist(card.id.clone())),
            CardKind::Playlist => app.nav.go(Route::Collection(card.id.clone())),
            CardKind::Track | CardKind::Video => app.play_track(card_to_track(card)),
        }
    }
    let label = format!(
        "{} {}",
        match card.kind {
            CardKind::Album => "Open album",
            CardKind::Artist => "Open artist",
            CardKind::Playlist => "Open playlist",
            CardKind::Track => "Play",
            CardKind::Video => "Play video",
        },
        card.title
    );
    let response = response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.clone())
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// The playable stand-in a track/video card queues (the card's own
/// display strings; durations ride the resolve).
fn card_to_track(card: &MediaCard) -> fastube_core::models::Track {
    fastube_core::models::Track {
        video_id: card.id.clone(),
        title: card.title.clone(),
        author: card.subtitle.clone(),
        duration_secs: 0,
        thumbnail_url: card.thumbnail_url.clone(),
        is_music: card.kind == CardKind::Track,
        is_episode: false,
        album_id: None,
        artist_id: None,
    }
}
