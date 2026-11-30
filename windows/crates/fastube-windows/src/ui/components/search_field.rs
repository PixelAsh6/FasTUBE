//! The search field: a pill with the search icon at 18px in, the text
//! from 34px, and a clear cross when there is text. Ported from TubeFast
//! (itself a Spotifast port); the corner radius comes from the tokens'
//! `radius.search`.

use egui::{Align, Layout, Rect, Sense, Stroke, UiBuilder, Vec2, pos2, vec2};

use crate::icons::Icon;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// Draws the field; edits `text` in place. `width` is the full pill width.
pub fn search_field(
    ui: &mut egui::Ui,
    palette: &Palette,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    let fill = if has_focus {
        palette.surface_hover
    } else {
        palette.surface
    };
    ui.painter()
        .rect_filled(rect, f32::from(TOKENS.radius.search), fill);
    if has_focus {
        ui.painter().rect_stroke(
            rect,
            f32::from(TOKENS.radius.search),
            Stroke::new(1.5, palette.text.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
    }
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(16.0));
    Icon::Search.paint_in(ui, icon_rect, 16.0, palette.secondary);
    let field_rect = Rect::from_min_max(
        pos2(rect.left() + 34.0, rect.top() + 1.0),
        pos2(rect.right() - 30.0, rect.bottom() - 1.0),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let response = child.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(egui::RichText::new(hint).color(palette.dim))
            .font(theme::regular(14.0))
            .text_color(palette.text)
            .frame(egui::Frame::NONE)
            .desired_width(field_rect.width())
            .align(egui::Align2::LEFT_CENTER),
    );
    if !text.is_empty() {
        // The box must fit what `theme::icon_button` allocates around the
        // glyph; a smaller child makes egui clamp its centered layout to
        // the child's top edge, dropping the glyph below the midline.
        let clear_rect = Rect::from_center_size(
            pos2(rect.right() - 21.0, rect.center().y),
            Vec2::splat(15.0 + theme::ICON_BUTTON_PAD),
        );
        let mut clear_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(clear_rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        if theme::icon_button(
            &mut clear_ui,
            Icon::CircleX,
            15.0,
            palette.secondary,
            palette.text,
            "Clear",
        )
        .clicked()
        {
            text.clear();
            response.request_focus();
        }
    }
    response.on_hover_cursor(egui::CursorIcon::Text)
}
