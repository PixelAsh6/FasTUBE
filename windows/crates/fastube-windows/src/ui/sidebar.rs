//! The left sidebar: the nav rows (Home, Explore; the Search item lives
//! in the title bar's pill), the "PLAYLISTS" section with the sign-in
//! pill or the signed-in playlist list (cover art, title, faint track
//! count). The title bar's sandwich toggles it between the full width
//! and a 64 px rail: nav icons centred, playlist covers stacked below,
//! no labels, nothing pinned at the bottom. The collapse runs one
//! ease-in-out cubic glide over 200 ms (the ytm-rs smoothness): the
//! width, the label fades and the title bar's brand all ride the same
//! factor, the icons hold their exact size and x-position the whole
//! way, the PLAYLISTS heading's vertical space collapses so the
//! playlist items only drift up slightly, and the labels fade while
//! sliding a touch left toward their icons. The playlist list itself is
//! continuous across the glide (row height, cover size and the hover
//! halo interpolate; no mid-glide content swap). The separator between
//! Explore and the playlist section renders in both widths. Row glows
//! carry the ambient accent (the round-4 rule: hover and selected
//! washes come from the theme's ambient helpers, never grey), and the
//! highlight derives from the one current route, so opening a page
//! moves it and exactly one row (or none) is lit. Playlist titles stay
//! theme white. The collapsed state persists in settings. The surface is a translucent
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
use crate::palette::ease_in_out_cubic;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;

/// A sidebar row (tokens: nav size + breathing room).
const NAV_ROW_HEIGHT: f32 = 40.0;
/// The saved-playlist row expanded; the glide lands it slightly shorter.
const ROW_HEIGHT: f32 = 56.0;
/// The rail's cover row, the glide's landing height.
const RAIL_ROW_HEIGHT: f32 = 48.0;
/// The expanded cover square; the rail's lands slightly smaller.
const COVER_SIZE: f32 = 44.0;
/// The rail's cover square.
const RAIL_COVER_SIZE: f32 = 40.0;
const ITEM_PADDING: f32 = 8.0;
/// The duration of the one collapse glide: the width, the label fades
/// and every reader of the collapse factor share it.
const GLIDE_MS: f32 = 200.0;
/// How far a label slides left toward its icon while it fades out
/// during the collapse glide. 0.0 turns the slide off, leaving a pure
/// in-place fade.
const LABEL_SLIDE_PX: f32 = 8.0;
/// The gradient's stops over the backdrop (the round-3 verdict: the rail
/// reads translucent and darker than the ambient, the tint strongest at
/// the top): ~55% black under a 35% wash at the top, ~70% black with
/// almost no tint at the bottom.
const TOP_TINT_STRENGTH: f32 = 0.35;
const TOP_ALPHA: u8 = 140;
const BOTTOM_TINT_STRENGTH: f32 = 0.05;
const BOTTOM_ALPHA: u8 = 178;

fn labels_id() -> egui::Id {
    egui::Id::NULL.with("fastube-sidebar-labels")
}

/// The collapse factor (0 = fully collapsed, 1 = fully expanded): one
/// ease-in-out cubic glide over GLIDE_MS, keyed on the shared id so
/// every reader - the column width, the labels, the title bar's brand -
/// moves on the same curve and clock.
pub(crate) fn collapse_fade(ctx: &egui::Context, expanded: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(
        labels_id(),
        expanded,
        GLIDE_MS / 1000.0,
        ease_in_out_cubic,
    )
}

/// The sidebar column's animated width: the collapse factor mapped over
/// the two token widths, so the panel, the shell's ambient wash and the
/// title bar's anchored buttons all read one glide, mid-transition
/// included.
pub(crate) fn column_width(ctx: &egui::Context, collapsed: bool) -> f32 {
    let rail_w = TOKENS.layout.sidebar_rail_width;
    let expanded_w = TOKENS.layout.sidebar_width;
    rail_w + (expanded_w - rail_w) * collapse_fade(ctx, !collapsed)
}

/// The one sidebar squircle radius, straight from the design tokens'
/// radii (the cover value): playlist covers and the Home/Explore rows
/// share it, so the whole column reads as one rounded-square family.
fn squircle_radius() -> f32 {
    f32::from(TOKENS.radius.cover)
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
                    right: 12,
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
        labels,
    )
    .clicked()
    {
        app.nav.go(Route::Explore);
    }

    // The separator between Explore and the playlist section renders in
    // BOTH widths: a thin line with small side insets, the same style
    // either way (the round-7 verdict: it must not vanish in the rail).
    ui.add_space(10.0);
    ui.painter().hline(
        ui.max_rect().x_range().shrink(4.0),
        ui.cursor().top(),
        egui::Stroke::new(1.0, palette.outline),
    );
    ui.add_space(10.0);

    egui::ScrollArea::vertical()
        .id_salt("sidebar-scroll")
        .show(ui, |ui| {
            // The PLAYLISTS heading's vertical space collapses with the
            // glide, so the playlist items below only drift up slightly
            // as it frees; the heading itself fades while sliding left.
            let header_h = 24.0 * labels;
            if header_h > 0.5 {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::hover());
                if ui.is_rect_visible(rect) {
                    ui.painter().text(
                        pos2(
                            rect.left() + 6.0 - LABEL_SLIDE_PX * (1.0 - labels),
                            rect.center().y,
                        ),
                        egui::Align2::LEFT_CENTER,
                        "PLAYLISTS",
                        theme::medium(11.5),
                        palette.dim.gamma_multiply(labels),
                    );
                }
                ui.add_space(6.0 * labels);
            }
            if app.signin_running() {
                if !rail {
                    ui.add_space(ITEM_PADDING);
                    theme::subtle(ui, palette, "Waiting for the sign-in window...");
                }
                return;
            }
            if !app.signed_in {
                if rail {
                    // The user circle stands in for the sign-in pill in
                    // the rail.
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(RAIL_ROW_HEIGHT - 8.0), Sense::click());
                    if ui.is_rect_visible(rect) {
                        let fill = if response.hovered() {
                            palette.ambient_hover()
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
                return;
            }
            // The empty message is only honest after a landed fetch that
            // returned zero: never while a fetch is pending (the old
            // fallback rendered it mid-flight and flickered against the
            // list), and never after a bare failure. While loading or
            // unloaded the section simply stays quiet.
            if app.playlists.is_empty() && app.playlists_ready() && !app.playlists_loading() {
                if !rail {
                    ui.add_space(ITEM_PADDING);
                    theme::subtle(ui, palette, "No playlists on this account yet.");
                }
                return;
            }
            // One continuous list across the glide: the same rows
            // compact into the rail's bare covers instead of swapping
            // content at a width threshold. The highlight derives from
            // the current route alone: clicking a row opens its
            // collection page, so opening anything else (Home, Explore,
            // search) unlights it.
            for playlist in &app.playlists {
                let selected =
                    matches!(&app.nav.route, Route::Collection(open) if *open == playlist.id);
                let response = playlist_row(ui, palette, &app.covers, playlist, selected, labels);
                if response.clicked() {
                    app.nav.go(Route::Collection(playlist.id.clone()));
                }
            }
        });
}

/// One saved-playlist row, continuous across the glide: at `labels` 1
/// the expanded row (44 px cover, title, faint track count), at 0 the
/// rail's bare squircle cover. The row compacts slightly, the hover
/// halo morphs from the full-width band to a pad hugging the cover, and
/// the text fades while sliding a touch left toward the cover. Hover
/// and selected fills follow the round-4 accent rule (the ambient
/// washes, never grey), and the title stays theme white. (Pages arrive
/// in M5; opening the collection route is all a click does for now.)
fn playlist_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    covers: &crate::cover::CoverStore,
    playlist: &fastube_core::models::PlaylistSummary,
    selected: bool,
    labels: f32,
) -> egui::Response {
    let height = RAIL_ROW_HEIGHT + (ROW_HEIGHT - RAIL_ROW_HEIGHT) * labels;
    let art_size = RAIL_COVER_SIZE + (COVER_SIZE - RAIL_COVER_SIZE) * labels;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let cy = rect.center().y;
    // The cover rides from the expanded left padding to the rail's
    // centre line: 12/12 panel margins leave the 40 px cover filling
    // the 40 px content column exactly, so its centre is 20 px in from
    // the content edge - the same line the nav icons hold.
    let art_cx = rect.left() + 20.0 + (ITEM_PADDING + art_size / 2.0 - 20.0) * labels;
    let art = Rect::from_center_size(pos2(art_cx, cy), Vec2::splat(art_size));
    let painter = ui.painter();
    if selected || response.hovered() {
        // The halo morphs between the expanded full-row band (labels 1)
        // and the rail's pad hugging the cover (labels 0), one token
        // squircle radius either way.
        let pad = Rect::from_min_max(
            pos2(
                rect.left() + (art.left() - 3.0 - rect.left()) * (1.0 - labels),
                rect.top() + (art.top() - 3.0 - rect.top()) * (1.0 - labels),
            ),
            pos2(
                rect.right() + (art.right() + 3.0 - rect.right()) * (1.0 - labels),
                rect.bottom() + (art.bottom() + 3.0 - rect.bottom()) * (1.0 - labels),
            ),
        );
        painter.rect_filled(
            pad,
            squircle_radius(),
            // The round-4 accent rule: the ambient washes, never grey.
            if selected {
                if response.hovered() {
                    palette.ambient_active_hover()
                } else {
                    palette.ambient_active()
                }
            } else {
                palette.ambient_hover()
            },
        );
    }
    crate::cover::paint_cover(
        ui,
        palette,
        covers,
        Some(playlist.id.as_str()),
        art,
        squircle_radius(),
        Icon::ListMusic,
    );
    if labels > 0.02 {
        let text_left = art.right() + 12.0 - LABEL_SLIDE_PX * (1.0 - labels);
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
        // Title centred when it stands alone; over the faint count line
        // it sits a touch above center.
        let title_cy = if count_line.is_empty() { cy } else { cy - 8.0 };
        painter.text(
            pos2(text_left, title_cy),
            egui::Align2::LEFT_CENTER,
            title_cut,
            theme::medium(14.0),
            // Titles stay theme white in every state (the round-7
            // verdict: the accent belongs to the wash, not the text).
            palette.text.gamma_multiply(labels),
        );
        if !count_line.is_empty() {
            painter.text(
                pos2(text_left, cy + 9.0),
                egui::Align2::LEFT_CENTER,
                count_line,
                theme::regular(11.5),
                palette.dim.gamma_multiply(labels),
            );
        }
    }
    theme::focus_ring(ui, &response);
    response
}

/// A navigation row. The icon holds its exact size and x-position
/// through the whole glide (22 px in from the content edge, which is
/// also the rail's centre line); the label fades and slides slightly
/// left toward the icon as it vanishes. Active and hovered rows lift as
/// squircle bands on the shared token radius, filled with the ambient
/// accent washes (the round-4 rule: never grey).
fn nav_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    active: bool,
    labels: f32,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), NAV_ROW_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = squircle_radius().min(rect.height() / 2.0);
        if active {
            let fill = if response.hovered() {
                palette.ambient_active_hover()
            } else {
                palette.ambient_active()
            };
            ui.painter()
                .rect_filled(rect.shrink2(vec2(2.0, 0.0)), radius, fill);
        } else if response.hovered() {
            ui.painter().rect_filled(
                rect.shrink2(vec2(2.0, 0.0)),
                radius,
                palette.ambient_hover(),
            );
        }
        let color = if active || response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        // The icon never moves: 20 px in from the content edge is the
        // rail's true centre (12/12 margins, 40 px content) and the
        // expanded slot.
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(20.0));
        icon.paint_in(ui, icon_rect, 20.0, color);
        if labels > 0.02 {
            ui.painter().text(
                pos2(
                    rect.left() + 46.0 - LABEL_SLIDE_PX * (1.0 - labels),
                    rect.center().y,
                ),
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
