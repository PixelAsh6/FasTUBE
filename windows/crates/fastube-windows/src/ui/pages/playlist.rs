//! The playlist page: the hero (cover, title, owner link, count line,
//! the big play disc queuing the playlist) over the track rows, plus
//! the account-playlist management for owned lists: rename (inline
//! edit) and the two-step delete. Community and account playlists share
//! the page; the management row only words itself when the sidebar's
//! account list holds the id.

use crate::app::{FastubeApp, LoadedPage, PageKind};
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::ui::components::hero::{HeroClicks, HeroLink, HeroSpec, hero, play_is_toggle};
use crate::ui::components::track_row::{handle_clicks, show_add_for, track_row};

use super::album::row_model;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let Route::Collection(id) = app.nav.route.clone() else {
        return;
    };
    ui.add_space(12.0);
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
    let HeroClicks { play, links } = hero(
        app,
        ui,
        palette,
        HeroSpec {
            kind: "Playlist",
            title: &page.title,
            links,
            meta: Some(&page.second_subtitle),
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
    for (browse_id, response) in links {
        if response.clicked() {
            app.nav.go(Route::Artist(browse_id));
        }
    }

    // The owned-playlist management row: rename (inline edit in the
    // hero's place) and the two-step delete.
    if owned {
        ui.add_space(4.0);
        management_row(app, ui, palette, &page.id, &page.title);
        ui.add_space(4.0);
    }

    ui.add_space(10.0);
    if page.tracks.is_empty() {
        theme::subtle(ui, palette, "This playlist is empty.");
        return;
    }
    let show_add = show_add_for(app);
    for track in &page.tracks {
        let clicks = track_row(
            ui,
            palette,
            &app.covers,
            row_model(app, track, None, show_add),
        );
        handle_clicks(app, palette, clicks, track);
        ui.add_space(2.0);
    }
}

/// The owned-playlist management row: Rename turns the hero title into
/// an edit field; Delete arms, then deletes on the second press within
/// a few seconds.
fn management_row(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    playlist_id: &str,
    title: &str,
) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 8.0;

        if app.renaming.as_deref() == Some(playlist_id) {
            // The inline edit: the field starts from the current title;
            // typing persists in the buffer between frames.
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
        } else {
            if theme::pill_button(row, palette, "Rename", false).clicked() {
                app.renaming = Some(playlist_id.to_owned());
                app.renaming_buffer = None;
            }
            let armed = app.is_delete_armed(playlist_id);
            let label = if armed { "Delete for sure?" } else { "Delete" };
            let delete = theme::pill_button(row, palette, label, armed);
            if delete.clicked() {
                app.delete_playlist(playlist_id.to_owned());
            }
            delete.on_hover_text(if armed {
                "This removes the playlist from your account."
            } else {
                "Press again to confirm."
            });
        }
    });
}
