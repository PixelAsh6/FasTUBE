//! Root layout: the blurred album backdrop behind everything, the merged
//! title bar, the left sidebar, the central page, the right drawer (queue
//! or lyrics, one at a time), the player bar at the bottom, and the seek
//! strip docked directly above it (its own thin bottom panel). Arrangement
//! follows the ytm-rs layout facts; panels use stock egui's unified
//! `Panel` API. With the M4.5 restyle the panels' own fills go transparent
//! so the backdrop shows through; the sidebar, the player bar, and the
//! drawers keep solid surfaces for readability.
//!
//! Panel order is load-bearing: egui docks each new panel into the space
//! the earlier ones left, so the first bottom panel (the player bar) sits
//! at the very bottom edge and the seek strip added right after it lands
//! directly above. Every page row paints inside a clipped panel or the
//! page scroll area, so nothing can escape over the player bar.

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
    // The seek strip docks above the player bar (the first bottom panel
    // takes the very bottom edge).
    seekbar::show(app, ui);
    sidebar::show(app, ui);
    drawer::show(app, ui);
    central(app, ui);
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
