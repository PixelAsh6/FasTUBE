//! The one seek bar (the M4.5 spec, round 3): a thin accent line whose
//! bottom edge paints EXACTLY on the boundary between the content and
//! the player bar - the strip is the border. It floats on its own area
//! instead of docking as a panel: a panel would reserve its own 12 px
//! band and leave the backdrop visible between the content and the bar
//! (the round-3 verdict), and painting on the root ui would land below
//! every panel's content. The floating area sits above the panels, so
//! the strip covers the content's last pixels (which now run flush to
//! the bar) and, created last, wins the hit test over whatever it
//! covers. Hovering anywhere on the strip grows the line and shows a
//! round knob at the position; clicking or dragging seeks; no time
//! bubble; always the single accent colour.

use egui::{Order, Rect, Sense, pos2};

use crate::app::FastubeApp;
use crate::theme::glide as theme_glide;
use crate::tokens::TOKENS;

/// The hit strip's height (the line rides its bottom edge).
const STRIP_HEIGHT: f32 = 12.0;
/// The resting line's thickness.
const LINE_HEIGHT: f32 = 2.5;
/// The hovered/dragging line's thickness.
const HOVER_HEIGHT: f32 = 6.0;
/// The knob's radius at full hover, clamped to half the grown line's
/// height so nothing crosses the boundary into the player bar.
const KNOB_RADIUS: f32 = 4.0;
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
    // The strip sits directly above the player bar: from the bar's top
    // edge up STRIP_HEIGHT pixels, full width. Its bottom edge is the
    // boundary (zero gap in either direction).
    let window = ui.max_rect();
    let bar_top = window.bottom() - TOKENS.layout.player_bar_height;
    let hit = Rect::from_min_max(
        pos2(window.left(), bar_top - STRIP_HEIGHT),
        pos2(window.right(), bar_top),
    );
    egui::Area::new(strip_id().with("area"))
        .order(Order::Middle)
        .fixed_pos(hit.min)
        .movable(false)
        .show(ui.ctx(), |ui| {
            strip(app, ui, hit);
        });
}

fn strip(app: &mut FastubeApp, ui: &mut egui::Ui, hit: Rect) {
    let palette = app.palette();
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

    // Reserve the strip's rect first so the floating area measures it
    // (an `interact` alone adds no layout and the area would size to
    // zero), then take the interaction on the stable id - the same
    // allocate-then-interact pattern the thin slider uses.
    ui.allocate_exact_size(hit.size(), Sense::hover());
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
    // strip's bottom edge, which IS the boundary: the line's bottom edge
    // lands exactly on the player bar's top.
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
    let line = Rect::from_min_max(
        pos2(hit.left(), hit.bottom() - height),
        pos2(hit.right(), hit.bottom()),
    );
    let painter = ui.painter_at(hit);
    painter.rect_filled(line, height / 2.0, palette.accent.gamma_multiply(0.45));
    let filled = Rect::from_min_max(
        line.min,
        pos2(line.left() + line.width() * shown, line.max.y),
    );
    painter.rect_filled(filled, height / 2.0, palette.accent);
    if grow_t > 0.05 {
        let radius = KNOB_RADIUS * grow_t;
        painter.circle_filled(
            pos2(line.left() + line.width() * shown, line.center().y),
            radius.min(height / 2.0),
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
