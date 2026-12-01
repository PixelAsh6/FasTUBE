//! The pages: search results, the home feed, explore (moods + new
//! releases), the album / artist / playlist / mood pages, and the
//! Settings page.

pub mod album;
pub mod artist;
pub mod explore;
pub mod home;
pub mod mood;
pub mod page_states;
pub mod playlist;
pub mod search;
pub mod settings;

use crate::app::FastubeApp;
use crate::state::nav::Route;
use crate::theme::Palette;

/// Dispatches to the page for the current route. Every route here is a
/// push on the back/forward stacks (nav.go); the page fns only read the
/// route.
pub fn dispatch(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    match app.nav.route.clone() {
        Route::Home => home::show(app, ui, palette),
        Route::Explore => explore::show(app, ui, palette),
        Route::Search => search::show(app, ui, palette),
        Route::Settings => settings::show(app, ui, palette),
        Route::Collection(_) => playlist::show(app, ui, palette),
        Route::Album(_) => album::show(app, ui, palette),
        Route::Artist(_) => artist::show(app, ui, palette),
        Route::Mood(_, _) => mood::show(app, ui, palette),
    }
}
