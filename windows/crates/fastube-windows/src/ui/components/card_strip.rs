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
        // Albums, artists, tracks and videos keep the always-visible
        // disc; PLAYLIST cards reveal theirs on hover (the mood-card
        // verdict) and queue the playlist (browse path, origin-tagged -
        // the page fetches and the listing queues on arrival).
        let playable = match card.kind {
            CardKind::Album => Some(PlayOrigin::Album(card.id.clone())),
            CardKind::Artist => Some(PlayOrigin::Artist(card.id.clone())),
            CardKind::Track | CardKind::Video => Some(PlayOrigin::Song(card.id.clone())),
            CardKind::Playlist => Some(PlayOrigin::Playlist(card.id.clone())),
        };
        if let Some(target) = playable {
            let hover_reveal = card.kind == CardKind::Playlist;
            let reveal = if hover_reveal {
                theme::fade(
                    ui.ctx(),
                    egui::Id::NULL.with("card-disc").with(&card.id),
                    response.hovered(),
                    TOKENS.motion.hover_fade_ms,
                )
            } else {
                1.0
            };
            if reveal > 0.02 {
                let disc_rect = Rect::from_center_size(
                    pos2(art_rect.right() - 18.0, art_rect.bottom() - 18.0),
                    Vec2::splat(DISC),
                );
                if hover_reveal {
                    playlist_card_play_button(
                        app, ui, palette, card, disc_rect, &target, &card.id, reveal,
                    );
                } else {
                    let mut disc = ui.new_child(
                        UiBuilder::new()
                            .max_rect(disc_rect)
                            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
                    );
                    let (disc_response, is_target) = crate::ui::pages::search::card_play_button(
                        app, &mut disc, palette, DISC, &target, &card.id,
                    );
                    if disc_response.clicked() {
                        if is_target {
                            app.toggle_current_playback();
                        } else {
                            play_card_target(app, card, &target);
                        }
                    }
                }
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
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.clone())
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// Dispatches a card disc's click to its target's play path (the shared
/// wiring of the always-visible and the hover-revealed discs).
fn play_card_target(app: &mut FastubeApp, card: &MediaCard, target: &PlayOrigin) {
    match target {
        PlayOrigin::Album(_) => app.play_album_tracks(&card.id),
        PlayOrigin::Artist(_) => app.play_artist_top_songs(&card.id),
        PlayOrigin::Playlist(_) => app.play_playlist_from_card(&card.id),
        PlayOrigin::Song(_) => app.play_track(card_to_track(card)),
        PlayOrigin::None => {}
    }
}

/// The playlist card's hover-revealed disc: the same live target and
/// spinner states as the search page's [`crate::ui::pages::search::
/// card_play_button`], painted here so the whole disc fades with the
/// hover reveal (gamma-multiplied fills, the accent disc's language).
#[allow(clippy::too_many_arguments)]
fn playlist_card_play_button(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    card: &MediaCard,
    disc_rect: Rect,
    target: &PlayOrigin,
    id: &str,
    reveal: f32,
) {
    let mut disc = ui.new_child(
        UiBuilder::new()
            .max_rect(disc_rect)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    let is_target = &app.playback.origin == target;
    let busy = app.is_fetching_collection(id);
    let playing = app
        .player
        .as_ref()
        .is_some_and(|player| player.status().playing);
    let (rect, response) = disc.allocate_exact_size(Vec2::splat(DISC), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            disc.is_enabled(),
            if is_target && playing {
                "Pause"
            } else {
                "Play"
            },
        )
    });
    if disc.is_rect_visible(rect) {
        let hovered = response.hovered();
        if busy {
            // The page fetch is out: a spinner stands in for the disc.
            let mut spinner_ui = disc.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::centered_and_justified(Direction::LeftToRight)),
            );
            theme::spinner(
                &mut spinner_ui,
                DISC * 0.55,
                palette.accent.gamma_multiply(reveal),
            );
        } else {
            let icon = if is_target && playing {
                Icon::PauseFilled
            } else {
                Icon::PlayFilled
            };
            let fill = if hovered {
                palette.accent_hover
            } else {
                palette.accent
            };
            disc.painter()
                .circle_filled(rect.center(), DISC / 2.0, fill.gamma_multiply(reveal));
            theme::paint_icon(
                &disc,
                icon,
                rect,
                DISC * 0.46,
                palette.on_accent.gamma_multiply(reveal),
            );
        }
    }
    let tip = if is_target && playing {
        "Pause"
    } else {
        "Play"
    };
    let response = response.on_hover_text(tip);
    if response.clicked() {
        if is_target {
            app.toggle_current_playback();
        } else {
            play_card_target(app, card, target);
        }
    }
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
        album: None,
    }
}
