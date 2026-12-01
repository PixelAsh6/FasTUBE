//! Regenerates the app icon from the brand SVG: `assets/icon/icon.svg` rendered as
//! `assets/icon/icon.png`, a multi-size `assets/icon/icon.ico`, and the square badge
//! (`assets/badge/classic.png`) with its corners filled from the logo's dark stop.
//! Run: `cargo run --example gen_icon` (resvg is a dev dependency for this).

use anyhow::Context as _;
use image::{Rgba, RgbaImage, imageops::FilterType};

/// One big render, Lanczos down per size (the magick recipe: -density 384 + resize).
const MASTER: u32 = 1024;
/// The sizes the .ico carries.
const ICO_SIZES: [u32; 8] = [256, 64, 48, 40, 32, 24, 20, 16];
/// The radial gradient's darkest stop: what the badge's corners fill with, so a badge
/// cut to a circle has no see-through notches.
const BADGE_FILL: [u8; 3] = [0x2E, 0x10, 0x65];

fn main() -> anyhow::Result<()> {
    let svg = std::fs::read("assets/icon/icon.svg")?;
    let master = render(&svg, MASTER)?;
    let img = image::imageops::resize(&master, 256, 256, FilterType::Lanczos3);
    img.save("assets/icon/icon.png")?;

    // The .ico: one PNG blob per size, in an ICO container (Vista+ reads PNG entries).
    let sizes = ICO_SIZES.to_vec();
    let mut blobs = Vec::new();
    for s in &sizes {
        let scaled = image::imageops::resize(&master, *s, *s, FilterType::Lanczos3);
        let mut png = std::io::Cursor::new(Vec::new());
        scaled.write_to(&mut png, image::ImageFormat::Png)?;
        blobs.push(png.into_inner());
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (s, blob) in sizes.iter().zip(&blobs) {
        let byte = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.extend_from_slice(&byte.to_le_bytes());
        ico.extend_from_slice(&byte.to_le_bytes());
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += blob.len();
    }
    for blob in &blobs {
        ico.extend_from_slice(blob);
    }
    std::fs::write("assets/icon/icon.ico", ico)?;

    // The badge: the same square, corners filled from the gradient's dark stop. The
    // YT Music variant (upstream's) gets its badge from its own SVG, same way.
    let mut badge = image::imageops::resize(&master, 128, 128, FilterType::Lanczos3);
    flatten_transparent(&mut badge);
    badge.save("assets/badge/classic.png")?;
    let official = std::fs::read("assets/icon/variants/official.svg")?;
    let mut badge = render(&official, 128)?;
    flatten_transparent(&mut badge);
    badge.save("assets/badge/official.png")?;
    println!(
        "wrote assets/icon/icon.png, assets/icon/icon.ico ({} sizes) and the classic + official badges",
        sizes.len()
    );
    Ok(())
}

/// The SVG, rendered opaque onto transparency at `size`.
fn render(svg: &[u8], size: u32) -> anyhow::Result<RgbaImage> {
    let tree = resvg::usvg::Tree::from_data(svg, &Default::default())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).context("a pixmap of that size")?;
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut out = RgbaImage::new(size, size);
    for (i, px) in pixmap.pixels().iter().enumerate() {
        out.put_pixel(
            (i % size as usize) as u32,
            (i / size as usize) as u32,
            Rgba([px.red(), px.green(), px.blue(), px.alpha()]),
        );
    }
    Ok(out)
}

/// Transparent pixels take the nearest opaque pixel's colour: the badge reads as one
/// filled square when it's cut to a circle.
fn flatten_transparent(img: &mut RgbaImage) {
    let (w, h) = (img.width(), img.height());
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] == 0 {
                let src = nearest_opaque(img, x, y).unwrap_or(Rgba([
                    BADGE_FILL[0],
                    BADGE_FILL[1],
                    BADGE_FILL[2],
                    255,
                ]));
                img.put_pixel(x, y, src);
            }
        }
    }
}

/// The nearest pixel with alpha, scanning outward in rings.
fn nearest_opaque(img: &RgbaImage, x: u32, y: u32) -> Option<Rgba<u8>> {
    let (w, h) = (img.width(), img.height());
    for r in 1u32..=(w.max(h) + 1) {
        let ri = r as i32;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if dx.abs() != ri && dy.abs() != ri {
                    continue;
                }
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let p = *img.get_pixel(nx as u32, ny as u32);
                if p.0[3] != 0 {
                    return Some(p);
                }
            }
        }
    }
    None
}
