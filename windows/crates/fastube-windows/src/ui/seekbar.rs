//! The one seek bar (the M4.5 spec): a thin accent line along the very
//! top edge of the window, edge-to-edge, always the single accent colour
//! (no white state). Hovering anywhere on it grows it and shows a round
//! knob at the position; clicking or dragging seeks. No time bubble. It
//! is registered AFTER the title-bar widgets each frame, so its strip
//! wins the hit test for the window's topmost few pixels.

use egui::{Rect, Sense, pos2};

use crate::app::FastubeApp;
use crate::theme::Palette;

/// The resting line's thickness.
const LINE_HEIGHT: f32 = 2.5;
/// The hovered/dragging line's thickness.
const HOVER_HEIGHT: f32 = 6.0;
/// The interactive strip's height: taller than the visuals, so the bar is
/// easy to grab, but thin enough that the title row's controls keep their
/// room.
const HIT_HEIGHT: f32 = 8.0;
/// The knob's radius at hover.
const KNOB_RADIUS: f32 = 4.0;

pub fn show(app: &mut FastubeApp, ui: &egui::Ui, palette: &Palette) {
    let width = ui.max_rect().width();
    let hit = Rect::from_min_size(ui.max_rect().min, egui::vec2(width, HIT_HEIGHT));
    // Registered last in the frame, so it paints (and hits) above the
    // title bar's own widgets in the shared strip.
    let response = ui.interact(hit, egui::Id::unique("seek-strip"), Sense::click_and_drag());

    let status = app.player.as_ref().map(|p| p.status());
    let position_ms = status
        .as_ref()
        .map(|s| s.position.as_millis() as u32)
        .unwrap_or(0);
    let duration_ms = status
        .as_ref()
        .and_then(|s| s.duration)
        .map(|d| d.as_millis() as u32)
        .unwrap_or(
            app.playback
                .current_track()
                .map_or(0, |t| (t.duration_secs * 1000) as u32),
        );

    let preview_key = egui::Id::unique("seek-strip-preview");
    let dragging = response.dragged() || response.is_pointer_button_down_on();
    let fraction = if dragging {
        response
            .interact_pointer_pos()
            .map(|pos| ((pos.x - hit.left()) / width.max(1.0)).clamp(0.0, 1.0))
    } else {
        None
    };
    if let Some(f) = fraction {
        ui.data_mut(|data| data.insert_temp(preview_key, f));
    }
    if response.drag_stopped() || (response.clicked() && !dragging) {
        // Click seeks straight to the point; a drag commits where it
        // ended. Both go through the sink's in-place try_seek (no stream
        // rebuild).
        let value = match fraction {
            Some(f) => f,
            None => ui
                .data(|data| data.get_temp::<f32>(preview_key))
                .unwrap_or(0.0),
        };
        ui.data_mut(|data| data.remove::<f32>(preview_key));
        if duration_ms > 0
            && let Some(player) = &mut app.player
        {
            player.seek(std::time::Duration::from_millis(
                (value * duration_ms as f32) as u64,
            ));
        }
    }

    // Paint: the accent at rest 2-3 px, grown with a knob on hover or
    // drag, always the accent colour.
    let active = response.hovered() || dragging;
    let height = if active { HOVER_HEIGHT } else { LINE_HEIGHT };
    let shown = fraction
        .or_else(|| ui.data(|data| data.get_temp::<f32>(preview_key)))
        .unwrap_or(if duration_ms > 0 {
            (position_ms as f32 / duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        });
    let line = Rect::from_min_size(hit.min, egui::vec2(width, height));
    ui.painter()
        .rect_filled(line, 0.0, palette.accent.gamma_multiply(0.45));
    let filled = Rect::from_min_max(
        line.min,
        pos2(line.left() + line.width() * shown, line.max.y),
    );
    ui.painter().rect_filled(filled, 0.0, palette.accent);
    if active {
        ui.painter().circle_filled(
            pos2(line.left() + line.width() * shown, line.center().y),
            KNOB_RADIUS,
            palette.accent,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::slider(
            ui.is_enabled(),
            f64::from(shown) * 100.0,
            "Playback position (%)",
        )
    });
}
