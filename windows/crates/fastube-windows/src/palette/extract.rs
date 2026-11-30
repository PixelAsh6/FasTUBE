//! Album-art colour extraction: hue-bucketed vivid-midtone palette.
//!
//! Port of Spotifast `src/images.rs` `art_palette` (MIT, Copyright (c) 2026
//! Carmine Paolino): pixels land in nearby-colour buckets weighted toward
//! vivid mid-tones so black borders and white text lose, then the heaviest
//! distinct hues become the palette, at most four colours.

use std::collections::HashMap;

use egui::Color32;

/// The most colours [`art_palette`] reads from one cover.
const PALETTE_COLOURS: usize = 4;
/// The share of a cover a colour must hold, by the weight that favours vivid
/// mid-tones, to join its palette, so a few stray pixels colour nothing.
const PALETTE_SHARE: f32 = 0.06;
/// How far round the colour wheel two palette colours must be apart, as a
/// fraction of a turn.
const PALETTE_HUE_GAP: f32 = 1.0 / 12.0;

/// Fallback accent when a cover yields nothing at all (no palette): the
/// tokens' deep purple (the user's default, decided 2026-11-24). A
/// greyscale cover never lands here - it takes the neutral dim accent.
pub const FALLBACK_ACCENT: Color32 = Color32::from_rgb(0x65, 0x05, 0x99);

/// The colours that represent an album cover, at most four. The first is the
/// cover's accent: the most common saturated hue, with its lightness already
/// readable on a dark surface. Empty when the bytes are not an image.
pub fn art_palette(bytes: &[u8]) -> Vec<[u8; 3]> {
    match image::load_from_memory(bytes) {
        Ok(decoded) => palette_of(&decoded),
        Err(_) => Vec::new(),
    }
}

/// The accent for a decoded cover: its leading palette colour, the
/// neutral dim accent when that colour is greyscale, or - only when the
/// extraction produced NOTHING at all (garbage, empty) - the brand
/// fallback. A low-saturation palette (a B/W cover) still yields real
/// colours: the user's "Bad" play must not throw the whole UI onto the
/// purple.
pub fn dominant_accent(img: &image::DynamicImage) -> Color32 {
    match palette_of(img).first().copied() {
        Some(colour) if has_hue(colour) => Color32::from_rgb(colour[0], colour[1], colour[2]),
        Some(colour) => neutral_dim_accent(colour),
        None => FALLBACK_ACCENT,
    }
}

/// Whether `rgb` shows a hue rather than a grey: saturated enough, and light
/// enough that its hue shows. This module's own bar - saturation at least
/// 0.2 (the same `HUE_SATURATION` the WCAG clamp holds) and a minimum
/// brightness - is also the threshold for the neutral-accent path.
pub fn has_hue([r, g, b]: [u8; 3]) -> bool {
    let (max, min) = (r.max(g).max(b) as f32, r.min(g).min(b) as f32);
    max >= 48.0 && (max - min) / max >= 0.2
}

/// The neutral accent for a greyscale palette: the cover's own grey lifted
/// toward white into a warm silver with barely a touch of darkening, so
/// the neutral stays bright like every other accent (the round-4 verdict:
/// still no hue, but a bit brighter). Desaturated by construction (the
/// warmth stays far below `has_hue`'s 0.2 bar), so greyscale art keeps
/// the UI neutral instead of purple.
pub fn neutral_dim_accent(grey: [u8; 3]) -> Color32 {
    let base = Color32::from_rgb(grey[0], grey[1], grey[2]);
    let silver = base.lerp_to_gamma(Color32::WHITE, 0.45);
    let lit = silver.lerp_to_gamma(Color32::BLACK, 0.12);
    // A touch of warmth so the neutral never reads as cold blue-grey.
    Color32::from_rgb(
        lit.r().saturating_add(5),
        lit.g().saturating_add(1),
        lit.b().saturating_sub(4),
    )
}

/// The palette of an already decoded cover, accent first.
pub fn palette_of(decoded: &image::DynamicImage) -> Vec<[u8; 3]> {
    // A zero-sized image is no art at all: the resize would degenerate to
    // a one-pixel black sample, which must not ride the neutral path.
    if decoded.width() == 0 || decoded.height() == 0 {
        return Vec::new();
    }
    let Some(buckets) = buckets_of(decoded.thumbnail(48, 48).to_rgb8()) else {
        return Vec::new();
    };
    let total = buckets.iter().map(|(weight, _)| weight).sum::<u64>() as f32;
    // Each bucket joins the first group whose colour it cannot be told from,
    // so a hue spread over many nearby buckets is weighed as one.
    let mut groups: Vec<(u64, [u8; 3])> = Vec::new();
    for (weight, colour) in buckets {
        match groups
            .iter_mut()
            .find(|(_, group)| !distinct_colours(*group, colour))
        {
            Some(group) => group.0 += weight,
            None => groups.push((weight, colour)),
        }
    }
    // The accent leads whatever its group weighs: it is the colour the
    // interface is tinted with.
    groups[1..].sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
    let accent = groups[0].1;
    std::iter::once(accent)
        .chain(
            groups[1..]
                .iter()
                .filter(|(weight, _)| *weight as f32 >= total * PALETTE_SHARE)
                .map(|(_, colour)| *colour),
        )
        .take(PALETTE_COLOURS)
        .collect()
}

/// Whether a palette can tell two colours apart: two hues far enough round
/// the colour wheel, or a hue and a grey. Two greys are one colour.
fn distinct_colours(a: [u8; 3], b: [u8; 3]) -> bool {
    match (has_hue(a), has_hue(b)) {
        (true, true) => {
            let turn = (hue(a) - hue(b)).abs();
            turn.min(1.0 - turn) >= PALETTE_HUE_GAP
        }
        (false, false) => false,
        _ => true,
    }
}

/// `rgb`'s place on the colour wheel, as a fraction of a turn from red.
fn hue(rgb: [u8; 3]) -> f32 {
    egui::ecolor::Hsva::from_srgb(rgb).h
}

/// A cover's colours, heaviest first: its pixels in buckets of nearby
/// colours, each weighed toward vivid mid-tones, with the bucket's average
/// colour. `None` when the image has no pixels.
fn buckets_of(small: image::RgbImage) -> Option<Vec<(u64, [u8; 3])>> {
    let mut buckets: HashMap<(u8, u8, u8), (u64, [u64; 3])> = HashMap::new();
    for pixel in small.pixels() {
        let [r, g, b] = pixel.0;
        let (max, min) = (r.max(g).max(b) as f32, r.min(g).min(b) as f32);
        let saturation = if max == 0.0 { 0.0 } else { (max - min) / max };
        let lightness = (max + min) / 510.0;
        // Weight toward vivid mid-tones so black borders and white text lose.
        let weight = (1.0 + saturation * 6.0) * (1.0 - (lightness - 0.5).abs() * 1.4).max(0.05);
        let weight = (weight * 100.0) as u64;
        let key = (r >> 4, g >> 4, b >> 4);
        let bucket = buckets.entry(key).or_insert((0, [0, 0, 0]));
        bucket.0 += weight;
        bucket.1[0] += r as u64 * weight;
        bucket.1[1] += g as u64 * weight;
        bucket.1[2] += b as u64 * weight;
    }
    let mut buckets: Vec<_> = buckets
        .into_iter()
        .filter(|(_, (weight, _))| *weight > 0)
        .collect();
    // The key settles ties, so a cover always gives the same colours.
    buckets.sort_by(|(a_key, (a, _)), (b_key, (b, _))| b.cmp(a).then(a_key.cmp(b_key)));
    let buckets: Vec<_> = buckets
        .into_iter()
        .map(|(_, (weight, sum))| (weight, sum.map(|channel| (channel / weight) as u8)))
        .collect();
    (!buckets.is_empty()).then_some(buckets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_bytes_give_empty_palette() {
        assert!(art_palette(b"not an image").is_empty());
    }

    #[test]
    fn solid_red_cover_gives_red_accent() {
        let img = image::DynamicImage::new_rgb8(32, 32);
        let mut red = img.to_rgba8();
        for px in red.pixels_mut() {
            *px = image::Rgba([200, 30, 20, 255]);
        }
        let accent = dominant_accent(&image::DynamicImage::ImageRgba8(red));
        assert!(has_hue([accent.r(), accent.g(), accent.b()]));
        assert!(
            accent.r() > accent.b() * 2,
            "accent should stay red-dominant"
        );
    }

    #[test]
    fn empty_cover_falls_back() {
        let img = image::DynamicImage::new_rgba8(0, 0);
        assert_eq!(dominant_accent(&img), FALLBACK_ACCENT);
    }

    /// A greyscale cover keeps the accent neutral: never the purple
    /// fallback, still no real hue, warmed slightly toward silver.
    #[test]
    fn greyscale_cover_takes_the_neutral_accent() {
        let img = image::DynamicImage::new_rgb8(32, 32);
        let mut grey = img.to_rgba8();
        for px in grey.pixels_mut() {
            *px = image::Rgba([128, 128, 128, 255]);
        }
        let accent = dominant_accent(&image::DynamicImage::ImageRgba8(grey));
        assert_ne!(accent, FALLBACK_ACCENT, "grey must not jump to purple");
        assert!(!has_hue([accent.r(), accent.g(), accent.b()]));
        let [r, _, b, _] = accent.to_srgba_unmultiplied();
        assert!(r > b, "the warmth leans red over blue");
        assert!(i16::from(r) - i16::from(b) <= 12, "still neutral");
    }

    /// The neutral accent derives from the cover's own grey: a darker
    /// cover gives a dimmer accent than a lighter one.
    #[test]
    fn the_neutral_accent_follows_the_grey() {
        let bright = |c: Color32| u16::from(c.r()) + u16::from(c.g()) + u16::from(c.b());
        let light = neutral_dim_accent([180, 180, 180]);
        let dark = neutral_dim_accent([30, 30, 30]);
        assert!(bright(light) > bright(dark));
    }

    /// Only a palette with no colours at all reaches the purple: a
    /// near-black cover (transparent pixels decode black) still goes
    /// neutral.
    #[test]
    fn black_cover_takes_the_neutral_accent_too() {
        let img = image::DynamicImage::new_rgb8(32, 32);
        let mut black = img.to_rgba8();
        for px in black.pixels_mut() {
            *px = image::Rgba([8, 8, 8, 255]);
        }
        let accent = dominant_accent(&image::DynamicImage::ImageRgba8(black));
        assert_ne!(accent, FALLBACK_ACCENT);
    }
}
