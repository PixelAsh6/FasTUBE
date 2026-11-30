//! The Explore page: an M4 stub (the moods-and-mixes browse lands in M5).

use crate::theme::{self, Palette};

pub fn show(ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(40.0);
    theme::text(ui, "Explore", theme::semibold(22.0), palette.text);
    ui.add_space(8.0);
    theme::subtle(ui, palette, "New music, moods, and charts arrive in M5.");
}
