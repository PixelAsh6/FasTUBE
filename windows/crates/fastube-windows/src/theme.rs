//! Shared palette, typography, and base widgets. The port of TubeFast's
//! theme module, re-anchored on `design\tokens.json`: every constant here
//! is a token value, not an invention. Every color resolves through a
//! [`Theme`] instance (dark filled, light reserved) into [`Palette`], so
//! the album-art accent can drive every surface without per-widget
//! overrides and a light theme later only swaps the instance.

use egui::{Color32, CornerRadius, Rect, Response, Sense, Stroke, Vec2, pos2};

use crate::icons::Icon;
use crate::tokens::TOKENS;

/// How long egui's easing runs (the tokens' hover fade).
pub fn animation_time() -> f32 {
    TOKENS.motion.hover_fade_ms / 1000.0
}

/// The player-bar row heights, straight from the tokens.
pub fn row_height() -> f32 {
    TOKENS.layout.row_height
}

/// Every resolved color the interface paints with, for one theme. The
/// dark instance is filled from the design tokens (plus the two derived
/// chrome surfaces the tokens file does not carry); the light instance
/// is reserved with analogous values, unused while v1 ships dark only.
/// Nothing outside this struct may pick a surface color, so a light
/// theme later only swaps the instance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The window/base background.
    pub base: Color32,
    /// The central content area.
    pub content: Color32,
    /// Cards, inputs, the raised elements.
    pub surface: Color32,
    pub surface_raised: Color32,
    /// The sidebar's own darker strip.
    pub sidebar: Color32,
    /// The player bar's darker, art-tinted surface.
    pub bar_surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub outline: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_faint: Color32,
    /// The plain accent when dynamic accenting is off.
    pub accent_fallback: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub overlay: Color32,
    pub shadow: Color32,
}

impl Theme {
    /// The dark theme, resolved from the design tokens. The two chrome
    /// surfaces the tokens do not name are derived: both sink the base
    /// toward black so the sidebar and the player bar read as bands
    /// darker than the content over the shared backdrop.
    pub fn dark() -> Self {
        let c = &TOKENS.color;
        Self {
            base: c.base,
            content: c.content,
            surface: c.surface,
            surface_raised: c.surface_raised,
            sidebar: c.base.lerp_to_gamma(Color32::BLACK, 0.30),
            bar_surface: c.base.lerp_to_gamma(Color32::BLACK, 0.35),
            surface_hover: c.hover,
            surface_active: c.active,
            outline: c.outline,
            text: c.text,
            text_secondary: c.text_secondary,
            text_faint: c.text_faint,
            accent_fallback: c.accent_fallback,
            danger: c.danger,
            warning: c.warning,
            success: c.success,
            overlay: c.overlay,
            shadow: Color32::from_black_alpha(140),
        }
    }

    /// The light theme, reserved: analogous values tuned for a bright
    /// surface, never selected in v1 (no UI switcher). Every field is
    /// filled so a later light mode only flips the instance.
    pub fn light() -> Self {
        Self {
            base: Color32::from_rgb(0xf6, 0xf3, 0xf9),
            content: Color32::from_rgb(0xfd, 0xfc, 0xfe),
            surface: Color32::from_rgb(0xec, 0xe6, 0xf1),
            surface_raised: Color32::from_rgb(0xe1, 0xda, 0xe8),
            sidebar: Color32::from_rgb(0xef, 0xe9, 0xf5),
            bar_surface: Color32::from_rgb(0xe9, 0xe2, 0xef),
            surface_hover: Color32::from_rgb(0xdd, 0xd4, 0xe6),
            surface_active: Color32::from_rgb(0xcf, 0xc5, 0xda),
            outline: Color32::from_rgb(0xc5, 0xbc, 0xcf),
            text: Color32::from_rgb(0x1b, 0x16, 0x20),
            text_secondary: Color32::from_rgb(0x56, 0x4e, 0x63),
            text_faint: Color32::from_rgb(0x8a, 0x80, 0x98),
            accent_fallback: Color32::from_rgb(0x65, 0x05, 0x99),
            danger: Color32::from_rgb(0xc6, 0x2f, 0x3f),
            warning: Color32::from_rgb(0x9a, 0x6b, 0x0f),
            success: Color32::from_rgb(0x17, 0x7a, 0x45),
            overlay: Color32::from_rgba_unmultiplied(0x14, 0x0f, 0x18, 0x66),
            shadow: Color32::from_black_alpha(60),
        }
    }
}

/// The palette every view paints with: a [`Theme`] resolved for the
/// frame plus the live accent. Field names follow TubeFast's; values
/// come from the theme instance. `with_accent` swaps the accent trio
/// when the album art drives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// The window/base background.
    pub window: Color32,
    /// Side panels and bars sit on this.
    pub panel: Color32,
    /// The sidebar's own darker strip (the theme's).
    pub sidebar: Color32,
    /// The player bar's darker surface (the theme's).
    pub bar_surface: Color32,
    /// The central content area.
    pub content: Color32,
    pub surface: Color32,
    pub surface_raised: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub outline: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub overlay: Color32,
    pub shadow: Color32,
    /// The colour a page's header fades from when album art does not tint
    /// it; its alpha is the strength. Transparent leaves the plain window.
    pub tint: Color32,
}

impl Palette {
    /// Resolves a theme instance plus the frame's accent.
    pub fn from_theme(theme: &Theme, accent: Color32) -> Self {
        Self {
            window: theme.base,
            panel: theme.base,
            sidebar: theme.sidebar,
            bar_surface: theme.bar_surface,
            content: theme.content,
            surface: theme.surface,
            surface_raised: theme.surface_raised,
            surface_hover: theme.surface_hover,
            surface_active: theme.surface_active,
            outline: theme.outline,
            text: theme.text,
            secondary: theme.text_secondary,
            dim: theme.text_faint,
            accent,
            accent_hover: accent.lerp_to_gamma(Color32::WHITE, 0.10),
            on_accent: accent.lerp_to_gamma(Color32::BLACK, 0.92),
            danger: theme.danger,
            warning: theme.warning,
            overlay: theme.overlay,
            shadow: theme.shadow,
            tint: Color32::TRANSPARENT,
        }
    }

    /// The dark-only theme from the tokens.
    pub fn dark() -> Self {
        Self::from_theme(&Theme::dark(), TOKENS.color.accent_fallback)
    }

    /// Replaces the accent trio. The hover step and the on-accent ink are
    /// derived the way TubeFast derives them: a light step toward white,
    /// and a near-black that keeps the hue.
    pub fn with_accent(mut self, accent: Color32) -> Self {
        self.accent = accent;
        self.accent_hover = accent.lerp_to_gamma(Color32::WHITE, 0.10);
        self.on_accent = accent.lerp_to_gamma(Color32::BLACK, 0.92);
        self
    }

    /// A colour derived from album art, softened so it can sit behind text
    /// (lightness scaled to 0.38 in dark mode - the round-4 verdict lifted
    /// the ambient tint a bit brighter than the original 0.30).
    pub fn tint_from_art(&self, rgb: [u8; 3]) -> Color32 {
        let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let lightness = (max + min) / 2.0;
        let target = 0.38;
        let (r, g, b) = if lightness < 0.01 {
            (target, target, target)
        } else {
            let scale = target / lightness;
            (
                (r * scale).min(1.0),
                (g * scale).min(1.0),
                (b * scale).min(1.0),
            )
        };
        Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
    }

    /// The hover wash over the content colour: the accent one step brighter
    /// at hover strength (the round-4 verdict: hovers carry the ambient
    /// accent, never plain grey). White text stays readable over it.
    pub fn ambient_hover(&self) -> Color32 {
        blend(self.content, self.accent_hover, 0.30)
    }

    /// The selected wash under white text: a stronger ambient accent.
    pub fn ambient_active(&self) -> Color32 {
        blend(self.content, self.accent, 0.40)
    }

    /// The selected chip's hover step: the same wash one step brighter.
    pub fn ambient_active_hover(&self) -> Color32 {
        blend(self.content, self.accent_hover, 0.45)
    }

    /// The wash behind the pill's selected glyphs (the inline-completion
    /// highlight): the ambient accent carries the background, and the
    /// glyphs themselves stay theme text (the apply step pins their color).
    pub fn selection_wash(&self) -> Color32 {
        blend(self.content, self.accent_hover, 0.55)
    }
}

/// Inter at its four weights, registered as families of their own the way
/// TubeFast registers them, so `medium()`/`semibold()`/`bold()` resolve.
pub mod fonts {
    use egui::{FontDefinitions, FontFamily};

    /// Installs the font definitions (Inter Regular/Medium/SemiBold/Bold
    /// as proportional faces, egui's own monospace kept). Runs once at
    /// startup; the `system_fallbacks` flag selects whether egui's OS
    /// font fallback list joins (off in snapshot tests, so text metrics
    /// match across machines).
    pub fn install(ctx: &egui::Context, _system_fallbacks: bool) {
        let mut fonts = FontDefinitions::default();
        for (name, bytes) in [
            ("inter-regular", &INTER_REGULAR),
            ("inter-medium", &INTER_MEDIUM),
            ("inter-semibold", &INTER_SEMIBOLD),
            ("inter-bold", &INTER_BOLD),
        ] {
            fonts.font_data.insert(
                name.to_owned(),
                std::sync::Arc::new(egui::FontData::from_static(bytes)),
            );
        }
        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        for name in [
            "inter-regular",
            "inter-medium",
            "inter-semibold",
            "inter-bold",
        ] {
            proportional.insert(0, name.to_owned());
        }
        // Weight families the text helpers address by name.
        for (family, name) in [
            (FontFamily::Name("inter-medium".into()), "inter-medium"),
            (FontFamily::Name("inter-semibold".into()), "inter-semibold"),
            (FontFamily::Name("inter-bold".into()), "inter-bold"),
        ] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_owned());
        }
        ctx.set_fonts(fonts);
    }

    const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
    const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.otf");
    const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
    const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.otf");
}

/// Installs fonts and icons once.
pub fn install(ctx: &egui::Context, system_fallbacks: bool) {
    fonts::install(ctx, system_fallbacks);
    crate::icons::install(ctx);
}

pub fn regular(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Proportional)
}

pub fn medium(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("inter-medium".into()))
}

pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("inter-semibold".into()))
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("inter-bold".into()))
}

/// A static icon (allocated, centred in the current flow).
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        icon.paint_in(ui, rect, size, color);
    }
    response
}

/// Paints an icon centred in `rect` without allocating space.
pub fn paint_icon(ui: &egui::Ui, icon: Icon, rect: egui::Rect, size: f32, color: Color32) {
    let icon_rect = egui::Rect::from_center_size(
        rect.center() + play_glyph_offset(icon, size),
        Vec2::splat(size),
    );
    icon.paint_in(ui, icon_rect, size, color);
}

/// Make keyboard focus visible without changing the control's layout.
pub fn focus_ring(ui: &egui::Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            4.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Outside,
        );
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}

/// The padding [`icon_button`] keeps around its glyph on every side. A
/// caller that places an icon button inside a fixed box must give the box
/// at least `size + ICON_BUTTON_PAD`.
pub const ICON_BUTTON_PAD: f32 = 12.0;

/// A frameless icon control whose colour lifts on hover.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    color: Color32,
    hover: Color32,
    tooltip: &str,
) -> Response {
    let edge = size + ICON_BUTTON_PAD;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(edge), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    if ui.is_rect_visible(rect) {
        let tint = if response.hovered() || response.has_focus() {
            hover
        } else {
            color
        };
        let scale = if response.is_pointer_button_down_on() {
            0.92
        } else {
            1.0
        };
        paint_icon(ui, icon, rect, size * scale, tint);
    }
    focus_ring(ui, &response);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// Horizontal offset that optically centers play triangles. Lucide includes
/// a 1/24-width shift; a measured 3% shift centers the icon. Use this
/// everywhere instead of per-call adjustments.
pub fn play_glyph_offset(icon: Icon, icon_size: f32) -> Vec2 {
    if matches!(icon, Icon::PlayFilled | Icon::Play) {
        Vec2::new(icon_size * (0.03 - 1.0 / 24.0), 0.0)
    } else {
        Vec2::ZERO
    }
}

pub fn circle_button(
    ui: &mut egui::Ui,
    icon: Icon,
    diameter: f32,
    fill: Color32,
    fill_hover: Color32,
    icon_color: Color32,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let grow = if hovered { 1.05 } else { 1.0 };
        let radius = diameter / 2.0 * grow;
        let fill = if hovered { fill_hover } else { fill };
        ui.painter().circle_filled(rect.center(), radius, fill);
        let icon_size = diameter * 0.46;
        let offset = play_glyph_offset(icon, icon_size);
        let icon_rect =
            egui::Rect::from_center_size(rect.center() + offset, Vec2::splat(icon_size));
        icon.paint_in(ui, icon_rect, icon_size, icon_color);
    }
    focus_ring(ui, &response);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// A disc the size of a [`circle_button`] whose icon is replaced by a
/// spinner: the pressed play button shows the player is reacting.
pub fn circle_spinner(
    ui: &mut egui::Ui,
    diameter: f32,
    fill: Color32,
    spin: Color32,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, ui.is_enabled(), tooltip)
    });
    if ui.is_rect_visible(rect) {
        ui.painter()
            .circle_filled(rect.center(), diameter / 2.0, fill);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        ));
        spinner(&mut child, diameter * 0.55, spin);
    }
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// A pill-shaped text button: filled for the primary action, outlined
/// otherwise.
pub fn pill_button(ui: &mut egui::Ui, palette: &Palette, label: &str, primary: bool) -> Response {
    let font = semibold(13.0);
    let color = if primary {
        palette.on_accent
    } else {
        palette.text
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let padding = Vec2::new(18.0, 8.0);
    let size = galley.size() + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let radius = rect.height() / 2.0;
        if primary {
            let fill = if hovered {
                palette.accent_hover
            } else {
                palette.accent
            };
            ui.painter().rect_filled(rect, radius, fill);
        } else {
            let stroke_color = if hovered { palette.text } else { palette.dim };
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, stroke_color),
                egui::StrokeKind::Inside,
            );
        }
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    focus_ring(ui, &response);
    response
}

/// Asks for the next frame `interval` from now, adding back egui's one
/// predicted frame so animations meant to run slower than the display do.
pub fn repaint_after(ctx: &egui::Context, interval: std::time::Duration) {
    let predicted = ctx.input(|input| input.predicted_dt);
    ctx.request_repaint_after(interval + std::time::Duration::from_secs_f32(predicted));
}

/// Eases a number toward `target` over `duration_ms` with egui's own
/// easing (the shared glide every layout transition uses: the sidebar
/// collapse, the label fades, the seek strip's growth).
pub fn glide(ctx: &egui::Context, id: egui::Id, target: f32, duration_ms: f32) -> f32 {
    ctx.animate_value_with_time(id, target, duration_ms / 1000.0)
}

/// Eases 0.0..=1.0 toward a boolean state (visible or not). Menus and
/// labels multiply their colors by the answer for the fade.
pub fn fade(ctx: &egui::Context, id: egui::Id, visible: bool, duration_ms: f32) -> f32 {
    ctx.animate_bool_with_time(id, visible, duration_ms / 1000.0)
}

/// An animated busy indicator paced independently of the graphics driver.
pub fn spinner(ui: &mut egui::Ui, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
        let radius = size / 2.0 - 2.0;
        let start = ui.input(|input| input.time) * std::f64::consts::TAU * 1.2;
        let sweep = 250_f64.to_radians();
        let points = (0..20)
            .map(|index| {
                let angle = start + sweep * f64::from(index) / 19.0;
                let (sin, cos) = angle.sin_cos();
                rect.center() + radius * egui::vec2(cos as f32, sin as f32)
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(2.0, color)));
    }
    response
}

/// Truncated single-line text in a given font and colour.
pub fn text(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text.into()).font(font).color(color))
            .truncate()
            .selectable(false),
    )
}

/// Single-line text that acts like a link: underlines on hover, clickable.
pub fn link(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: egui::FontId,
    color: Color32,
) -> Response {
    let text = text.into();
    let response = ui.add(
        egui::Label::new(egui::RichText::new(text.clone()).font(font).color(color))
            .truncate()
            .selectable(false)
            .sense(Sense::click()),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, ui.is_enabled(), &text));
    focus_ring(ui, &response);
    if response.hovered() {
        let rect = response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn section_title(ui: &mut egui::Ui, palette: &Palette, label: &str) -> Response {
    text(ui, label, semibold(TOKENS.type_.size_section), palette.text)
}

pub fn subtle(ui: &mut egui::Ui, palette: &Palette, label: &str) -> Response {
    text(ui, label, regular(13.0), palette.secondary)
}

/// Mixes `tint` over `base` by `amount`, fully opaque.
pub fn blend(base: Color32, tint: Color32, amount: f32) -> Color32 {
    let a = egui::Rgba::from(base);
    let b = egui::Rgba::from(tint);
    let mixed = a * (1.0 - amount) + b * amount;
    let mut color = Color32::from(mixed);
    color[3] = 255;
    color
}

/// The ambient tint the translucent side panels wash over themselves: the
/// live accent softened to the dark theme's tint lightness, as sRGB bytes.
pub fn ambient_tint_rgb(palette: &Palette) -> [u8; 3] {
    let [r, g, b, _] = palette.accent.to_srgba_unmultiplied();
    let [r, g, b, _] = palette.tint_from_art([r, g, b]).to_srgba_unmultiplied();
    [r, g, b]
}

/// One stop of the translucent ambient gradient: the ambient tint blended
/// over black at `tint_strength`, drawn at `alpha` translucency (straight
/// alpha; `Color32` premultiplies on construction). The backdrop beneath
/// shows through and supplies the rest of the colour.
pub fn ambient_gradient_stop(tint_rgb: [u8; 3], tint_strength: f32, alpha: u8) -> Color32 {
    let channel = |c: u8| ((f32::from(c) * tint_strength) + 0.5) as u8;
    Color32::from_rgba_unmultiplied(
        channel(tint_rgb[0]),
        channel(tint_rgb[1]),
        channel(tint_rgb[2]),
        alpha,
    )
}

/// Paints a vertical two-stop gradient over `rect` with a four-vertex
/// mesh: the top edge in `top`, the bottom in `bottom`, interpolated by
/// the renderer across the two triangles. A plain rect fill cannot
/// gradient; an untextured mesh samples the font atlas' white pixel, so
/// the vertex colours come through as-is (both `Color32`s may carry
/// alpha; interpolation and blending run in premultiplied space).
pub fn paint_vertical_gradient(ui: &egui::Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// [`paint_vertical_gradient`] clipped to a rounded rectangle: the mesh's
/// sampled columns follow the corner arcs, so the gradient interpolates
/// like the square version and no square corner pokes out (a rect fill
/// with `radius` cannot carry a gradient; a square mesh would spill past
/// the rounding). Used for the ambient glass surfaces over the backdrop.
pub fn paint_rounded_vertical_gradient(
    ui: &egui::Ui,
    rect: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
) {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let arc_steps = 8;
    // Sample columns: the two corner arcs (8 segments each keeps the chord
    // error under a pixel at token radii) plus one midpoint for the
    // straight span between them.
    let mut xs = Vec::new();
    for step in 0..=arc_steps {
        xs.push(rect.left() + radius * step as f32 / arc_steps as f32);
    }
    xs.push(rect.center().x);
    for step in 0..=arc_steps {
        xs.push(rect.right() - radius + radius * step as f32 / arc_steps as f32);
    }
    let mut mesh = egui::Mesh::default();
    let mut previous: Option<[u32; 2]> = None;
    for x in xs {
        let column = [mesh.vertices.len() as u32, mesh.vertices.len() as u32 + 1];
        mesh.colored_vertex(pos2(x, rounded_edge_y(x, rect, radius, true)), top);
        mesh.colored_vertex(pos2(x, rounded_edge_y(x, rect, radius, false)), bottom);
        if let Some(prev) = previous {
            mesh.add_triangle(prev[0], prev[1], column[0]);
            mesh.add_triangle(column[0], prev[1], column[1]);
        }
        previous = Some(column);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// The y of the rounded rectangle's top (`upper`) or bottom edge at `x`:
/// the straight edge away from the corners, the corner arc's y inside the
/// radius bands.
fn rounded_edge_y(x: f32, rect: Rect, radius: f32, upper: bool) -> f32 {
    let edge = if upper { rect.top() } else { rect.bottom() };
    let center_x_left = rect.left() + radius;
    let center_x_right = rect.right() - radius;
    let dx = if x < center_x_left {
        center_x_left - x
    } else if x > center_x_right {
        x - center_x_right
    } else {
        return edge;
    };
    let dx = dx.min(radius);
    let inner = (radius * radius - dx * dx).sqrt();
    if upper {
        edge + radius - inner
    } else {
        edge - radius + inner
    }
}

/// Applies the palette to egui's own widgets so dialogs, menus, and text
/// fields agree with the custom views.
pub fn apply(ctx: &egui::Context, palette: &Palette) {
    ctx.global_style_mut(|style| apply_to_style(style, palette));
}

fn apply_to_style(style: &mut egui::Style, palette: &Palette) {
    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = palette.panel;
    visuals.window_fill = palette.overlay;
    visuals.extreme_bg_color = palette.surface;
    visuals.faint_bg_color = palette.surface;
    visuals.code_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.secondary);
    visuals.hyperlink_color = palette.text;
    // The text-selection highlight (the search pill's inline completion):
    // the background carries the ambient accent wash, and the stroke is
    // NOT a border - egui recolors the selected glyphs with its color, so
    // it pins theme text (white) and the writing never tints with the
    // highlight (the round-4 verdict).
    visuals.selection.bg_fill = palette.selection_wash();
    visuals.selection.stroke = Stroke::new(1.0, palette.text);
    visuals.window_stroke = Stroke::new(1.0, palette.outline);
    visuals.window_corner_radius = CornerRadius::same((TOKENS.radius.card + 2) as u8);
    visuals.menu_corner_radius = CornerRadius::same(TOKENS.radius.card as u8);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: palette.shadow,
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: palette.shadow,
    };
    let corner = CornerRadius::same((TOKENS.radius.thumb + 2) as u8);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = corner;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.0, palette.text);
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.corner_radius = corner;
    visuals.widgets.noninteractive.bg_fill = palette.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.outline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    visuals.widgets.inactive.bg_fill = palette.surface;
    visuals.widgets.inactive.weak_bg_fill = palette.surface;
    visuals.widgets.hovered.bg_fill = palette.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.surface_hover;
    visuals.widgets.active.bg_fill = palette.surface_active;
    visuals.widgets.active.weak_bg_fill = palette.surface_active;
    visuals.widgets.open.bg_fill = palette.surface_hover;
    visuals.widgets.open.weak_bg_fill = palette.surface_hover;
    visuals.text_cursor.stroke = Stroke::new(2.0, palette.accent);
    visuals.striped = false;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    use egui::FontFamily::Monospace;
    use egui::{FontId, TextStyle};
    let sizes = &TOKENS.type_;
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(sizes.size_caption, egui::FontFamily::Proportional),
        ),
        (
            TextStyle::Body,
            FontId::new(sizes.size_body, egui::FontFamily::Proportional),
        ),
        (
            TextStyle::Button,
            FontId::new(sizes.size_body, egui::FontFamily::Proportional),
        ),
        (TextStyle::Heading, semibold(sizes.size_title)),
        (TextStyle::Monospace, FontId::new(13.0, Monospace)),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 28.0);
    style.spacing.menu_margin = egui::Margin::same(TOKENS.layout.menu_inset as i8);
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 8.0,
        floating_width: 6.0,
        floating_allocated_width: 0.0,
        handle_min_length: 28.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 2.0,
        dormant_background_opacity: 0.0,
        dormant_handle_opacity: 0.0,
        active_background_opacity: 0.0,
        active_handle_opacity: 0.55,
        interact_handle_opacity: 0.85,
        foreground_color: true,
        ..egui::style::ScrollStyle::floating()
    };
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.4;
    style.animation_time = animation_time();
    style.url_in_tooltip = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dark_theme_resolves_from_the_tokens() {
        let theme = Theme::dark();
        assert_eq!(theme.base, TOKENS.color.base);
        assert_eq!(theme.surface, TOKENS.color.surface);
        assert_eq!(theme.accent_fallback, TOKENS.color.accent_fallback);
    }

    /// Perceived-brightness sum of the sRGB channels.
    fn lum(c: Color32) -> u32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        u32::from(r) + u32::from(g) + u32::from(b)
    }

    #[test]
    fn the_chrome_surfaces_sit_darker_than_the_base() {
        let theme = Theme::dark();
        // Both bands must read darker than the window base over the
        // backdrop, and the sidebar lighter than the bar (art-tinted).
        assert!(lum(theme.sidebar) < lum(theme.base));
        assert!(lum(theme.bar_surface) < lum(theme.base));
        assert!(lum(theme.bar_surface) < lum(theme.sidebar));
    }

    #[test]
    fn the_light_theme_is_a_complete_reserved_instance() {
        let light = Theme::light();
        let dark = Theme::dark();
        assert!(lum(light.text) < lum(light.base), "ink on a bright base");
        assert!(lum(dark.text) > lum(dark.base), "ink on a dark base");
        // The palette resolves from either instance with the same accent
        // plumbing, so a later light mode only flips the instance.
        let palette = Palette::from_theme(&light, Color32::from_rgb(1, 2, 3));
        assert_eq!(palette.accent, Color32::from_rgb(1, 2, 3));
        assert_eq!(palette.window, light.base);
        assert_eq!(palette.sidebar, light.sidebar);
    }

    /// A gradient stop is the tint at its strength over translucent
    /// black: the alpha passes through, the colour scales down.
    #[test]
    fn the_ambient_gradient_stop_is_translucent_tint_over_black() {
        let stop = ambient_gradient_stop([200, 100, 0], 0.35, 140);
        assert_eq!(stop.a(), 140, "the alpha passes through");
        let [r, g, b, _] = stop.to_srgba_unmultiplied();
        // 35% of each channel, within the premultiply round trip.
        assert!((i16::from(r) - 70).abs() <= 1);
        assert!((i16::from(g) - 35).abs() <= 1);
        assert!(b <= 1);
        // The zero-tint stop is pure translucent black.
        let clear = ambient_gradient_stop([200, 100, 0], 0.0, 178);
        assert_eq!(clear.a(), 178);
        let [r, g, b, _] = clear.to_srgba_unmultiplied();
        assert!(r + g + b <= 2, "no tint left");
    }

    /// The rounded gradient's edge math: straight spans ride the rect's
    /// edges, and the corner arcs touch the rect exactly at the radius
    /// bands (so the mesh's silhouette is the rounded rect itself).
    #[test]
    fn the_rounded_gradient_edge_follows_the_arcs() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(360.0, 214.0));
        let radius = 12.0;
        // The straight span: full edge.
        assert_eq!(rounded_edge_y(180.0, rect, radius, true), rect.top());
        assert_eq!(rounded_edge_y(180.0, rect, radius, false), rect.bottom());
        // The corner's outermost point: a full radius down from the top.
        assert_eq!(rounded_edge_y(0.0, rect, radius, true), rect.top() + radius);
        assert_eq!(
            rounded_edge_y(0.0, rect, radius, false),
            rect.bottom() - radius
        );
        // The arc's midpoint at 45 degrees sits halfway down the radius.
        let mid_x = radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        let mid = rounded_edge_y(mid_x, rect, radius, true);
        assert!(
            (mid - (rect.top() + radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2))).abs() < 0.01,
            "mid = {mid}"
        );
        // The arc meets the straight span exactly at the radius band.
        assert_eq!(rounded_edge_y(radius, rect, radius, true), rect.top());
    }
}
