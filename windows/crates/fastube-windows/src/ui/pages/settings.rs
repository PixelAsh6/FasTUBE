//! The Settings page: an M4 stub (the settings UI lands later). The
//! persisted surface lives in settings.json already.

use crate::theme::{self, Palette};

pub fn show(ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(40.0);
    theme::text(ui, "Settings", theme::semibold(22.0), palette.text);
    ui.add_space(8.0);
    theme::subtle(
        ui,
        palette,
        "Settings land in a later milestone. Volume, drawer width, and the last page already persist.",
    );
}
