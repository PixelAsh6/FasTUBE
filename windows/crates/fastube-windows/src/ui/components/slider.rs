//! The thin slider: a 4 px bar with a trailing fill and a small knob that
//! appears while active. Port of TubeFast's thin slider (itself a
//! Spotifast port), without its accesskit value actions for now.

use egui::{Color32, Rect, Sense, Vec2, pos2, vec2};

use crate::theme::Palette;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliderEvent {
    None,
    Dragging(f32),
    Committed(f32),
}

/// A thin horizontal slider for seeking and volume. `value` is 0..=1;
/// `wheel_step`, when given, makes the mouse wheel step the slider while
/// the pointer hovers it (never from a scroll anywhere else).
pub fn thin_slider(
    ui: &mut egui::Ui,
    palette: &Palette,
    id: egui::Id,
    label: &str,
    value: f32,
    width: f32,
    wheel_step: Option<f32>,
) -> SliderEvent {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::click_and_drag());
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let dragging_value = ui.data(|data| data.get_temp::<f32>(id));
    let pointer_value = response
        .interact_pointer_pos()
        .map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
    let mut event = SliderEvent::None;
    // Preview on press, before egui's click-or-drag movement threshold.
    if (response.is_pointer_button_down_on() || response.drag_started() || response.dragged())
        && let Some(v) = pointer_value
    {
        ui.data_mut(|data| data.insert_temp(id, v));
        event = SliderEvent::Dragging(v);
    }
    if response.drag_stopped() {
        let v = dragging_value.or(pointer_value).unwrap_or(value);
        ui.data_mut(|data| data.remove::<f32>(id));
        event = SliderEvent::Committed(v);
    } else if response.clicked()
        && let Some(v) = pointer_value
    {
        ui.data_mut(|data| data.remove::<f32>(id));
        event = SliderEvent::Committed(v);
    }
    if let Some(step) = wheel_step
        && response.enabled()
        // The wheel steps the slider ONLY with the pointer over it: the
        // notches below read the window's global scroll delta, so
        // without this gate scrolling a page anywhere stepped the
        // volume (the round-6 bug).
        && response.hovered()
    {
        let notches = wheel_notches(ui);
        if notches != 0 {
            event = SliderEvent::Committed((value + step * notches as f32).clamp(0.0, 1.0));
        }
    }
    let step = wheel_step.unwrap_or(0.01);
    let focused = response.has_focus();
    if focused {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
    }
    if response.enabled() {
        ui.input(|input| {
            let change = if focused {
                input.num_presses(egui::Key::ArrowRight) as i32
                    - input.num_presses(egui::Key::ArrowLeft) as i32
            } else {
                0
            };
            if change != 0 {
                event = SliderEvent::Committed((value + change as f32 * step).clamp(0.0, 1.0));
            }
        });
    }
    let shown = match event {
        SliderEvent::Dragging(v) | SliderEvent::Committed(v) => v,
        SliderEvent::None => dragging_value.unwrap_or(value),
    };
    response
        .widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(shown) * 100.0, label));

    if ui.is_rect_visible(rect) {
        let active = response.hovered()
            || response.has_focus()
            || response.dragged()
            || dragging_value.is_some();
        let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
        let track_color = Color32::from_white_alpha(50);
        ui.painter().rect_filled(bar, 2.0, track_color);
        let filled = Rect::from_min_max(
            bar.min,
            pos2(bar.left() + bar.width() * shown.clamp(0.0, 1.0), bar.max.y),
        );
        let fill = if active { palette.accent } else { palette.text };
        ui.painter().rect_filled(filled, 2.0, fill);
        if active {
            ui.painter()
                .circle_filled(pos2(filled.right(), bar.center().y), 6.0, palette.text);
        }
    }
    event
}

/// Whole scroll notches over the slider this pass.
fn wheel_notches(ui: &egui::Ui) -> i32 {
    ui.input(|input| {
        let delta = input.smooth_scroll_delta.y;
        (delta / 24.0).round() as i32
    })
}
