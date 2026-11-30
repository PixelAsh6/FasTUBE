//! The on/off switch (ported from TubeFast's switch: a pill whose knob
//! slides and recolors).

use crate::theme::{self, Palette};

/// 44x24 pill, 18px knob. `on` toggles on click.
pub fn switch(ui: &mut egui::Ui, palette: &Palette, on: &mut bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(44.0, 24.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, "switch")
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = rect.height() / 2.0;
        let fill = if *on {
            palette.accent
        } else {
            palette.surface_active
        };
        painter.rect_filled(rect, radius, fill);
        let knob_center = if *on {
            egui::pos2(rect.right() - radius, rect.center().y)
        } else {
            egui::pos2(rect.left() + radius, rect.center().y)
        };
        let knob = if *on {
            palette.window
        } else {
            palette.secondary
        };
        painter.circle_filled(knob_center, 8.0, knob);
    }
    theme::focus_ring(ui, &response);
    if response.clicked() {
        *on = !*on;
    }
    response
}
