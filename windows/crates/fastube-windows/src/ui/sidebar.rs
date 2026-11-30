//! The left sidebar: the FasTUBE brand row with its F monogram, the nav
//! rows (Home / Explore / Search), the "Your playlists" section with the
//! sign-in pill or the signed-in playlist list, and Settings pinned to the
//! bottom. Row mechanics ported from TubeFast's sidebar; the geometry and
//! the brand are the M4 spec.

use egui::{Align, Layout, Margin, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// A sidebar row (tokens: nav size + breathing room).
const NAV_ROW_HEIGHT: f32 = 40.0;
/// The saved-playlist row.
const ROW_HEIGHT: f32 = 56.0;
const ITEM_PADDING: f32 = 8.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let panel = egui::Panel::left("sidebar")
        .resizable(false)
        .exact_size(TOKENS.layout.sidebar_width)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(palette.window)
                .inner_margin(Margin {
                    left: 12,
                    right: 8,
                    top: 12,
                    bottom: 8,
                }),
        );
    panel.show(ui, |ui| {
        contents(app, ui, &palette);
    });
}

fn contents(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(2.0);
    brand_row(ui, palette);
    ui.add_space(14.0);

    if nav_row(
        ui,
        palette,
        Icon::House,
        "Home",
        app.nav.route == Route::Home,
    )
    .clicked()
    {
        app.nav.go(Route::Home);
    }
    if nav_row(
        ui,
        palette,
        Icon::Compass,
        "Explore",
        app.nav.route == Route::Explore,
    )
    .clicked()
    {
        app.nav.go(Route::Explore);
    }
    if nav_row(
        ui,
        palette,
        Icon::Search,
        "Search",
        app.nav.route == Route::Search,
    )
    .clicked()
    {
        app.nav.focus_search = true;
        app.nav.go(Route::Search);
    }

    ui.add_space(10.0);
    ui.painter().hline(
        ui.max_rect().x_range().shrink(4.0),
        ui.cursor().top(),
        egui::Stroke::new(1.0, palette.outline),
    );
    ui.add_space(10.0);

    // Settings sits at the bottom; the middle section scrolls.
    let settings_row_height = NAV_ROW_HEIGHT + 6.0;
    let available = ui.available_height() - settings_row_height;

    egui::ScrollArea::vertical()
        .id_salt("sidebar-scroll")
        .show(ui, |ui| {
            ui.set_min_height(available);
            section_header(ui, palette, "Your playlists");
            ui.add_space(6.0);
            if app.signin_running() {
                ui.add_space(ITEM_PADDING);
                theme::subtle(ui, palette, "Waiting for the sign-in window...");
                return;
            }
            if app.signed_in {
                if app.playlists.is_empty() && !app.playlists_loading() {
                    ui.add_space(ITEM_PADDING);
                    theme::subtle(ui, palette, "No playlists on this account yet.");
                }
                for playlist in &app.playlists {
                    let selected = app.selected_playlist.as_deref() == Some(playlist.id.as_str());
                    let response = playlist_row(ui, palette, &playlist.title, selected);
                    if response.clicked() {
                        app.selected_playlist = Some(playlist.id.clone());
                    }
                }
            } else {
                ui.add_space(4.0);
                let mut sign_in_ui =
                    ui.new_child(UiBuilder::new().layout(Layout::left_to_right(Align::Center)));
                if theme::pill_button(&mut sign_in_ui, palette, "Sign in", true).clicked() {
                    app.begin_signin();
                }
                ui.add_space(4.0);
                theme::subtle(ui, palette, "Bring your YouTube Music library.");
            }
        });

    ui.add_space(6.0);
    if nav_row(
        ui,
        palette,
        Icon::Settings,
        "Settings",
        app.nav.route == Route::Settings,
    )
    .clicked()
    {
        app.nav.go(Route::Settings);
    }
}

/// The FasTUBE brand: the F monogram (a painter-drawn rounded square with
/// an F, the tokens' purple) and the wordmark.
fn brand_row(ui: &mut egui::Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let mark = Rect::from_center_size(pos2(rect.left() + 18.0, cy), Vec2::splat(28.0));
    let painter = ui.painter();
    painter.rect_filled(mark, 8.0, TOKENS.color.accent_fallback);
    // The F: stem plus two arms, in the near-black ink an accent takes.
    let ink = TOKENS
        .color
        .accent_fallback
        .lerp_to_gamma(egui::Color32::BLACK, 0.92);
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

fn section_header(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().text(
            pos2(rect.left() + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::medium(12.5),
            palette.dim,
        );
    }
}

/// One saved-playlist row: a 44px placeholder cover, the title, hover
/// fill, and the selected tint. (Pages arrive in M5; selecting is all a
/// click does in M4.)
fn playlist_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    selected: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let cy = rect.center().y;
    let art = Rect::from_min_size(
        pos2(rect.left() + ITEM_PADDING, cy - 22.0),
        Vec2::splat(44.0),
    );
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            palette.surface_hover.gamma_multiply(0.7),
        );
    }
    painter.rect_filled(art, 4.0, palette.surface);
    crate::theme::paint_icon(ui, Icon::ListMusic, art, 20.0, palette.secondary);
    let text_left = art.right() + 12.0;
    let text_right = rect.right() - 8.0;
    // Ellipsize at the panel edge instead of clipping mid-word.
    let mut title_cut = title.to_string();
    while !title_cut.is_empty()
        && ui
            .painter()
            .layout_no_wrap(format!("{title_cut}…"), theme::medium(14.0), palette.text)
            .size()
            .x
            > text_right - text_left
    {
        title_cut.pop();
    }
    if title_cut.chars().count() < title.chars().count() && !title_cut.is_empty() {
        title_cut.push('…');
    }
    painter.text(
        pos2(text_left, cy),
        egui::Align2::LEFT_CENTER,
        title_cut,
        theme::medium(14.0),
        if selected {
            palette.accent
        } else {
            palette.text
        },
    );
    theme::focus_ring(ui, &response);
    response
}

/// A navigation row: 40 points tall, the icon centred 22 points in, the
/// label in semibold at 46 points. Active and hovered rows turn the text
/// colour; the active one also gets the subtle pill.
fn nav_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    active: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), NAV_ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect.shrink2(vec2(2.0, 0.0)),
                f32::from(TOKENS.radius.pill).min(rect.height() / 2.0),
                palette.surface,
            );
        }
        let color = if active || response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0));
        icon.paint_in(ui, icon_rect, 20.0, color);
        ui.painter().text(
            pos2(rect.left() + 46.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::semibold(TOKENS.type_.size_nav),
            color,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    theme::focus_ring(ui, &response);
    response
}
