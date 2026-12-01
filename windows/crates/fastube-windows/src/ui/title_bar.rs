//! The merged custom title bar and top bar (the M4.5 spec, round 2).
//! With the native frame gone, this one row is the window's chrome.
//! Left to right: the sidebar sandwich button, the FasTUBE brand (which
//! fades out completely with the sidebar's collapse, its slot shrinking
//! with the shared fade), then back/forward/refresh anchored just right
//! of the sidebar column's boundary - their x is the column's current
//! animated width (the round-6 placement), so they ride the collapse
//! glide and sit immediately left of refresh in both widths - then the
//! left-aligned search pill (clear cross plus the two live listen
//! chips inside; while a recognition run is up, the pill becomes the
//! listening strip), and on the right the compact window cluster: the
//! account disc (a small dropdown: identity line + Settings) and the
//! tight drawn min/max/close buttons. Pressing an empty area drags the
//! window; double-clicking one toggles maximize. The settings gear is
//! gone: Settings opens from the account dropdown (and the real
//! settings page lives there).

use egui::{
    Align, Align2, Color32, Layout, Margin, Order, Rect, Sense, Stroke, UiBuilder, Vec2, pos2, vec2,
};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::theme::{self, Palette};
use crate::tokens::TOKENS;
use crate::ui::components::search_field;

/// Windows' caption-button red (the close hover), a platform convention
/// the tokens do not carry.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xe8, 0x11, 0x23);
/// The caption buttons' width, tightened to the ytm-rs cluster (they sit
/// flush against the right edge with full-row hover fills).
const CAPTION_WIDTH: f32 = 38.0;
/// The glyph stroke the caption buttons draw with (thin, Windows-style).
const GLYPH_STROKE: f32 = 1.1;
const ITEM_SPACING: f32 = 8.0;
/// The account disc's diameter (the compact cluster's).
const DISC_DIAMETER: f32 = 24.0;
/// The search pill's generous width, shrinking only when the window is
/// too narrow.
const SEARCH_WIDTH: f32 = 480.0;
const SEARCH_MIN: f32 = 120.0;
/// The brand's slot at full fade (the F mark plus the wordmark); the
/// collapse fade multiplies it away.
const BRAND_WIDTH: f32 = 112.0;
/// The gap between the sidebar column's right boundary and the history
/// cluster anchored to it (the round-6 placement).
const NAV_GAP: f32 = 12.0;
/// The account dropdown's width and fade.
const MENU_WIDTH: f32 = 224.0;
const MENU_FADE_MS: f32 = 120.0;

/// Stable interaction ids (a fresh `Id::unique` every pass would break
/// egui's drag and double-click memories). `Id::new` is deprecated in
/// egui 0.37; `NULL.with(salt)` is the stable constructor.
fn drag_id() -> egui::Id {
    egui::Id::NULL.with("fastube-title-bar-drag")
}

fn menu_id() -> egui::Id {
    egui::Id::NULL.with("fastube-account-menu")
}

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
    let drag = ui.interact(bar_rect, drag_id(), Sense::click_and_drag());
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        toggle_maximize(ui);
    }

    // Right cluster, drawn in right-to-left order: the caption buttons
    // flush to the edge, then the compact account disc.
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let close = caption_button(&mut right, palette, CaptionKind::Close, height);
    let maximize = caption_button(&mut right, palette, CaptionKind::Maximize, height);
    let minimize = caption_button(&mut right, palette, CaptionKind::Minimize, height);
    right.add_space(4.0);
    let disc_rect = account_disc(&mut right, palette, app.signed_in);

    // Caption actions run after the layout pass. Close follows the
    // "Close to tray" setting (the settings page owns the toggle):
    // off, a real exit through the tray Exit's teardown; on, hide to
    // the tray with playback going.
    if close.clicked() {
        if app.settings.get().close_to_tray && app.tray.is_some() {
            app.hide_to_tray = true;
        } else {
            app.request_exit();
        }
    }
    if maximize.clicked() {
        toggle_maximize(ui);
    }
    if minimize.clicked() {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }

    // Left cluster: the sidebar sandwich and the brand, in the flow
    // starting at the window's left edge (over the sidebar column).
    //
    // The brand fades out completely on collapse (the round-3 verdict:
    // icon and name go with the labels), reading the SAME animated fade
    // the sidebar's labels use, never the sidebar's width.
    let collapsed = app.settings.get().sidebar_collapsed;
    let brand_fade = crate::ui::sidebar::collapse_fade(ui.ctx(), !collapsed);
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(bar_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = ITEM_SPACING;
    if theme::icon_button(
        &mut left,
        Icon::Menu,
        16.0,
        palette.secondary,
        palette.text,
        "Toggle sidebar",
    )
    .clicked()
    {
        app.settings
            .set(|s| s.sidebar_collapsed = !s.sidebar_collapsed);
    }
    brand(&mut left, palette, brand_fade);

    // History + refresh cluster, ANCHORED to the sidebar's right
    // boundary (the round-6 verdict, third time asked): its x is the
    // sidebar column's current width - the same animated glide the
    // panel and the shell gradient read - so the buttons ride the
    // collapse glide and sit just outside the column in both widths,
    // immediately left of the refresh button, all on the row's height.
    let nav_left = crate::ui::sidebar::column_width(ui.ctx(), collapsed) + NAV_GAP;
    let nav_rect = Rect::from_min_max(
        pos2(nav_left, bar_rect.top()),
        pos2(bar_rect.right(), bar_rect.bottom()),
    );
    let mut nav = ui.new_child(
        UiBuilder::new()
            .max_rect(nav_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    nav.spacing_mut().item_spacing.x = ITEM_SPACING;
    if nav_button(
        &mut nav,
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
        &mut nav,
        palette,
        Icon::ChevronRight,
        app.nav.can_go_forward(),
        "Forward",
    )
    .clicked()
    {
        app.nav.forward();
    }
    if nav_button(&mut nav, palette, Icon::RotateCw, true, "Refresh").clicked() {
        app.refresh_current_page();
    }

    // The account dropdown: click the disc to open, click away (or pick
    // an entry) to close. It floats on its own layer above the panels.
    let mut open = ui.data(|data| data.get_temp::<bool>(menu_id()).unwrap_or(false));
    if ui
        .interact(disc_rect, menu_id().with("disc"), Sense::click())
        .clicked()
    {
        open = !open;
    }
    let menu_rect = if open {
        account_menu(app, ui, palette, disc_rect, &mut open)
    } else {
        None
    };
    if open
        && ui.input(|input| input.pointer.any_click())
        && let Some(p) = ui.input(|input| input.pointer.interact_pos())
        && !disc_rect.contains(p)
        && !menu_rect.is_some_and(|rect| rect.contains(p))
    {
        open = false;
    }
    ui.data_mut(|data| data.insert_temp(menu_id(), open));

    // The search pill fills the room between the history cluster (it
    // ends at the refresh button) and the right one, clamped to the
    // generous target. The right cluster's full width (captions + gap +
    // account disc) is reserved, so a narrow window shrinks the pill
    // instead of covering the disc.
    let right_cluster = CAPTION_WIDTH * 3.0 + 4.0 + DISC_DIAMETER + 6.0;
    let room = bar_rect.right() - right_cluster - (nav.cursor().left() + 12.0);
    let search_width = room.clamp(0.0, SEARCH_WIDTH);
    if search_width >= SEARCH_MIN {
        let cy = bar_rect.center().y;
        let pill_left = nav.cursor().left() + 12.0;
        let pill_rect = Rect::from_min_max(
            pos2(pill_left, cy - 17.0),
            pos2(pill_left + search_width, cy + 17.0),
        );
        let phase = app.recognize.phase();
        if phase != crate::state::recognize::Phase::Idle {
            // A recognition run owns the pill: the same row expands into
            // the listening strip (no popup), the field comes back when
            // the run ends.
            listening_strip(app, ui, palette, pill_rect, phase);
        } else {
            let mut pill_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(pill_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let mut query = std::mem::take(&mut app.nav.search_text);
            let response = search_field::search_field(
                &mut pill_ui,
                palette,
                egui::Id::NULL.with("fastube-global-search"),
                &mut query,
                "Search songs, artists, or albums",
                search_width,
                Some(&mut |decor_ui: &mut egui::Ui| {
                    listen_chips(app, decor_ui, palette);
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
}

/// The listening strip: while a recognition run lives, the pill's row
/// expands into it - an accent disc with the source's icon, the status
/// line, live FFT bars tinted by the ambient accent - and the two
/// chips stay at the right end, accent-tinted while listening. A
/// "Nothing found" verdict keeps the strip up with flat bars until the
/// chip click dismisses it.
fn listening_strip(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    rect: Rect,
    phase: crate::state::recognize::Phase,
) {
    use crate::recognize::meter::BARS;
    use crate::state::recognize::Phase;

    let accent = palette.accent;
    let wash = theme::blend(palette.surface, accent, 0.30);
    ui.painter()
        .rect_filled(rect, f32::from(TOKENS.radius.search), wash);
    let cy = rect.center().y;

    // The source disc: headphones for loopback, the mic for microphone.
    let disc = Rect::from_center_size(pos2(rect.left() + 24.0, cy), Vec2::splat(24.0));
    ui.painter().circle_filled(disc.center(), 12.0, accent);
    let icon = app
        .recognize
        .source()
        .map(crate::recognize::Source::icon)
        .unwrap_or(Icon::Headphones);
    theme::paint_icon(ui, icon, disc, 14.0, palette.on_accent);

    // The status line.
    let status = match phase {
        Phase::Listening { hearing: false, .. } => "Listening...",
        Phase::Listening { hearing: true, .. } => "Hearing it, keep it playing",
        Phase::Identifying => "Checking what it heard...",
        Phase::NotFound => "Nothing found",
        Phase::Idle => return,
    };
    ui.painter().text(
        pos2(rect.left() + 46.0, cy),
        Align2::LEFT_CENTER,
        status,
        theme::medium(13.0),
        palette.text,
    );

    // The bars, between the text and the chips. A verdict-less miss
    // paints them flat (the spec's empty FFT).
    let bars = if phase == Phase::NotFound {
        [0.0; BARS]
    } else {
        app.recognize.bars()
    };
    let bars_left = rect.left() + 244.0;
    let bars_right = rect.right() - 72.0;
    if bars_right > bars_left + 40.0 {
        let slot = (bars_right - bars_left) / BARS as f32;
        for (i, level) in bars.iter().enumerate() {
            let height = 2.0 + level * 16.0;
            let cx = bars_left + slot * (i as f32 + 0.5);
            ui.painter().rect_filled(
                Rect::from_center_size(pos2(cx, cy), vec2(4.0, height)),
                2.0,
                accent,
            );
        }
    }

    // The chips, in the same slot the search field gives them.
    let chips_rect = Rect::from_min_max(
        pos2(rect.right() - 70.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    let mut chips_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(chips_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    chips_ui.spacing_mut().item_spacing.x = 2.0;
    listen_chips(app, &mut chips_ui, palette);
}

/// The two listen chips at the pill's right end: headphones start a
/// loopback window off the selected output device, the mic a window on
/// the selected microphone. While a run is live (or its verdict sits in
/// the strip) both chips tint with the ambient accent, and a click
/// cancels the run or dismisses the "Nothing found" strip.
fn listen_chips(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    use crate::recognize::Source;
    use crate::state::recognize::Phase;

    ui.spacing_mut().item_spacing.x = 2.0;
    let phase = app.recognize.phase();
    let tinted = phase != Phase::Idle;
    let (rest, hot) = if tinted {
        (palette.accent, palette.text)
    } else {
        (palette.secondary, palette.text)
    };
    if theme::icon_button(
        ui,
        Icon::Headphones,
        15.0,
        rest,
        hot,
        "Recognize what is playing",
    )
    .clicked()
    {
        match phase {
            Phase::Idle => {
                let device = app.settings.get().recognize_output.clone();
                app.start_recognition(Source::Loopback { device });
            }
            Phase::Listening { .. } | Phase::Identifying => app.cancel_recognition(),
            Phase::NotFound => app.dismiss_recognition(),
        }
    }
    if theme::icon_button(
        ui,
        Icon::Mic,
        15.0,
        rest,
        hot,
        "Recognize through the microphone",
    )
    .clicked()
    {
        match phase {
            Phase::Idle => {
                let device = app.settings.get().recognize_input.clone();
                app.start_recognition(Source::Mic { device });
            }
            Phase::Listening { .. } | Phase::Identifying => app.cancel_recognition(),
            Phase::NotFound => app.dismiss_recognition(),
        }
    }
}

/// The compact account disc: accent-tinted when signed in, a quiet
/// surface when not. Clicking it toggles the identity dropdown (the
/// caller registers the click interaction over the returned rect).
fn account_disc(ui: &mut egui::Ui, palette: &Palette, signed_in: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(DISC_DIAMETER), Sense::hover());
    if ui.is_rect_visible(rect) {
        let (fill, glyph) = if signed_in {
            (palette.accent.gamma_multiply(0.4), palette.text)
        } else {
            (palette.surface, palette.secondary)
        };
        ui.painter()
            .circle_filled(rect.center(), DISC_DIAMETER / 2.0, fill);
        theme::paint_icon(ui, Icon::User, rect, 13.0, glyph);
    }
    rect
}

/// The account dropdown: an identity line (the vault carries only the
/// session cookie, so the display name is a static stand-in), then the
/// Settings entry, and Sign in while signed out. Returns the painted
/// rect (for the click-away check) or `None` when nothing shows.
fn account_menu(
    app: &mut FastubeApp,
    ui: &egui::Ui,
    palette: &Palette,
    disc_rect: Rect,
    open: &mut bool,
) -> Option<Rect> {
    let t = theme::fade(ui.ctx(), menu_id().with("fade"), *open, MENU_FADE_MS);
    if t <= 0.01 {
        return None;
    }
    let tint = |color: Color32| color.gamma_multiply(t);
    let pos = pos2(
        disc_rect.center().x - MENU_WIDTH / 2.0,
        disc_rect.bottom() + 6.0,
    );
    let response = egui::Area::new(menu_id())
        .order(Order::Foreground)
        .fixed_pos(pos)
        .movable(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(tint(palette.surface_raised))
                .stroke(Stroke::new(1.0, tint(palette.outline)))
                .corner_radius(TOKENS.radius.card as u8)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: tint(palette.shadow),
                })
                .inner_margin(Margin {
                    left: 6,
                    right: 6,
                    top: 6,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    // The identity block. No cookie material ever lands
                    // here: the vault stores the header, not a profile.
                    let (id_rect, _) =
                        ui.allocate_exact_size(vec2(MENU_WIDTH - 12.0, 38.0), Sense::hover());
                    let cy = id_rect.center().y;
                    ui.painter().text(
                        pos2(id_rect.left() + 8.0, cy - 8.0),
                        Align2::LEFT_CENTER,
                        "FasTUBE account",
                        theme::medium(13.0),
                        tint(palette.text),
                    );
                    ui.painter().text(
                        pos2(id_rect.left() + 8.0, cy + 8.0),
                        Align2::LEFT_CENTER,
                        if app.signed_in {
                            "Signed in"
                        } else {
                            "Signed out"
                        },
                        theme::regular(11.5),
                        tint(palette.dim),
                    );

                    ui.painter().hline(
                        ui.max_rect().x_range().shrink(6.0),
                        ui.cursor().top(),
                        Stroke::new(1.0, tint(palette.outline)),
                    );
                    ui.add_space(4.0);

                    if menu_row(ui, palette, &tint, Icon::Settings, "Settings").clicked() {
                        app.nav.go(Route::Settings);
                        *open = false;
                    }
                    if !app.signed_in
                        && menu_row(ui, palette, &tint, Icon::User, "Sign in").clicked()
                    {
                        app.begin_signin();
                        *open = false;
                    }
                });
        });
    Some(response.response.rect)
}

/// One clickable dropdown row (icon + label), hover-filled.
fn menu_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    tint: &impl Fn(Color32) -> Color32,
    icon: Icon,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(MENU_WIDTH - 12.0, 30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(
                rect,
                f32::from(TOKENS.radius.card).min(rect.height() / 2.0),
                tint(palette.surface_hover),
            );
        }
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(15.0));
        theme::paint_icon(ui, icon, icon_rect, 15.0, tint(palette.secondary));
        ui.painter().text(
            pos2(rect.left() + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::medium(13.0),
            tint(palette.text),
        );
    }
    theme::focus_ring(ui, &response);
    response
}

/// The FasTUBE brand: the F monogram plus the wordmark, fading out
/// completely as the sidebar collapses (`fade` is the shared collapse
/// fade; the brand's slot shrinks with it, so the nav arrows glide left
/// into the freed room and the collapsed rail keeps only the sandwich
/// area at the window's top). Clicks pass through to the drag background
/// (the brand is not a control).
fn brand(ui: &mut egui::Ui, palette: &Palette, fade: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(BRAND_WIDTH * fade, 32.0), Sense::hover());
    if fade <= 0.02 || !ui.is_rect_visible(rect) {
        return;
    }
    let tint = |color: Color32| color.gamma_multiply(fade);
    let cy = rect.center().y;
    let mark = Rect::from_center_size(pos2(rect.left() + 14.0, cy), Vec2::splat(28.0));
    let painter = ui.painter();
    painter.rect_filled(mark, 8.0, tint(TOKENS.color.accent_fallback));
    // The F: stem plus two arms, in the near-black ink an accent takes.
    let ink = tint(
        TOKENS
            .color
            .accent_fallback
            .lerp_to_gamma(Color32::BLACK, 0.92),
    );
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
        tint(palette.text),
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
                (c.x - 4.5)..=(c.x + 4.5),
                c.y,
                egui::Stroke::new(GLYPH_STROKE, color),
            );
        }
        CaptionKind::Maximize => {
            if maximized {
                // Restore: two overlapping squares, the back one offset up.
                painter.rect_stroke(
                    Rect::from_min_size(pos2(c.x - 2.0, c.y - 5.5), Vec2::splat(8.5)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.rect_stroke(
                    Rect::from_min_size(pos2(c.x - 5.5, c.y - 2.0), Vec2::splat(8.5)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            } else {
                painter.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(9.5)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        CaptionKind::Close => {
            painter.line_segment(
                [pos2(c.x - 4.0, c.y - 4.0), pos2(c.x + 4.0, c.y + 4.0)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x - 4.0, c.y + 4.0), pos2(c.x + 4.0, c.y - 4.0)],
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
