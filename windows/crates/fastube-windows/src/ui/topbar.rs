//! The top bar over the page: back/forward, the centered search field,
//! and the settings gear on the right. Button mechanics ported from
//! TubeFast's top bar (itself a Spotifast port); height and radii from
//! the tokens.

use egui::{Align, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::search_field;

const ITEM_SPACING: f32 = 8.0;
/// The search field grows with the room between navigation and controls,
/// between these bounds.
const SEARCH_MAX: f32 = 440.0;
const SEARCH_MIN: f32 = 80.0;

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
            egui::Color32::TRANSPARENT
        };
        if fill != egui::Color32::TRANSPARENT {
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

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let width = ui.available_width();
    let height = TOKENS.layout.top_bar_height;
    let (bar_rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut bar = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar.add_space(16.0);
    bar.spacing_mut().item_spacing.x = ITEM_SPACING;
    if nav_button(
        &mut bar,
        &palette,
        Icon::ChevronLeft,
        app.nav.can_go_back(),
        "Back",
    )
    .clicked()
    {
        app.nav.back();
    }
    if nav_button(
        &mut bar,
        &palette,
        Icon::ChevronRight,
        app.nav.can_go_forward(),
        "Forward",
    )
    .clicked()
    {
        app.nav.forward();
    }
    bar.add_space(8.0);

    // The search field sits centred between the nav arrows and the gear:
    // measure what the arrows used, reserve the gear, place in the middle
    // of what is left.
    let nav_used = width - bar.available_width();
    let gear_side = 32.0 + ITEM_SPACING + 16.0;
    let search_room = (width - nav_used - gear_side - 16.0).max(0.0);
    let search_width = search_room.clamp(0.0, SEARCH_MAX);
    let id = egui::Id::unique("global-search");
    if search_width >= SEARCH_MIN {
        let cy = bar_rect.center().y;
        let left = bar_rect.left() + nav_used + 16.0 + (search_room - search_width) / 2.0;
        let field_rect =
            Rect::from_min_max(pos2(left, cy - 17.0), pos2(left + search_width, cy + 17.0));
        let mut field_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(field_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let focus_requested = std::mem::take(&mut app.nav.focus_search);
        let mut query = std::mem::take(&mut app.nav.search_text);
        let response = search_field::search_field(
            &mut field_ui,
            &palette,
            id,
            &mut query,
            "Search songs, artists, or albums",
            search_width,
        );
        let route_was_search = matches!(app.nav.route, Route::Search);
        app.nav.search_text = query;
        if focus_requested {
            response.request_focus();
        }
        if !route_was_search && (response.gained_focus() || !app.nav.search_text.is_empty()) {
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

    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.add_space(16.0);
    if nav_button(&mut right, &palette, Icon::Settings, true, "Settings").clicked() {
        app.nav.go(Route::Settings);
    }
}
