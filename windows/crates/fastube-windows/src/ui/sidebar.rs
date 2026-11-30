//! The left sidebar: the nav rows (Home, Explore; the Search item lives
//! in the title bar's pill), the "PLAYLISTS" section with the sign-in
//! pill or the signed-in playlist list (cover art, title, faint track
//! count). The title bar's sandwich toggles it between the full width
//! and a 64 px rail: nav icons centred, playlist covers stacked below,
//! no labels, nothing pinned at the bottom. The width glides over ~200
//! ms with the shared easing, labels fade during the transition, and the
//! collapsed state persists in settings. The surface is a translucent
//! ambient gradient over the whole-window backdrop, painted by the shell
//! so it reaches the window top: the title bar's row draws over the same
//! continuous wash where they overlap (the round-5 verdict - no dark
//! band above the sidebar, expanded or rail), with the accent-derived
//! tint strongest at the top and fading to the bottom. Row mechanics
//! ported from TubeFast's sidebar. Settings is not here: it opens from
//! the account dropdown.

use egui::{Color32, Frame, Margin, Rect, Sense, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// A sidebar row (tokens: nav size + breathing room).
const NAV_ROW_HEIGHT: f32 = 40.0;
/// The saved-playlist row.
const ROW_HEIGHT: f32 = 56.0;
/// The rail's cover row.
const RAIL_ROW_HEIGHT: f32 = 48.0;
const ITEM_PADDING: f32 = 8.0;
/// The collapse/expand glide and the label fade share the duration.
const GLIDE_MS: f32 = 200.0;
/// The gradient's stops over the backdrop (the round-3 verdict: the rail
/// reads translucent and darker than the ambient, the tint strongest at
/// the top): ~55% black under a 35% wash at the top, ~70% black with
/// almost no tint at the bottom.
const TOP_TINT_STRENGTH: f32 = 0.35;
const TOP_ALPHA: u8 = 140;
const BOTTOM_TINT_STRENGTH: f32 = 0.05;
const BOTTOM_ALPHA: u8 = 178;

fn width_id() -> egui::Id {
    egui::Id::NULL.with("fastube-sidebar-width")
}

fn labels_id() -> egui::Id {
    egui::Id::NULL.with("fastube-sidebar-labels")
}

/// The collapse fade (0 = collapsed, 1 = expanded), keyed on the shared
/// id so every reader - the sidebar's labels and the title bar's brand -
/// gets the same value each frame.
pub(crate) fn collapse_fade(ctx: &egui::Context, visible: bool) -> f32 {
    ctx.animate_bool_with_time(labels_id(), visible, GLIDE_MS / 1000.0)
}

/// The sidebar column's animated width (the same glide the panel reads).
/// The shell shares this value so the window-top gradient tracks the
/// panel exactly, mid-glide included.
pub(crate) fn column_width(ctx: &egui::Context, collapsed: bool) -> f32 {
    theme::glide(
        ctx,
        width_id(),
        if collapsed {
            TOKENS.layout.sidebar_rail_width
        } else {
            TOKENS.layout.sidebar_width
        },
        GLIDE_MS,
    )
}

/// The sidebar's ambient gradient wash over `rect`, the round-3 stops
/// (the tint strongest at the top, fading toward the bottom, the
/// translucent column darker than the ambient). Painted by the shell
/// over the column's full run - window top down to the player bar - so
/// the wash reaches the window top and the title bar draws over one
/// continuous surface; the panel itself paints no fill.
pub(crate) fn paint_ambient(ui: &egui::Ui, rect: Rect, palette: &Palette) {
    let tint_rgb = theme::ambient_tint_rgb(palette);
    theme::paint_vertical_gradient(
        ui,
        rect,
        theme::ambient_gradient_stop(tint_rgb, TOP_TINT_STRENGTH, TOP_ALPHA),
        theme::ambient_gradient_stop(tint_rgb, BOTTOM_TINT_STRENGTH, BOTTOM_ALPHA),
    );
}

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let collapsed = app.settings.get().sidebar_collapsed;
    let expanded_w = TOKENS.layout.sidebar_width;
    let rail_w = TOKENS.layout.sidebar_rail_width;
    // The width glides between the two targets; the layout below reads
    // the animated value, so mid-transition frames are consistent.
    let width = column_width(ui.ctx(), collapsed);
    let labels = collapse_fade(ui.ctx(), !collapsed);
    let rail = width < rail_w + (expanded_w - rail_w) * 0.5;
    egui::Panel::left("sidebar")
        .resizable(false)
        .exact_size(width)
        .show_separator_line(false)
        .frame(Frame::new().fill(Color32::TRANSPARENT))
        .show(ui, |ui| {
            // No fill here: the shell paints the ambient wash over the
            // column's full height (window top through the player bar),
            // and this panel's transparent frame lets it show through.
            Frame::new()
                .inner_margin(Margin {
                    left: 12,
                    right: 8,
                    top: 12,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    contents(app, ui, &palette, rail, labels);
                });
        });
}

fn contents(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette, rail: bool, labels: f32) {
    if nav_row(
        ui,
        palette,
        Icon::House,
        "Home",
        app.nav.route == Route::Home,
        rail,
        labels,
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
        rail,
        labels,
    )
    .clicked()
    {
        app.nav.go(Route::Explore);
    }

    if !rail {
        ui.add_space(10.0);
        ui.painter().hline(
            ui.max_rect().x_range().shrink(4.0),
            ui.cursor().top(),
            egui::Stroke::new(1.0, palette.outline),
        );
        ui.add_space(10.0);
    } else {
        ui.add_space(10.0);
    }

    egui::ScrollArea::vertical()
        .id_salt("sidebar-scroll")
        .show(ui, |ui| {
            if rail {
                rail_playlists(app, ui, palette);
                return;
            }
            section_header(ui, palette, "PLAYLISTS");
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
                    let response = playlist_row(ui, palette, &app.covers, playlist, selected);
                    if response.clicked() {
                        app.selected_playlist = Some(playlist.id.clone());
                    }
                }
            } else {
                ui.add_space(4.0);
                ui.horizontal(|sign_in_ui| {
                    if theme::pill_button(sign_in_ui, palette, "Sign in", true).clicked() {
                        app.begin_signin();
                    }
                });
                ui.add_space(4.0);
                theme::subtle(ui, palette, "Bring your YouTube Music library.");
            }
        });
}

/// The rail's playlist stack: bare covers, no labels, nothing at the
/// bottom. Signed out, the user circle stands in for the sign-in pill.
fn rail_playlists(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.signin_running() {
        return;
    }
    if !app.signed_in {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::splat(RAIL_ROW_HEIGHT - 8.0), Sense::click());
        if ui.is_rect_visible(rect) {
            let fill = if response.hovered() {
                palette.surface_hover
            } else {
                palette.surface
            };
            ui.painter()
                .circle_filled(rect.center(), rect.width() / 2.0, fill);
            theme::paint_icon(ui, Icon::User, rect, 18.0, palette.secondary);
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Sign in")
        });
        if response.clicked() {
            app.begin_signin();
        }
        return;
    }
    for playlist in &app.playlists {
        let selected = app.selected_playlist.as_deref() == Some(playlist.id.as_str());
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), RAIL_ROW_HEIGHT), Sense::click());
        if ui.is_rect_visible(rect) {
            let art_size = RAIL_ROW_HEIGHT - 8.0;
            let art = Rect::from_center_size(rect.center(), Vec2::splat(art_size));
            if selected || response.hovered() {
                ui.painter().circle_filled(
                    rect.center(),
                    art_size / 2.0 + 3.0,
                    palette.surface_hover,
                );
            }
            crate::cover::paint_cover(
                ui,
                palette,
                &app.covers,
                Some(playlist.id.as_str()),
                art,
                art_size / 2.0,
                Icon::ListMusic,
            );
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                format!("Playlist: {}", playlist.title),
            )
        });
        if response.clicked() {
            app.selected_playlist = Some(playlist.id.clone());
        }
    }
}

fn section_header(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().text(
            pos2(rect.left() + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::medium(11.5),
            palette.dim,
        );
    }
}

/// One saved-playlist row: the cover, the title, and the faint "N
/// tracks" line. (Pages arrive in M5; selecting is all a click does for
/// now.)
#[allow(clippy::too_many_arguments)]
fn playlist_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    playlist: &fastube_core::models::PlaylistSummary,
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
    crate::cover::paint_cover(
        ui,
        palette,
        covers,
        Some(playlist.id.as_str()),
        art,
        4.0,
        Icon::ListMusic,
    );
    let text_left = art.right() + 12.0;
    let text_right = rect.right() - 8.0;
    // Ellipsize at the panel edge instead of clipping mid-word.
    let mut title_cut = playlist.title.clone();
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
    if title_cut.chars().count() < playlist.title.chars().count() && !title_cut.is_empty() {
        title_cut.push('…');
    }
    let count_line = if playlist.count > 0 {
        format!("{} tracks", playlist.count)
    } else {
        String::new()
    };
    // Title centred when it stands alone; over the faint count line it
    // sits a touch above center.
    let title_cy = if count_line.is_empty() { cy } else { cy - 8.0 };
    painter.text(
        pos2(text_left, title_cy),
        egui::Align2::LEFT_CENTER,
        title_cut,
        theme::medium(14.0),
        if selected {
            palette.accent
        } else {
            palette.text
        },
    );
    if !count_line.is_empty() {
        painter.text(
            pos2(text_left, cy + 9.0),
            egui::Align2::LEFT_CENTER,
            count_line,
            theme::regular(11.5),
            palette.dim,
        );
    }
    theme::focus_ring(ui, &response);
    response
}

/// A navigation row. Expanded: the icon 22 points in, the label in
/// semibold. Rail: the icon centred, no label. `labels` (0..1) fades the
/// label during the collapse glide; active and hovered rows lift.
#[allow(clippy::too_many_arguments)]
fn nav_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    active: bool,
    rail: bool,
    labels: f32,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), NAV_ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = f32::from(TOKENS.radius.pill).min(rect.height() / 2.0);
        if active {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(2.0, 0.0)), radius, palette.surface);
        }
        let hover_fill = if response.hovered() && !active {
            Some(palette.surface_hover.gamma_multiply(0.7))
        } else {
            None
        };
        if let Some(fill) = hover_fill {
            ui.painter()
                .rect_filled(rect.shrink2(vec2(2.0, 0.0)), radius, fill);
        }
        let color = if active || response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        let icon_center_x = if rail {
            rect.center().x
        } else {
            rect.left() + 22.0
        };
        let icon_rect =
            Rect::from_center_size(pos2(icon_center_x, rect.center().y), Vec2::splat(20.0));
        icon.paint_in(ui, icon_rect, 20.0, color);
        if !rail && labels > 0.02 {
            ui.painter().text(
                pos2(rect.left() + 46.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                theme::semibold(TOKENS.type_.size_nav),
                color.gamma_multiply(labels),
            );
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    theme::focus_ring(ui, &response);
    response
}
