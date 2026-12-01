//! The mood page: one mood's playlist list (the explore tile's
//! destination), a wrapping grid of playlist cards. Cached by the
//! mood's browse params; the tile title words the heading.

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::components::card_strip::card_grid;

use super::page_states;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let (params, title) = match app.nav.route.clone() {
        crate::state::nav::Route::Mood(params, title) => (params, title),
        _ => return,
    };
    ui.add_space(12.0);
    app.ensure_mood_playlists(&params);
    theme::text(ui, &title, theme::semibold(22.0), palette.text);
    ui.add_space(4.0);
    theme::subtle(ui, palette, "Mood & genre playlists");
    ui.add_space(12.0);

    // The list clones out of the cache first: the grid needs the whole
    // app (the cards navigate and play), so the cache borrow must end
    // before the cards draw.
    let playlists = app.mood_playlists.get(&params).cloned();
    match playlists {
        Some(list) if list.is_empty() => {
            page_states::mood_loading(ui, palette, false);
        }
        Some(list) => {
            let cards: Vec<fastube_core::models::MediaCard> = list
                .iter()
                .map(|p| fastube_core::models::MediaCard {
                    id: p.id.clone(),
                    kind: fastube_core::models::CardKind::Playlist,
                    title: p.title.clone(),
                    subtitle: if p.count > 0 {
                        format!("{} songs", p.count)
                    } else {
                        String::new()
                    },
                    thumbnail_url: p.thumbnail_url.clone(),
                })
                .collect();
            card_grid(app, ui, palette, &cards);
        }
        None => page_states::mood_loading(ui, palette, app.is_mood_loading(&params)),
    }
}
