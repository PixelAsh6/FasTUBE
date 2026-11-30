//! The merged custom title bar and top bar (the M4.5 spec): with the
//! native frame gone, this one row is the window's chrome. Left to right:
//! the FasTUBE brand, back/forward/refresh, the left-aligned search pill
//! (clear cross plus the two decorative listen chips inside), and on the
//! right the signed-in account disc, the settings gear, and the drawn
//! Windows-style min/max/close buttons. Pressing an empty area drags the
//! window; double-clicking one toggles maximize. Button mechanics ported
//! from the M4 top bar (itself a Spotifast port); the window chrome is
//! fresh.

use egui::{Align, Color32, Layout, Margin, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::search_field;

/// Windows' caption-button red (the close hover), a platform convention
/// the tokens do not carry.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xe8, 0x11, 0x23);
/// The caption buttons' width; they sit flush against the right edge with
/// full-row hover fills, like the native frame's.
const CAPTION_WIDTH: f32 = 46.0;
/// The glyph stroke the caption buttons draw with (thin, Windows-style).
const GLYPH_STROKE: f32 = 1.2;
const ITEM_SPACING: f32 = 8.0;
/// The search pill's generous width, shrinking only when the window is
/// too narrow.
const SEARCH_WIDTH: f32 = 480.0;
const SEARCH_MIN: f32 = 120.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let height = TOKENS.layout.top_bar_height;
    egui::Panel::top("title-bar")
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin {
                    left: 16,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show(ui, |ui| {
            contents(app, ui, &palette);
        });
}

fn contents(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let bar_rect = ui.max_rect();
    let height = bar_rect.height();

    // The drag background registers FIRST, so every widget drawn after it
    // wins the hit test where it sits; the bare areas drag the window.
    let drag = ui.interact(
        bar_rect,
        egui::Id::unique("title-bar-drag"),
        Sense::click_and_drag(),
    );
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        toggle_maximize(ui);
    }

    // Right cluster, drawn in right-to-left order: the caption buttons
    // flush to the edge, then the gear and the account disc.
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let close = caption_button(&mut right, palette, CaptionKind::Close, height);
    let maximize = caption_button(&mut right, palette, CaptionKind::Maximize, height);
    let _minimize = caption_button(&mut right, palette, CaptionKind::Minimize, height);
    right.add_space(10.0);
    if theme::icon_button(
        &mut right,
        Icon::Settings,
        18.0,
        palette.secondary,
        palette.text,
        "Settings",
    )
    .clicked()
    {
        app.nav.go(Route::Settings);
    }
    right.add_space(6.0);
    account_disc(&mut right, palette, app.signed_in);

    // Caption actions run after the layout pass: the close button keeps
    // the M4 behavior (hide to the tray while the tray exists), maximize
    // toggles the window state.
    if close.clicked() {
        if app.tray.is_some() {
            app.hide_to_tray = true;
        } else {
            app.request_exit();
        }
    }
    if maximize.clicked() {
        toggle_maximize(ui);
    }

    // Left cluster: brand, history, refresh, then the search pill taking
    // what is left between the clusters.
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = ITEM_SPACING;
    brand(&mut left, palette);
    left.add_space(6.0);
    if nav_button(
        &mut left,
        palette,
        Icon::ChevronLeft,
        app.nav.can_go_back(),
        "Back",
    )
    .clicked()
    {
        app.nav.back();
    }
    if nav_button(
        &mut left,
        palette,
        Icon::ChevronRight,
        app.nav.can_go_forward(),
        "Forward",
    )
    .clicked()
    {
        app.nav.forward();
    }
    if nav_button(&mut left, palette, Icon::RotateCw, true, "Refresh").clicked() {
        app.refresh_current_page();
    }

    // The search pill fills the room between the left cluster and the
    // right one, clamped to the generous target. The right cluster's
    // full width (captions + gap + gear + account disc) is reserved, so
    // a narrow window shrinks the pill instead of covering the gear.
    let right_cluster = CAPTION_WIDTH * 3.0 + 10.0 + 30.0 + 6.0 + 30.0;
    let room = bar_rect.right() - right_cluster - (left.cursor().left() + 12.0);
    let search_width = room.clamp(0.0, SEARCH_WIDTH);
    if search_width >= SEARCH_MIN {
        let cy = bar_rect.center().y;
        let pill_left = left.cursor().left() + 12.0;
        let pill_rect = Rect::from_min_max(
            pos2(pill_left, cy - 17.0),
            pos2(pill_left + search_width, cy + 17.0),
        );
        let mut pill_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(pill_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let mut query = std::mem::take(&mut app.nav.search_text);
        let response = search_field::search_field(
            &mut pill_ui,
            palette,
            egui::Id::unique("global-search"),
            &mut query,
            "Search songs, artists, or albums",
            search_width,
            Some(&mut |ui: &mut egui::Ui| {
                listen_chips(ui, palette);
            }),
        );
        let route_was_search = matches!(app.nav.route, Route::Search);
        app.nav.search_text = query;
        // Clicking into the field (or arriving with it focused) opens the
        // search page; Enter navigates too.
        if !route_was_search && response.gained_focus() {
            app.nav.go(Route::Search);
        }
        if response.lost_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
            && !matches!(app.nav.route, Route::Search)
        {
            app.nav.go(Route::Search);
        }
        if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            response.surrender_focus();
        }
    }
}

/// The two decorative listen chips at the pill's right end (song
/// recognition is the milestone after this one; both are inert).
fn listen_chips(ui: &mut egui::Ui, palette: &Palette) {
    ui.spacing_mut().item_spacing.x = 2.0;
    theme::icon_button(
        ui,
        Icon::Headphones,
        15.0,
        palette.secondary,
        palette.text,
        "Recognize song (soon)",
    );
    theme::icon_button(
        ui,
        Icon::Mic,
        15.0,
        palette.secondary,
        palette.text,
        "Recognize song (soon)",
    );
}

/// The signed-in account disc: the accent quietly filled, the person
/// glyph on it. No menu yet (a later milestone); inert.
fn account_disc(ui: &mut egui::Ui, palette: &Palette, signed_in: bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    if signed_in {
        ui.painter()
            .circle_filled(rect.center(), 15.0, palette.accent.gamma_multiply(0.4));
        theme::paint_icon(ui, Icon::User, rect, 16.0, palette.text);
        response.on_hover_text("Account");
    }
}

/// The FasTUBE brand: the F monogram plus the wordmark. Clicks pass
/// through to the drag background (the brand is not a control).
fn brand(ui: &mut egui::Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(112.0, 32.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let mark = Rect::from_center_size(pos2(rect.left() + 14.0, cy), Vec2::splat(28.0));
    let painter = ui.painter();
    painter.rect_filled(mark, 8.0, TOKENS.color.accent_fallback);
    // The F: stem plus two arms, in the near-black ink an accent takes.
    let ink = TOKENS
        .color
        .accent_fallback
        .lerp_to_gamma(Color32::BLACK, 0.92);
    let stem_left = mark.left() + 10.0;
    let stem_width = 2.5;
    let top = mark.top() + 6.0;
    let bottom = mark.bottom() - 6.0;
    let arm_len = 8.0;
    painter.rect_filled(
        Rect::from_min_size(pos2(stem_left, top), vec2(stem_width, bottom - top)),
        1.0,
        ink,
    );
    painter.rect_filled(
        Rect::from_min_size(pos2(stem_left, top), vec2(arm_len, stem_width)),
        1.0,
        ink,
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(stem_left, top + (bottom - top) * 0.42),
            vec2(arm_len - 1.5, stem_width),
        ),
        1.0,
        ink,
    );
    painter.text(
        pos2(mark.right() + 10.0, cy),
        egui::Align2::LEFT_CENTER,
        "FasTUBE",
        theme::bold(17.0),
        palette.text,
    );
}

fn nav_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(32.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    if ui.is_rect_visible(rect) {
        let fill = if enabled && (response.hovered() || response.has_focus()) {
            palette.surface
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().circle_filled(rect.center(), 16.0, fill);
        }
        let color = if !enabled {
            palette.dim
        } else if response.hovered() || response.has_focus() {
            palette.text
        } else {
            palette.secondary
        };
        theme::paint_icon(ui, icon, rect, 20.0, color);
    }
    theme::focus_ring(ui, &response);
    if enabled {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CaptionKind {
    Minimize,
    Maximize,
    Close,
}

fn caption_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    kind: CaptionKind,
    height: f32,
) -> egui::Response {
    let tooltip = match kind {
        CaptionKind::Minimize => "Minimize",
        CaptionKind::Maximize => "Maximize",
        CaptionKind::Close => "Close",
    };
    let (rect, response) = ui.allocate_exact_size(vec2(CAPTION_WIDTH, height), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let fill = match kind {
            CaptionKind::Close if hovered => Some(CLOSE_HOVER),
            _ if hovered => Some(palette.surface_hover),
            _ => None,
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        let maximized = ui
            .input(|input| input.viewport().maximized)
            .unwrap_or(false);
        let glyph_color = if hovered && kind == CaptionKind::Close {
            Color32::WHITE
        } else {
            palette.text
        };
        paint_caption_glyph(ui, rect, kind, maximized, glyph_color);
    }
    theme::focus_ring(ui, &response);
    response.on_hover_text(tooltip)
}

/// The thin Windows-style glyph, drawn rather than rasterized so it stays
/// crisp at the caption size: minimize is a line, maximize a square
/// (restore's two squares when maximized), close a cross.
fn paint_caption_glyph(
    ui: &egui::Ui,
    rect: Rect,
    kind: CaptionKind,
    maximized: bool,
    color: Color32,
) {
    let painter = ui.painter();
    let c = rect.center();
    let stroke = egui::Stroke::new(GLYPH_STROKE, color);
    match kind {
        CaptionKind::Minimize => {
            painter.hline(
                (c.x - 5.0)..=(c.x + 5.0),
                c.y,
                egui::Stroke::new(GLYPH_STROKE, color),
            );
        }
        CaptionKind::Maximize => {
            if maximized {
                // Restore: two overlapping squares, the back one offset up.
                painter.rect_stroke(
                    Rect::from_min_size(pos2(c.x - 2.0, c.y - 6.0), Vec2::splat(9.0)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.rect_stroke(
                    Rect::from_min_size(pos2(c.x - 6.0, c.y - 2.0), Vec2::splat(9.0)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            } else {
                painter.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(10.0)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        CaptionKind::Close => {
            painter.line_segment(
                [pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 4.5)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - 4.5, c.y + 4.5), pos2(c.x + 4.5, c.y - 4.5)],
                stroke,
            );
        }
    }
}

fn toggle_maximize(ui: &egui::Ui) {
    let maximized = ui
        .input(|input| input.viewport().maximized)
        .unwrap_or(false);
    ui.ctx()
        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
}
