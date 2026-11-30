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

/// Fallback accent when a cover yields nothing usable: the tokens' deep
/// purple (the user's default, decided 2026-11-24).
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

/// The accent for a decoded cover: its leading palette colour, or the
/// fallback when the cover shows no hue at all (garbage, empty, or a fully
/// grey/black cover - alpha-less decode turns transparent pixels black).
pub fn dominant_accent(img: &image::DynamicImage) -> Color32 {
    palette_of(img)
        .first()
        .copied()
        .filter(|colour| has_hue(*colour))
        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
        .unwrap_or(FALLBACK_ACCENT)
}

/// Whether `rgb` shows a hue rather than a grey: saturated enough, and light
/// enough that its hue shows.
pub fn has_hue([r, g, b]: [u8; 3]) -> bool {
    let (max, min) = (r.max(g).max(b) as f32, r.min(g).min(b) as f32);
    max >= 48.0 && (max - min) / max >= 0.2
}

/// The palette of an already decoded cover, accent first.
pub fn palette_of(decoded: &image::DynamicImage) -> Vec<[u8; 3]> {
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
}
