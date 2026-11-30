//! Contrast-safe colour transforms for the dynamic accent.

use egui::Color32;

/// The lightness band a usable dark-UI accent sits in (HSV value).
const VIBRANT_VALUE: (f32, f32) = (0.42, 0.62);
/// The band a LIVE interface accent sits in (HSV value): brighter than the
/// vivid band, so a dark cover still drives readable chrome (the round-4
/// verdict: the accent keeps the art's hue, a bit brighter).
const LIVE_ACCENT_VALUE: (f32, f32) = (0.52, 0.72);
/// Below this saturation a colour reads as grey, not as a hue.
const HUE_SATURATION: f32 = 0.2;

/// rgb (0..1) to hue/saturation/value.
pub fn rgb_to_hsv(rgb: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let saturation = if max <= 0.0 { 0.0 } else { delta / max };
    let hue = if delta <= 0.0 {
        0.0
    } else if (r >= max) && (r >= g) && (r >= b) {
        let h = (g - b) / delta;
        if h < 0.0 { h + 6.0 } else { h }
    } else if g >= max {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } / 6.0;
    (hue, saturation, max)
}

/// hue/saturation/value to rgb (0..1).
pub fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> [f32; 3] {
    let h = (hue - hue.floor()) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * f);
    let t = value * (1.0 - saturation * (1.0 - f));
    match i as i32 % 6 {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    }
}

fn to_rgb01(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(|c| f32::from(c) / 255.0)
}

fn from_rgb01(rgb: [f32; 3]) -> Color32 {
    let [r, g, b] = rgb.map(|c| ((c.clamp(0.0, 1.0)) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// The vivid accent a cover colour yields for a dark UI: `None` when the
/// colour carries no hue (greys, near-black, near-white), otherwise the hue
/// kept with its lightness pulled into a readable band.
pub fn vibrant(rgb: [u8; 3]) -> Option<Color32> {
    let (h, s, v) = rgb_to_hsv(to_rgb01(Color32::from_rgb(rgb[0], rgb[1], rgb[2])));
    if s < HUE_SATURATION {
        return None;
    }
    Some(from_rgb01(hsv_to_rgb(
        h,
        s.max(0.35),
        v.clamp(VIBRANT_VALUE.0, VIBRANT_VALUE.1),
    )))
}

/// A harmonic supporting colour: same hue, calmer, for secondary fills.
pub fn muted(rgb: [u8; 3]) -> Option<Color32> {
    let (h, s, _) = rgb_to_hsv(to_rgb01(Color32::from_rgb(rgb[0], rgb[1], rgb[2])));
    if s < HUE_SATURATION {
        return None;
    }
    Some(from_rgb01(hsv_to_rgb(h, (s * 0.6).max(0.25), 0.50)))
}

/// The live accent a playing cover's colour yields for the interface: the
/// hue and saturation kept, the lightness lifted into [`LIVE_ACCENT_VALUE`]
/// so a dark cover does not dim everything it tints. `None` when the
/// colour carries no hue (greys keep their neutral path).
pub fn bright_accent(rgb: [u8; 3]) -> Option<Color32> {
    let (h, s, v) = rgb_to_hsv(to_rgb01(Color32::from_rgb(rgb[0], rgb[1], rgb[2])));
    if s < HUE_SATURATION {
        return None;
    }
    Some(from_rgb01(hsv_to_rgb(
        h,
        s.max(0.35),
        v.clamp(LIVE_ACCENT_VALUE.0, LIVE_ACCENT_VALUE.1),
    )))
}

/// Whether text over `accent` should be dark (the mockup's `on-accent`
/// convention: saturated accents take near-black ink) or near-white.
pub fn on_accent(accent: Color32) -> Color32 {
    let [r, g, b] = to_rgb01(accent);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    if lightness > 0.55 {
        Color32::from_rgb(0x0a, 0x08, 0x08)
    } else {
        Color32::from_rgb(0xff, 0xf7, 0xf7)
    }
}

/// Blend `a` toward `b` by `t` in sRGB space.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let a = to_rgb01(a);
    let b = to_rgb01(b);
    from_rgb01(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greys_yield_no_vibrant() {
        assert!(vibrant([128, 128, 128]).is_none());
        assert!(vibrant([10, 10, 12]).is_none());
        assert!(vibrant([245, 244, 246]).is_none());
    }

    #[test]
    fn vivid_colours_keep_their_hue_in_the_band() {
        let red = vibrant([200, 30, 20]).expect("red is vivid");
        let (_, s, v) = rgb_to_hsv(to_rgb01(red));
        assert!(s >= 0.35);
        assert!((VIBRANT_VALUE.0..=VIBRANT_VALUE.1).contains(&v));
        // Still red-dominant.
        assert!(red.r() > red.b() * 2);
    }

    #[test]
    fn dark_colours_are_lifted_into_the_band() {
        let dark = vibrant([60, 8, 8]).expect("dark red has a hue");
        let (_, _, v) = rgb_to_hsv(to_rgb01(dark));
        // u8 quantization loses a hair at the band edge.
        assert!(v >= VIBRANT_VALUE.0 - 0.005, "v = {v}");
    }

    /// The live accent lifts dark covers into the brighter band, keeps
    /// their hue, and leaves greys to the neutral path.
    #[test]
    fn the_live_accent_lifts_dark_covers_and_keeps_the_hue() {
        let lifted = bright_accent([40, 10, 60]).expect("a dark purple has a hue");
        let (_, s, v) = rgb_to_hsv(to_rgb01(lifted));
        assert!(
            (LIVE_ACCENT_VALUE.0..=LIVE_ACCENT_VALUE.1).contains(&v),
            "v = {v}"
        );
        assert!(s >= 0.35);
        assert!(lifted.b() > lifted.g(), "still purple-leaning, not grey");
        assert!(
            bright_accent([128, 128, 128]).is_none(),
            "greys stay neutral"
        );
    }

    #[test]
    fn on_accent_follows_lightness() {
        let light_accent = Color32::from_rgb(255, 78, 67); // HSL lightness ~0.63
        assert_eq!(on_accent(light_accent).r(), 0x0a);
        let deep = Color32::from_rgb(120, 10, 10);
        assert!(on_accent(deep).r() > 200, "dark accent takes light ink");
    }
}
