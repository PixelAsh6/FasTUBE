//! The pages: search results, the Home hero, the Explore stub, and the
//! Settings page (close-to-tray and the recognition device placeholders).

pub mod explore;
pub mod home;
pub mod search;
pub mod settings;

use crate::app::FastubeApp;
use crate::state::nav::Route;
use crate::theme::Palette;

/// Dispatches to the page for the current route.
pub fn dispatch(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    match app.nav.route.clone() {
        Route::Home => home::show(app, ui, palette),
        Route::Explore => explore::show(ui, palette),
        Route::Search => search::show(app, ui, palette),
        Route::Settings => settings::show(app, ui, palette),
        Route::Collection(_) => explore::show(ui, palette),
    }
}
