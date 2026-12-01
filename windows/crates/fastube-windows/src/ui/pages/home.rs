//! The Home page: the signed-in home feed's shelves (mixes,
//! recommended albums and artists, quick picks) or, signed out, the
//! explore content plus a sign-in hint banner. The hour-aware greeting
//! keeps the page's identity above the feed.

use egui::{Sense, vec2};

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::components::card_strip::shelf_strip;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(12.0);
    theme::text(
        ui,
        greeting(),
        theme::bold(crate::tokens::TOKENS.type_.size_greeting),
        palette.text,
    );
    ui.add_space(8.0);

    if app.signed_in {
        app.ensure_home();
        // The feed clones out of the app first: the strips need the
        // whole app (their cards navigate and play), so the state
        // borrow must end before the strips draw.
        let feed = app.home.clone();
        match feed {
            Some(feed) if feed.shelves.is_empty() => {
                theme::subtle(ui, palette, "The home feed is empty right now.");
            }
            Some(feed) => {
                for shelf in &feed.shelves {
                    shelf_strip(app, ui, palette, &shelf.title, &shelf.items);
                }
            }
            None if app.home_pending => {
                ui.add_space(8.0);
                ui.horizontal(|row| {
                    row.spacing_mut().item_spacing.x = 8.0;
                    theme::spinner(row, 18.0, palette.accent);
                    theme::subtle(row, palette, "Loading your home feed...");
                });
                ui.add_space(8.0);
            }
            None => {
                theme::subtle(
                    ui,
                    palette,
                    "The home feed could not load. The refresh button retries.",
                );
            }
        }
    } else {
        // Signed out: the explore content stands in, under a hint banner
        // that offers the sign-in.
        sign_in_banner(app, ui, palette);
        ui.add_space(16.0);
        super::explore::content(app, ui, palette);
    }
}

/// The sign-in hint banner: a quiet accent-washed strip offering the
/// account's home feed.
fn sign_in_banner(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Sign in"));
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            palette.ambient_active_hover()
        } else {
            palette.ambient_active()
        };
        ui.painter()
            .rect_filled(rect, f32::from(crate::tokens::TOKENS.radius.card), fill);
        ui.painter().text(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Sign in to bring your mixes and recommendations home.",
            theme::semibold(13.5),
            palette.text,
        );
        ui.painter().text(
            egui::pos2(rect.right() - 16.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "Sign in",
            theme::semibold(13.0),
            palette.text,
        );
    }
    theme::focus_ring(ui, &response);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        app.begin_signin();
    }
}

/// The hour-aware greeting. std has no local-timezone API, so the hour is
/// UTC; a proper local greeting rides the OS-integration milestone (M7).
fn greeting() -> String {
    let hour = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| (since.as_secs() / 3600) % 24)
        .unwrap_or(12);
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_greeting_is_one_of_four() {
        let g = super::greeting();
        assert!(
            [
                "Good morning",
                "Good afternoon",
                "Good evening",
                "Good night"
            ]
            .contains(&g.as_str()),
            "unexpected greeting {g}"
        );
    }
}
