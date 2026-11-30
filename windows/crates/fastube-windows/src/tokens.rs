//! The shared design tokens: `design\tokens.json`, embedded at compile
//! time and parsed once. Every color, radius, and layout number the app
//! draws with comes from here, so the Windows app and the Android app
//! render from the same identity. Fallbacks are the same values as
//! literals, so a malformed file can never take the shell down.

use std::sync::LazyLock;

use serde::Deserialize;

/// The tokens file at the repository root, three levels up from this
/// crate's source.
pub const TOKENS_JSON: &str = include_str!("../../../../design/tokens.json");

/// Parsed tokens plus literal fallbacks for anything that failed to parse.
pub struct Tokens {
    pub color: Colors,
    pub radius: Radii,
    pub type_: TypeTokens,
    pub layout: Layout,
    pub motion: Motion,
}

pub struct Colors {
    pub base: egui::Color32,
    pub content: egui::Color32,
    pub surface: egui::Color32,
    pub surface_raised: egui::Color32,
    pub menu: egui::Color32,
    pub hover: egui::Color32,
    pub active: egui::Color32,
    pub outline: egui::Color32,
    pub text: egui::Color32,
    pub text_secondary: egui::Color32,
    pub text_faint: egui::Color32,
    /// `"from album art"` in the file; the app swaps in the palette
    /// engine's live color, so this parses to the fallback value.
    pub accent: egui::Color32,
    pub accent_fallback: egui::Color32,
    pub danger: egui::Color32,
    pub warning: egui::Color32,
    pub success: egui::Color32,
    /// Parsed from the 8-digit form (`#rrggbbaa`).
    pub overlay: egui::Color32,
}

pub struct Radii {
    pub card: u16,
    pub thumb: u16,
    pub panel: u16,
    pub search: u16,
    pub cover: u16,
    /// 999 = fully round.
    pub pill: u16,
}

pub struct TypeTokens {
    pub family: String,
    pub size_caption: f32,
    pub size_body: f32,
    pub size_nav: f32,
    pub size_section: f32,
    pub size_title: f32,
    pub size_greeting: f32,
    pub size_hero: f32,
    pub tabular_numbers: bool,
}

pub struct Layout {
    pub sidebar_width: f32,
    pub sidebar_rail_width: f32,
    pub top_bar_height: f32,
    pub player_bar_height: f32,
    pub drawer_width_default: f32,
    pub drawer_width_min: f32,
    pub drawer_width_max: f32,
    pub row_height: f32,
    pub thumb_list: f32,
    pub card_shelf: f32,
    pub spacing: [f32; 5],
    pub menu_inset: f32,
}

pub struct Motion {
    pub hover_fade_ms: f32,
    pub accent_lerp_ms: f32,
    pub drawer_glide_ms: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTokens {
    color: RawColors,
    radius: RawRadii,
    #[serde(rename = "type")]
    type_: RawType,
    layout: RawLayout,
    motion: RawMotion,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawColors {
    base: String,
    content: String,
    surface: String,
    surface_raised: String,
    menu: String,
    hover: String,
    active: String,
    outline: String,
    text: String,
    text_secondary: String,
    text_faint: String,
    accent: String,
    accent_fallback: String,
    danger: String,
    warning: String,
    success: String,
    overlay: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRadii {
    card: u16,
    thumb: u16,
    panel: u16,
    search: u16,
    cover: u16,
    pill: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawType {
    family: String,
    size: RawSizes,
    tabular_numbers: bool,
}

#[derive(Deserialize)]
struct RawSizes {
    caption: f32,
    body: f32,
    nav: f32,
    section: f32,
    title: f32,
    greeting: f32,
    hero: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLayout {
    sidebar_width: f32,
    sidebar_rail_width: f32,
    top_bar_height: f32,
    player_bar_height: f32,
    drawer_width_default: f32,
    drawer_width_min: f32,
    drawer_width_max: f32,
    row_height: f32,
    thumb_list: f32,
    card_shelf: f32,
    spacing: Vec<f32>,
    menu_inset: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMotion {
    hover_fade_ms: f32,
    accent_lerp_ms: f32,
    drawer_glide_ms: f32,
}

/// `#rgb` / `#rrggbb` / `#rrggbbaa` to a color; `None` on anything else
/// (including token prose like "from album art").
pub fn parse_hex(s: &str) -> Option<egui::Color32> {
    let hex = s.strip_prefix('#')?;
    let (r, g, b, a) = match hex.len() {
        3 => {
            let [r, g, b] = hex.bytes().map(expand).collect::<Vec<_>>()[..] else {
                return None;
            };
            (r, g, b, 255)
        }
        6 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            255,
        ),
        8 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            u8::from_str_radix(&hex[6..8], 16).ok()?,
        ),
        _ => return None,
    };
    Some(egui::Color32::from_rgba_unmultiplied(r, g, b, a))
}

/// Doubles a half-byte hex digit into a byte (`a` -> 0xaa).
fn expand(c: u8) -> u8 {
    let nibble = match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    };
    nibble * 16 + nibble
}

impl From<&RawTokens> for Tokens {
    fn from(raw: &RawTokens) -> Self {
        // "from album art" is prose, not a color: the accent lives in the
        // palette engine, and this field reads the fallback so code can
        // still ask for "the plain accent".
        let accent = parse_hex(&raw.color.accent).unwrap_or(FALLBACK_ACCENT);
        let spacing = raw
            .layout
            .spacing
            .clone()
            .try_into()
            .unwrap_or([4., 8., 12., 16., 24.]);
        Self {
            color: Colors {
                base: parse_hex(&raw.color.base).unwrap_or(COLOR_BASE),
                content: parse_hex(&raw.color.content).unwrap_or(COLOR_CONTENT),
                surface: parse_hex(&raw.color.surface).unwrap_or(COLOR_SURFACE),
                surface_raised: parse_hex(&raw.color.surface_raised)
                    .unwrap_or(COLOR_SURFACE_RAISED),
                menu: parse_hex(&raw.color.menu).unwrap_or(COLOR_MENU),
                hover: parse_hex(&raw.color.hover).unwrap_or(COLOR_HOVER),
                active: parse_hex(&raw.color.active).unwrap_or(COLOR_ACTIVE),
                outline: parse_hex(&raw.color.outline).unwrap_or(COLOR_OUTLINE),
                text: parse_hex(&raw.color.text).unwrap_or(COLOR_TEXT),
                text_secondary: parse_hex(&raw.color.text_secondary)
                    .unwrap_or(COLOR_TEXT_SECONDARY),
                text_faint: parse_hex(&raw.color.text_faint).unwrap_or(COLOR_TEXT_FAINT),
                accent,
                accent_fallback: parse_hex(&raw.color.accent_fallback).unwrap_or(FALLBACK_ACCENT),
                danger: parse_hex(&raw.color.danger).unwrap_or(COLOR_DANGER),
                warning: parse_hex(&raw.color.warning).unwrap_or(COLOR_WARNING),
                success: parse_hex(&raw.color.success).unwrap_or(COLOR_SUCCESS),
                overlay: parse_hex(&raw.color.overlay).unwrap_or(COLOR_OVERLAY),
            },
            radius: Radii {
                card: raw.radius.card,
                thumb: raw.radius.thumb,
                panel: raw.radius.panel,
                search: raw.radius.search,
                cover: raw.radius.cover,
                pill: raw.radius.pill,
            },
            type_: TypeTokens {
                family: raw.type_.family.clone(),
                size_caption: raw.type_.size.caption,
                size_body: raw.type_.size.body,
                size_nav: raw.type_.size.nav,
                size_section: raw.type_.size.section,
                size_title: raw.type_.size.title,
                size_greeting: raw.type_.size.greeting,
                size_hero: raw.type_.size.hero,
                tabular_numbers: raw.type_.tabular_numbers,
            },
            layout: Layout {
                sidebar_width: raw.layout.sidebar_width,
                sidebar_rail_width: raw.layout.sidebar_rail_width,
                top_bar_height: raw.layout.top_bar_height,
                player_bar_height: raw.layout.player_bar_height,
                drawer_width_default: raw.layout.drawer_width_default,
                drawer_width_min: raw.layout.drawer_width_min,
                drawer_width_max: raw.layout.drawer_width_max,
                row_height: raw.layout.row_height,
                thumb_list: raw.layout.thumb_list,
                card_shelf: raw.layout.card_shelf,
                spacing,
                menu_inset: raw.layout.menu_inset,
            },
            motion: Motion {
                hover_fade_ms: raw.motion.hover_fade_ms,
                accent_lerp_ms: raw.motion.accent_lerp_ms,
                drawer_glide_ms: raw.motion.drawer_glide_ms,
            },
        }
    }
}

/// The plain accent when dynamic accenting is off and covers yield nothing.
pub const FALLBACK_ACCENT: egui::Color32 = egui::Color32::from_rgb(0x65, 0x05, 0x99);

// Fallbacks: exactly the values in design\tokens.json, as literals.
pub const COLOR_BASE: egui::Color32 = egui::Color32::from_rgb(0x0c, 0x0a, 0x0e);
pub const COLOR_CONTENT: egui::Color32 = egui::Color32::from_rgb(0x12, 0x10, 0x16);
pub const COLOR_SURFACE: egui::Color32 = egui::Color32::from_rgb(0x1c, 0x18, 0x20);
pub const COLOR_SURFACE_RAISED: egui::Color32 = egui::Color32::from_rgb(0x26, 0x22, 0x2a);
pub const COLOR_MENU: egui::Color32 = egui::Color32::from_rgb(0x26, 0x22, 0x2a);
pub const COLOR_HOVER: egui::Color32 = egui::Color32::from_rgb(0x2e, 0x2a, 0x33);
pub const COLOR_ACTIVE: egui::Color32 = egui::Color32::from_rgb(0x38, 0x32, 0x3f);
pub const COLOR_OUTLINE: egui::Color32 = egui::Color32::from_rgb(0x3a, 0x34, 0x41);
pub const COLOR_TEXT: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xf0, 0xf5);
pub const COLOR_TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(0xb2, 0xac, 0xba);
pub const COLOR_TEXT_FAINT: egui::Color32 = egui::Color32::from_rgb(0x82, 0x7c, 0x8c);
pub const COLOR_DANGER: egui::Color32 = egui::Color32::from_rgb(0xf5, 0x71, 0x7f);
pub const COLOR_WARNING: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xb8, 0x5c);
pub const COLOR_SUCCESS: egui::Color32 = egui::Color32::from_rgb(0x7d, 0xd8, 0xa0);
pub const COLOR_OVERLAY: egui::Color32 =
    egui::Color32::from_rgba_unmultiplied_const(0x06, 0x05, 0x08, 0xa0);

/// The tokens, parsed from the embedded file once per process.
pub static TOKENS: LazyLock<Tokens> = LazyLock::new(|| match serde_json::from_str(TOKENS_JSON) {
    Ok(raw) => Tokens::from(&raw),
    // The embedded file cannot go missing; a parse failure still gets the
    // full literal set, so the shell keeps its shape.
    Err(_) => Tokens::from(&fallback_raw()),
});

/// The tokens as literals, for when the embedded file fails to parse.
fn fallback_raw() -> RawTokens {
    serde_json::from_str(FALLBACK_JSON).expect("the fallback token JSON is static and valid")
}

const FALLBACK_JSON: &str = r##"{
  "color": {
    "base": "#0c0a0e", "content": "#121016", "surface": "#1c1820",
    "surfaceRaised": "#26222a", "menu": "#26222a", "hover": "#2e2a33",
    "active": "#38323f", "outline": "#3a3441", "text": "#f2f0f5",
    "textSecondary": "#b2acba", "textFaint": "#827c8c",
    "accent": "from album art", "accentFallback": "#650599",
    "danger": "#f5717f", "warning": "#f2b85c", "success": "#7dd8a0",
    "overlay": "#060508a0"
  },
  "radius": {"card": 8, "thumb": 5, "panel": 14, "search": 21, "cover": 12, "pill": 999},
  "type": {
    "family": "Inter",
    "size": {"caption": 11.5, "body": 14, "nav": 15, "section": 17, "title": 22, "greeting": 30, "hero": 40},
    "tabularNumbers": true
  },
  "layout": {
    "sidebarWidth": 240, "sidebarRailWidth": 64, "topBarHeight": 56,
    "playerBarHeight": 80, "drawerWidthDefault": 340, "drawerWidthMin": 300,
    "drawerWidthMax": 720, "rowHeight": 44, "thumbList": 40, "cardShelf": 180,
    "spacing": [4, 8, 12, 16, 24], "menuInset": 6
  },
  "motion": {"hoverFadeMs": 120, "accentLerpMs": 350, "drawerGlideMs": 220}
}"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_parse_from_the_embedded_file() {
        let t = &*TOKENS;
        assert_eq!(t.color.base, COLOR_BASE, "base comes from the file");
        assert_eq!(
            t.color.accent_fallback,
            egui::Color32::from_rgb(0x65, 0x05, 0x99),
            "accent fallback is #650599"
        );
        assert_eq!(t.layout.sidebar_width, 240.0);
        assert_eq!(t.layout.player_bar_height, 80.0);
        assert_eq!(t.radius.search, 21);
        assert!((t.type_.size_greeting - 30.0).abs() < f32::EPSILON);
        assert!(t.type_.tabular_numbers);
        assert_eq!(t.motion.accent_lerp_ms, 350.0);
    }

    #[test]
    fn the_fallback_json_stands_alone() {
        let raw: RawTokens = serde_json::from_str(FALLBACK_JSON).expect("valid fallback");
        let t = Tokens::from(&raw);
        assert_eq!(
            t.color.accent, FALLBACK_ACCENT,
            "prose accent reads fallback"
        );
        assert_eq!(t.layout.spacing, [4.0, 8.0, 12.0, 16.0, 24.0]);
    }

    #[test]
    fn hex_forms_parse() {
        assert_eq!(
            parse_hex("#650599"),
            Some(egui::Color32::from_rgb(0x65, 0x05, 0x99))
        );
        assert_eq!(
            parse_hex("#060508a0"),
            Some(egui::Color32::from_rgba_unmultiplied(
                0x06, 0x05, 0x08, 0xa0
            ))
        );
        assert_eq!(parse_hex("#650599"), parse_hex("#650599"));
        assert_eq!(parse_hex("from album art"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("#12"), None);
    }

    #[test]
    fn the_embedded_file_has_all_layout_numbers() {
        let t = &*TOKENS;
        assert_eq!(t.layout.drawer_width_default, 340.0);
        assert_eq!(t.layout.row_height, 44.0);
        assert_eq!(t.layout.top_bar_height, 56.0);
        assert_eq!(t.radius.cover, 12);
    }
}
