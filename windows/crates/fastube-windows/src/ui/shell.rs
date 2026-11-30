//! Root layout: the blurred album backdrop behind everything, the merged
//! title bar, the left sidebar, the central page, the right drawer (queue
//! or lyrics, one at a time), the bottom player bar, and the seek strip
//! along the window's top edge. Arrangement follows the ytm-rs layout
//! facts; panels use stock egui's unified `Panel` API. With the M4.5
//! restyle the panels' own fills go transparent so the backdrop shows
//! through; the player bar and the drawers keep solid surfaces for
//! readability.

use egui::Margin;

use crate::app::FastubeApp;
use crate::ui::{drawer, pages, player_bar, seekbar, sidebar, title_bar};

pub fn draw(app: &mut FastubeApp, ui: &mut egui::Ui) {
    // The backdrop paints the whole window before any panel: blurred art
    // (or the flat base) plus the dark overlay.
    let palette = app.palette();
    app.backdrop.draw(ui, &palette, ui.max_rect());
    title_bar::show(app, ui);
    player_bar::show(app, ui);
    sidebar::show(app, ui);
    drawer::show(app, ui);
    central(app, ui);
    // The seek strip registers last, so the window's topmost few pixels
    // answer to it before the title-bar widgets underneath.
    seekbar::show(app, ui, &palette);
}

/// The page area: the transparent content plane over the backdrop, the
/// page inside the side padding.
fn central(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(egui::Color32::TRANSPARENT)
                .inner_margin(Margin::ZERO),
        )
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("page-scroll")
                .show(ui, |ui| {
                    // The page's side padding (the reference keeps text off the
                    // sidebar border and off the right edge).
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 24,
                            right: 24,
                            top: 0,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            pages::dispatch(app, ui, &palette);
                        });
                });
        });
}
