//! The playlist page: the shared hero (squircle cover, kind label,
//! title, owner link, meta, description preview, the round play disc +
//! Shuffle pill) over the account-playlist management (an ellipsis menu
//! with rename / two-step delete for owned lists), then the track
//! TABLE: the header row (# / TITLE / ALBUM / DATE ADDED / clock) over
//! an invisible grid with fixed column positions and spacing between
//! rows. The API words no date-added, so that cell renders blank with
//! its spacing preserved (the user's explicit rule: missing data is a
//! blank cell, never a collapsed column).

use egui::{Align, Color32, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use fastube_core::models::Track;

use crate::app::{FastubeApp, LoadedPage, PageKind};
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::hero::{HeroClicks, HeroLink, HeroSpec, hero, play_is_toggle};
use crate::ui::components::track_row::{
    TrackRowClicks, handle_clicks, overlay_click, show_add_for,
};
use crate::util::format_duration_secs;

/// The table's header row height.
const HEADER_HEIGHT: f32 = 26.0;
/// A table row's height (room for the 40 px art and the two text lines).
const ROW_HEIGHT: f32 = 48.0;
/// The row's art square.
const ART: f32 = 40.0;
/// The gap between rows (the reference table breathes between entries).
const ROW_GAP: f32 = 4.0;
/// The + button's square hit area (the row cluster's language).
const ADD_SIZE: f32 = 18.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let Route::Collection(id) = app.nav.route.clone() else {
        return;
    };
    app.ensure_page(&id, PageKind::Playlist);
    let Some(LoadedPage::Playlist(page)) = app.pages.get(&id).cloned() else {
        super::page_states::loading_or_missing(app, ui, palette, &id, "playlist");
        return;
    };
    let owned = app.playlists.iter().any(|p| p.id == page.id);

    let origin = PlayOrigin::Playlist(page.id.clone());
    let links = vec![HeroLink {
        label: &page.author,
        browse_id: page.author_browse_id.as_deref(),
    }];
    let HeroClicks {
        play,
        shuffle,
        links,
    } = hero(
        app,
        ui,
        palette,
        HeroSpec {
            kind: "Playlist",
            title: &page.title,
            links,
            meta: Some(&page.second_subtitle),
            description: page.description.as_deref(),
            cover_key: &page.id,
            round: false,
            origin: origin.clone(),
        },
    );
    if play.clicked() {
        if play_is_toggle(app, &origin) {
            app.toggle_current_playback();
        } else {
            app.play_playlist(&page.id, page.tracks.clone());
        }
    }
    if shuffle.clicked() {
        app.play_collection_shuffled(origin, page.tracks.clone());
    }
    for (browse_id, response) in links {
        if response.clicked() {
            app.nav.go(Route::Artist(browse_id));
        }
    }

    // The owned-playlist management: an ellipsis menu with Rename (the
    // inline edit the hero title becomes) and the two-step delete.
    if owned {
        management_menu(app, ui, palette, &page.id);
    }
    // The inline rename edit (the menu's Rename turned the hero title
    // into this field).
    if app.renaming.as_deref() == Some(page.id.as_str()) {
        rename_edit(app, ui, palette, &page.id, &page.title);
    }

    ui.add_space(10.0);
    if page.tracks.is_empty() {
        theme::subtle(ui, palette, "This playlist is empty.");
        return;
    }
    playlist_table(app, ui, palette, &page.id, &page.tracks);
}

/// The ellipsis menu: Rename starts the inline edit, Delete arms then
/// deletes on the second press within a few seconds. Placed as its own
/// row right under the hero's controls, where the management actions
/// used to word themselves as pills.
fn management_menu(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, playlist_id: &str) {
    let response = theme::icon_button(
        ui,
        Icon::Ellipsis,
        16.0,
        palette.secondary,
        palette.text,
        "Playlist options",
    );
    let armed = app.is_delete_armed(playlist_id);
    egui::Popup::menu(&response)
        .align(egui::RectAlign::BOTTOM_START)
        .gap(6.0)
        .show(|ui| {
            if ui.button("Rename").clicked() {
                app.renaming = Some(playlist_id.to_owned());
                app.renaming_buffer = None;
                ui.close();
            }
            let label = if armed { "Delete for sure?" } else { "Delete" };
            if ui.button(label).clicked() {
                app.delete_playlist(playlist_id.to_owned());
                ui.close();
            }
        });
}

/// The inline rename edit: the field starts from the current title;
/// typing persists in the buffer between frames; Enter or Save commits.
fn rename_edit(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    playlist_id: &str,
    title: &str,
) {
    ui.add_space(4.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;
        let mut edited = app
            .renaming_buffer
            .clone()
            .unwrap_or_else(|| title.to_owned());
        let field = egui::TextEdit::singleline(&mut edited)
            .font(theme::regular(14.0))
            .desired_width(280.0);
        let response = row.add(field);
        let commit =
            response.lost_focus() && row.input(|input| input.key_pressed(egui::Key::Enter));
        let saved = theme::pill_button(row, palette, "Save", true).clicked();
        let cancelled = theme::pill_button(row, palette, "Cancel", false).clicked();
        if cancelled {
            app.renaming = None;
            app.renaming_buffer = None;
        } else if saved || commit {
            app.rename_playlist(playlist_id.to_owned(), edited);
            app.renaming = None;
            app.renaming_buffer = None;
        } else {
            app.renaming_buffer = Some(edited);
        }
    });
}

/// The playlist table: the header row over the invisible grid. Column
/// positions are fixed offsets/fractions of the table's width, so every
/// row lines up; a narrow window clamps the ALBUM column rather than
/// squeezing the TITLE column away.
fn playlist_table(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    playlist_id: &str,
    tracks: &[Track],
) {
    let width = ui.available_width();
    // The fixed column layout: the number cell, the art, the title
    // block, then the fraction-positioned ALBUM and DATE ADDED columns
    // and the right-aligned duration.
    let title_x = 8.0 + 28.0 + 40.0 + 12.0;
    let album_x = (width * 0.44).max(title_x + 170.0);
    let date_x = (album_x + (width - album_x) * 0.5).min(width - 150.0);
    let duration_right = width - 10.0;

    // The header row: small-caps dim labels over the grid's columns;
    // the clock sits where the durations land.
    let (header_rect, _) = ui.allocate_exact_size(vec2(width, HEADER_HEIGHT), Sense::hover());
    if ui.is_rect_visible(header_rect) {
        let header_cy = header_rect.center().y;
        let painter = ui.painter();
        let label = |x: f32, text: &str, align: egui::Align2| {
            painter.text(
                pos2(header_rect.left() + x, header_cy),
                align,
                text,
                theme::semibold(11.0),
                palette.dim,
            );
        };
        label(10.0 + 14.0, "#", egui::Align2::CENTER_CENTER);
        label(title_x, "TITLE", egui::Align2::LEFT_CENTER);
        label(album_x, "ALBUM", egui::Align2::LEFT_CENTER);
        label(date_x, "DATE ADDED", egui::Align2::LEFT_CENTER);
        theme::paint_icon(
            ui,
            Icon::Clock,
            Rect::from_center_size(
                pos2(header_rect.left() + duration_right - 12.0, header_cy),
                Vec2::splat(14.0),
            ),
            14.0,
            palette.dim,
        );
    }
    ui.add_space(4.0);

    let current_id = app.current_video_id();
    let show_add = show_add_for(app);
    for (index, track) in tracks.iter().enumerate() {
        let current = current_id.as_deref() == Some(track.video_id.as_str());
        let resolving = app.is_resolving(&track.video_id);
        let clicks = table_row(
            ui,
            palette,
            &app.covers,
            track,
            index + 1,
            current,
            resolving,
            show_add,
            playlist_id,
            title_x,
            album_x,
            duration_right,
        );
        // The row rule everywhere: the body plays, the title opens the
        // album, the artist line opens the artist, the + opens the picker.
        handle_clicks(app, palette, clicks, track);
        ui.add_space(ROW_GAP);
    }
}

/// One table row: the number, the art, the TITLE block (title over the
/// artist line), the ALBUM cell, the blank DATE ADDED cell, and the
/// right-aligned duration. Clicks follow the row rule everywhere: the
/// body plays, the title opens the album, the artist line opens the
/// artist, the hover + opens the picker.
#[allow(clippy::too_many_arguments)]
fn table_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    track: &Track,
    number: usize,
    current: bool,
    resolving: bool,
    show_add: bool,
    playlist_id: &str,
    title_x: f32,
    album_x: f32,
    duration_right: f32,
) -> TrackRowClicks {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click());
    let hovered = response.hovered() || response.has_focus();
    let mut clicks = TrackRowClicks {
        body: response,
        title: None,
        artist: None,
        add: None,
    };
    if !ui.is_rect_visible(rect) {
        return clicks;
    }
    let painter = ui.painter().clone();
    let radius = f32::from(TOKENS.radius.thumb);
    if current {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(radius as u8),
            theme::blend(palette.surface, palette.accent, 0.16),
        );
    } else if hovered {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(radius as u8),
            palette.ambient_hover(),
        );
    }
    let cy = rect.center().y;

    // The number cell.
    painter.text(
        pos2(rect.left() + 10.0 + 14.0, cy),
        egui::Align2::CENTER_CENTER,
        number.to_string(),
        theme::regular(13.0),
        if current { palette.accent } else { palette.dim },
    );

    // The art: the row's cover when the store holds it (the row art the
    // reference carries), the placeholder otherwise. Hover dims it and
    // stands a plain white play triangle over it (the rows' language).
    let art_rect = Rect::from_min_size(
        pos2(rect.left() + 10.0 + 28.0 + 6.0, cy - ART / 2.0),
        Vec2::splat(ART),
    );
    crate::cover::paint_cover(
        ui,
        palette,
        covers,
        Some(track.video_id.as_str()),
        art_rect,
        radius,
        Icon::Music,
    );
    if hovered && !current {
        painter.rect_filled(
            art_rect,
            egui::CornerRadius::same(radius as u8),
            Color32::from_black_alpha(70),
        );
        theme::paint_icon(
            ui,
            Icon::PlayFilled,
            art_rect,
            ART * 0.55,
            Color32::from_white_alpha(204),
        );
    }

    // The TITLE block: the title (white, or accent while playing) over
    // the artist line, each truncated inside its column.
    let title_right = album_x - 20.0;
    let mut text_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(rect.left() + title_x, cy - 17.0),
                pos2(rect.left() + title_right, cy + 17.0),
            ))
            .layout(egui::Layout::top_down(Align::Min)),
    );
    text_ui.spacing_mut().item_spacing.y = 1.0;
    text_ui.spacing_mut().interact_size.y = 16.0;
    let title_color = if current {
        palette.accent
    } else {
        palette.text
    };
    let title = theme::text(&mut text_ui, &track.title, theme::medium(14.0), title_color);
    let artist_is_link = track.artist_id.is_some();
    let artist_color = if current {
        palette.accent
    } else if artist_is_link && hovered {
        palette.text
    } else if hovered || current {
        palette.secondary
    } else {
        palette.dim
    };
    let artist = theme::text(
        &mut text_ui,
        &track.author,
        theme::regular(12.5),
        artist_color,
    );
    // The click overlays register after the row's own hit target, so
    // they win the pixels they cover (the track rows' rule).
    if track.album_id.is_some() {
        clicks.title = Some(overlay_click(ui, title.rect, "album page"));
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
        clicks.artist = Some(overlay);
    }

    // The ALBUM cell (blank when the row words none), then the always
    // present blank DATE ADDED cell (the API words no date-added; the
    // column keeps its width either way).
    if let Some(album) = &track.album
        && !album.is_empty()
    {
        painter.text(
            pos2(rect.left() + album_x, cy),
            egui::Align2::LEFT_CENTER,
            album,
            theme::regular(12.5),
            palette.secondary,
        );
    }

    // The right cluster: the resolving spinner or the duration, then the
    // hover + button (the picker's entry point).
    let mut cluster_x = duration_right;
    if show_add {
        cluster_x -= ADD_SIZE + 8.0;
    }
    let duration_width = 44.0;
    let duration_left = cluster_x - duration_width;
    if resolving {
        let mut spinner_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    pos2(rect.left() + duration_left, cy - 8.0),
                    pos2(rect.left() + cluster_x, cy + 8.0),
                ))
                .layout(egui::Layout::centered_and_justified(
                    egui::Direction::LeftToRight,
                )),
        );
        theme::spinner(&mut spinner_ui, 14.0, palette.accent);
    } else if track.duration_secs > 0 {
        painter.text(
            pos2(rect.left() + cluster_x, cy),
            egui::Align2::RIGHT_CENTER,
            format_duration_secs(track.duration_secs),
            theme::regular(12.5),
            if current {
                palette.accent
            } else {
                palette.secondary
            },
        );
    }
    if show_add {
        let desired = Rect::from_min_size(
            pos2(rect.left() + duration_right - ADD_SIZE, cy - ADD_SIZE / 2.0),
            Vec2::splat(ADD_SIZE),
        );
        let add_response = ui.allocate_rect(desired, Sense::click());
        add_response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                format!("Add {} to a playlist", track.title),
            )
        });
        let reveal = theme::fade(
            ui.ctx(),
            egui::Id::NULL
                .with("playlist-table-add")
                .with(playlist_id)
                .with(&track.video_id),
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
        clicks.add = Some(add_response.on_hover_text("Add to playlist"));
    }

    clicks.body.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{} by {}", track.title, track.author),
        )
    });
    theme::focus_ring(ui, &clicks.body);
    clicks
}
