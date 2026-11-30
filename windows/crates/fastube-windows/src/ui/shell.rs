//! Root layout: the blurred album backdrop behind everything, the merged
//! title bar, the left sidebar, the central page, the right drawer (queue
//! or lyrics, one at a time), the player bar at the bottom, and the seek
//! strip floating over the content's last pixels exactly on the boundary
//! to the bar. Arrangement follows the ytm-rs layout facts; panels use
//! stock egui's unified `Panel` API. With the M4.5 restyle the panels'
//! own fills go transparent so the backdrop shows through; the sidebar
//! and the player bar wash a translucent ambient gradient over it (the
//! drawers keep solid surfaces for readability).
//!
//! Panel order is load-bearing: egui docks each new panel into the space
//! the earlier ones left, so the first bottom panel (the player bar) sits
//! at the very bottom edge and the content above it runs flush - the
//! round-3 verdict removed the seek strip's own band (it left a visible
//! backdrop gap above the bar). The strip is painted last as a floating
//! overlay (its line is the border), and being registered last it also
//! wins the hit test over the rows beneath. Every page row paints inside
//! a clipped panel or the page scroll area, so nothing can escape over
//! the player bar.

use egui::{Margin, Rect, vec2};

use crate::app::FastubeApp;
use crate::tokens::TOKENS;
use crate::ui::{drawer, pages, player_bar, seekbar, sidebar, title_bar};

pub fn draw(app: &mut FastubeApp, ui: &mut egui::Ui) {
    // The backdrop paints the whole window before any panel: blurred art
    // (or the flat base) plus the dark overlay.
    let palette = app.palette();
    app.backdrop.draw(ui, &palette, ui.max_rect());
    // The sidebar's ambient wash, painted over the column's full run -
    // from the window top down to the player bar - BEFORE the title bar
    // registers: the title bar's row (burger, brand, history, search
    // pill) draws over the same continuous gradient where it overlaps
    // the sidebar column, so the dark band above the sidebar is gone in
    // the expanded width and the collapsed rail alike (the round-5
    // verdict). Paint only; every hit test is unchanged.
    let window = ui.max_rect();
    let column = Rect::from_min_size(
        window.left_top(),
        vec2(
            sidebar::column_width(ui.ctx(), app.settings.get().sidebar_collapsed),
            window.height() - TOKENS.layout.player_bar_height,
        ),
    );
    sidebar::paint_ambient(ui, column, &palette);
    title_bar::show(app, ui);
    player_bar::show(app, ui);
    sidebar::show(app, ui);
    drawer::show(app, ui);
    central(app, ui);
    // The seek strip LAST: not a panel (nothing reserves its band), an
    // overlay whose 12 px hit area covers the content's last pixels and
    // whose line paints on the bar's top edge.
    seekbar::show(app, ui);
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
