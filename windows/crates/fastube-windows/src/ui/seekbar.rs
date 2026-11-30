//! The one seek bar (the M4.5 spec, round 2): a thin accent line docked
//! directly above the player bar, full width, always the single accent
//! colour (no white state). Hovering anywhere on its strip grows it and
//! shows a round knob at the position; clicking or dragging seeks. No
//! time bubble. The strip is its own bottom panel, so its hit-testing is
//! fully separate from the player bar's widgets and from the page above.

use egui::{Color32, Margin, Rect, Sense, pos2};

use crate::app::FastubeApp;
use crate::theme::glide as theme_glide;

/// The docked strip's total height (the hit area).
const STRIP_HEIGHT: f32 = 12.0;
/// The resting line's thickness.
const LINE_HEIGHT: f32 = 2.5;
/// The hovered/dragging line's thickness.
const HOVER_HEIGHT: f32 = 6.0;
/// The knob's radius at hover.
const KNOB_RADIUS: f32 = 4.0;
/// Padding under the line so the knob's lower edge stays inside the
/// strip (panels clip their own rect).
const BOTTOM_PAD: f32 = 1.0;
/// The growth animation, shared with the other glides.
const GROW_MS: f32 = 120.0;

/// Stable ids: the strip's interaction state (dragging, preview) must
/// survive across frames, so these are fixed ids rather than
/// `Id::unique`, which mints a fresh id every pass. `Id::new` is
/// deprecated in egui 0.37; `NULL.with(salt)` is the stable constructor.
fn strip_id() -> egui::Id {
    egui::Id::NULL.with("fastube-seek-strip")
}

fn preview_id() -> egui::Id {
    egui::Id::NULL.with("fastube-seek-strip-preview")
}

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    egui::Panel::bottom("seek-strip")
        .exact_size(STRIP_HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::ZERO),
        )
        .show(ui, |ui| strip(app, ui));
}

fn strip(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let hit = ui.max_rect();
    let width = hit.width();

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

    let response = ui.interact(hit, strip_id(), Sense::click_and_drag());
    let dragging = response.dragged() || response.is_pointer_button_down_on();
    let fraction = if dragging {
        response
            .interact_pointer_pos()
            .map(|pos| ((pos.x - hit.left()) / width.max(1.0)).clamp(0.0, 1.0))
    } else {
        None
    };
    if let Some(f) = fraction {
        ui.data_mut(|data| data.insert_temp(preview_id(), f));
    }
    if response.drag_stopped() || (response.clicked() && !dragging) {
        // Click seeks straight to the point; a drag commits where it
        // ended. Both go through the sink's in-place try_seek (no stream
        // rebuild).
        let value = match fraction {
            Some(f) => f,
            None => ui
                .data(|data| data.get_temp::<f32>(preview_id()))
                .unwrap_or(0.0),
        };
        ui.data_mut(|data| data.remove::<f32>(preview_id()));
        if duration_ms > 0
            && let Some(player) = &mut app.player
        {
            player.seek(std::time::Duration::from_millis(
                (value * duration_ms as f32) as u64,
            ));
        }
    }

    // Paint: the accent at rest 2.5 px, grown with a knob on hover or
    // drag, always the accent colour. The line grows upward from the
    // strip's bottom edge, right against the player bar's top.
    let active = response.hovered() || dragging;
    let grow_t = theme_glide(
        ui.ctx(),
        strip_id().with("grow"),
        if active { 1.0 } else { 0.0 },
        GROW_MS,
    );
    let height = LINE_HEIGHT + (HOVER_HEIGHT - LINE_HEIGHT) * grow_t;
    let shown = fraction
        .or_else(|| ui.data(|data| data.get_temp::<f32>(preview_id())))
        .unwrap_or(if duration_ms > 0 {
            (position_ms as f32 / duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        });
    let line_bottom = hit.bottom() - BOTTOM_PAD;
    let line = Rect::from_min_max(
        pos2(hit.left(), line_bottom - height),
        pos2(hit.right(), line_bottom),
    );
    ui.painter()
        .rect_filled(line, height / 2.0, palette.accent.gamma_multiply(0.45));
    let filled = Rect::from_min_max(
        line.min,
        pos2(line.left() + line.width() * shown, line.max.y),
    );
    ui.painter()
        .rect_filled(filled, height / 2.0, palette.accent);
    if grow_t > 0.05 {
        ui.painter().circle_filled(
            pos2(line.left() + line.width() * shown, line.center().y),
            KNOB_RADIUS * grow_t,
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
