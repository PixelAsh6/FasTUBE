//! The album page: the shared hero (ambient-tinted cover, title, artist
//! link, year, the big play disc queuing the whole album) over the
//! numbered track listing with durations. Reached from any album card
//! or a row title click; every hop rides the back/forward stacks.

use fastube_core::models::Track;

use crate::app::{FastubeApp, LoadedPage, PageKind};
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::ui::components::hero::{HeroClicks, HeroLink, HeroSpec, hero, play_is_toggle};
use crate::ui::components::track_row::{TrackRow, handle_clicks, show_add_for, track_row};

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let Route::Album(id) = app.nav.route.clone() else {
        return;
    };
    ui.add_space(12.0);
    app.ensure_page(&id, PageKind::Album);
    let Some(LoadedPage::Album(page)) = app.pages.get(&id).cloned() else {
        super::page_states::loading_or_missing(app, ui, palette, &id, "album");
        return;
    };

    let origin = PlayOrigin::Album(page.id.clone());
    let links = vec![HeroLink {
        label: &page.artist,
        browse_id: page.artist_browse_id.as_deref(),
    }];
    // The meta line: the year first, then the count/length wording the
    // header words (either part may be absent).
    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(year) = &page.year
        && !year.is_empty()
    {
        meta_parts.push(year.clone());
    }
    if !page.second_subtitle.is_empty() {
        meta_parts.push(page.second_subtitle.clone());
    }
    let meta = meta_parts.join(" • ");
    let HeroClicks {
        play,
        shuffle,
        links,
    } = hero(
        app,
        ui,
        palette,
        HeroSpec {
            kind: "Album",
            title: &page.title,
            links,
            meta: Some(&meta),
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
            app.play_collection(origin.clone(), page.tracks.clone());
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

    ui.add_space(10.0);
    if page.tracks.is_empty() {
        theme::subtle(ui, palette, "The album's listing is empty.");
        return;
    }
    theme::section_title(ui, palette, "Tracks");
    ui.add_space(6.0);
    let show_add = show_add_for(app);
    for (index, track) in page.tracks.iter().enumerate() {
        let clicks = track_row(
            ui,
            palette,
            &app.covers,
            row_model(app, track, Some(index as u32 + 1), show_add),
        );
        handle_clicks(app, palette, clicks, track);
        ui.add_space(2.0);
    }
}

/// The page rows' shared model: current/playing/resolving state, the
/// ordinal for a numbered listing, the + signed-in.
pub(crate) fn row_model<'a>(
    app: &FastubeApp,
    track: &'a Track,
    number: Option<u32>,
    show_add: bool,
) -> TrackRow<'a> {
    let current_id = app.current_video_id();
    let playing = app
        .player
        .as_ref()
        .is_some_and(|player| player.status().playing);
    TrackRow {
        track,
        current: current_id.as_deref() == Some(track.video_id.as_str()),
        playing,
        resolving: app.is_resolving(&track.video_id),
        compact: false,
        show_duration: true,
        number,
        show_add,
    }
}
