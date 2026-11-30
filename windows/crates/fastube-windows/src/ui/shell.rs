//! Root layout: the left sidebar, the central page (top bar over it), the
//! right drawer (queue or lyrics, one at a time), and the bottom player
//! bar. Arrangement follows the ytm-rs layout facts; panels use stock
//! egui's unified `Panel` API.

use egui::{Margin, Rect, vec2};

use crate::app::FastubeApp;
use crate::theme::{self, Palette};
use crate::ui::{drawer, pages, player_bar, sidebar, topbar};

pub fn draw(app: &mut FastubeApp, ui: &mut egui::Ui) {
    player_bar::show(app, ui);
    sidebar::show(app, ui);
    drawer::show(app, ui);
    central(app, ui);
}

/// The page area: the top bar over the content-coloured page.
fn central(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(palette.content)
                .inner_margin(Margin::ZERO),
        )
        .show(ui, |ui| {
            paint_ambient(ui, &palette, app.accent());
            topbar::show(app, ui);
            egui::ScrollArea::vertical().show(ui, |ui| {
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

/// The page-top ambient glow: the accent (art-derived or fallback)
/// softened and faded over the window's top, painted as background so it
/// takes no layout room (the topbar stays at the window's top edge).
fn paint_ambient(ui: &mut egui::Ui, palette: &Palette, accent: egui::Color32) {
    let [r, g, b, _] = accent.to_srgba_unmultiplied();
    let tint = palette.tint_from_art([r, g, b]);
    let top = theme::blend(palette.content, tint, 0.22);
    let width = ui.available_width();
    let rect = Rect::from_min_size(ui.max_rect().min, vec2(width, 320.0));
    paint_vertical_gradient(ui, rect, top, palette.content);
}

/// A two-colour vertical gradient (ported from TubeFast).
fn paint_vertical_gradient(ui: &egui::Ui, rect: Rect, top: egui::Color32, bottom: egui::Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}
