//! The artist page: the hero (round photo, name, the subscriber or
//! audience line, the big play disc queuing the top songs) over the
//! Top songs list and the discography shelves (Albums, Singles) as
//! card strips.

use fastube_core::models::Track;

use crate::app::{FastubeApp, LoadedPage, PageKind};
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::ui::components::card_strip::shelf_strip;
use crate::ui::components::hero::{HeroClicks, HeroLink, HeroSpec, hero, play_is_toggle};
use crate::ui::components::track_row::{handle_clicks, show_add_for, track_row};

use super::album::row_model;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let Route::Artist(id) = app.nav.route.clone() else {
        return;
    };
    ui.add_space(12.0);
    app.ensure_page(&id, PageKind::Artist);
    let Some(LoadedPage::Artist(page)) = app.pages.get(&id).cloned() else {
        super::page_states::loading_or_missing(app, ui, palette, &id, "artist");
        return;
    };

    let origin = PlayOrigin::Artist(page.channel_id.clone());
    // The audience line: the subscriber count first (the spec's wording),
    // the monthly audience when the page words only that.
    let audience = page
        .subscriber_count
        .clone()
        .or_else(|| page.monthly_listeners.clone())
        .unwrap_or_default();
    let HeroClicks { play, .. } = hero(
        app,
        ui,
        palette,
        HeroSpec {
            kind: "Artist",
            title: &page.name,
            // The artist hero names no other page: the name is the
            // title, the count is the meta line.
            links: Vec::<HeroLink>::new(),
            meta: Some(&audience),
            cover_key: &page.channel_id,
            round: true,
            origin: origin.clone(),
        },
    );
    if play.clicked() {
        if play_is_toggle(app, &origin) {
            app.toggle_current_playback();
        } else {
            app.play_collection(origin, page.top_tracks.clone());
        }
    }

    ui.add_space(10.0);
    if !page.top_tracks.is_empty() {
        theme::section_title(ui, palette, "Top songs");
        ui.add_space(6.0);
        let show_add = show_add_for(app);
        for track in top_tracks(&page) {
            let clicks = track_row(
                ui,
                palette,
                &app.covers,
                row_model(app, &track, None, show_add),
            );
            handle_clicks(app, palette, clicks, &track);
            ui.add_space(2.0);
        }
        ui.add_space(12.0);
    }
    for shelf in &page.shelves {
        shelf_strip(app, ui, palette, &shelf.title, &shelf.items);
    }
    if let Some(about) = &page.about {
        ui.add_space(6.0);
        theme::section_title(ui, palette, "About");
        ui.add_space(4.0);
        theme::subtle(ui, palette, &ellipsize(about, 280));
    }
}

/// The top tracks borrowed for the rows (the clone keeps the borrow
/// checker happy while `app` feeds them; a top-songs shelf is a few
/// dozen small rows).
fn top_tracks(page: &fastube_core::models::ArtistPage) -> Vec<Track> {
    page.top_tracks.clone()
}

/// Long about text folds to a paragraph-sized preview.
fn ellipsize(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max_chars).collect();
    format!("{cut}...")
}
