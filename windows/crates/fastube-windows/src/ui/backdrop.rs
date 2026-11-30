//! The whole-window blurred album backdrop (the M4.5 spec): per playing
//! track the cover is pre-blurred ONCE on arrival (downscale to 32 px,
//! one smoothing pass, tiny texture), uploaded, and upscaled at draw, so
//! the per-frame cost is one textured quad. A ~70% black overlay keeps
//! every surface readable. Track changes cross-fade over the tokens'
//! accent lerp (350 ms); cover-less tracks fall back to the flat base.

use std::time::Instant;

use egui::TextureHandle;

use crate::theme::Palette;
use crate::tokens::TOKENS;

/// The blur texture's side in pixels. Upscaled over the window with
/// linear filtering it reads as a heavy blur; bigger textures only cost
/// upload bandwidth, not per-frame work.
const BLUR_SIDE: u32 = 32;
/// How many pre-blurred textures stay cached (a handful of recent tracks).
const CACHE_BUDGET: usize = 8;
/// The dark overlay's strength (the spec's ~70% black).
const OVERLAY_ALPHA: u8 = 178;
/// The drift: a full pan swing takes this many seconds (the spec's
/// tens-of-pixels-over-40-60-s pace). Round 3 slowed the whole drift by
/// ~4 percent to the ytm-rs pace.
const DRIFT_SLOWDOWN: f64 = 1.04;
/// A full pan swing, base 50 s -> 52 s with the slowdown.
const PAN_PERIOD_SECS: f64 = 50.0 * DRIFT_SLOWDOWN;
/// The scale oscillation breathes on its own period, base 40 s -> 41.6 s.
const SCALE_PERIOD_SECS: f64 = 40.0 * DRIFT_SLOWDOWN;
/// The zoom amplitude: the sampled square shrinks up to 8% from the
/// full texture, and the freed margin is the pan's travel room.
const SCALE_AMPLITUDE: f32 = 0.08;

/// Blurs a cover into the small backdrop texture: RGB 8-bit -> 32 px
/// grayscale-free colour, one gaussian pass (the image crate's blur;
/// at 32 px a single pass already erases every detail). Cheap: runs once
/// per artwork arrival, never per frame.
pub fn blurred_small(rgba: &[u8], side_px: usize) -> egui::ColorImage {
    let img: Option<image::ImageBuffer<image::Rgba<u8>, Vec<u8>>> =
        image::ImageBuffer::from_raw(side_px as u32, side_px as u32, rgba.to_vec());
    let Some(img) = img else {
        // A malformed buffer must never take the frame down: fall back to
        // a one-pixel image (the flat overlay colour).
        return egui::ColorImage::new([1, 1], vec![egui::Color32::BLACK]);
    };
    let small = image::imageops::resize(
        &img,
        BLUR_SIDE,
        BLUR_SIDE,
        image::imageops::FilterType::Triangle,
    );
    let blurred = image::imageops::blur(&small, 1.6f32);
    let (width, height) = (blurred.width() as usize, blurred.height() as usize);
    let raw = blurred.into_raw();
    egui::ColorImage::from_rgba_unmultiplied([width, height], &raw)
}

#[derive(Default)]
pub struct Backdrop {
    /// Pre-blurred textures by video id, bounded.
    cache: std::collections::HashMap<String, TextureHandle>,
    order: Vec<String>,
    /// What is painted now, and what is fading in over it.
    shown: Option<(String, TextureHandle)>,
    incoming: Option<(String, TextureHandle, Instant)>,
}

impl Backdrop {
    /// Feeds a freshly arrived artwork: builds (or reuses) its blurred
    /// texture and starts the cross-fade when it belongs to another track
    /// than the one shown.
    pub fn set(&mut self, ctx: &egui::Context, video_id: &str, rgba224: &[u8]) {
        let cached = self.cache.get(video_id).cloned();
        let texture = match cached {
            Some(texture) => texture,
            None => {
                let image = blurred_small(rgba224, 224);
                // Plain linear sampling: the drift slides its uv window
                // INSIDE the texture (no edge crossings), so no repeat
                // wrap mode is needed - mirrored repeat is unsupported by
                // software adapters and panics the headless CI renderer.
                let texture = ctx.load_texture(
                    format!("backdrop-{video_id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.cache.insert(video_id.to_owned(), texture.clone());
                self.order.push(video_id.to_owned());
                while self.order.len() > CACHE_BUDGET {
                    let oldest = self.order.remove(0);
                    self.cache.remove(&oldest);
                }
                texture
            }
        };
        if self.shown.as_ref().is_some_and(|(id, _)| id == video_id) {
            return;
        }
        self.incoming = Some((video_id.to_owned(), texture, Instant::now()));
    }

    /// Paints the backdrop over `rect` (the whole window), behind
    /// everything: the blurred art upscaled and slowly drifting (a pan
    /// plus a gentle scale breath, driven by elapsed time), faded onto
    /// the previous track's, then the dark overlay. Without a backdrop
    /// the flat base colour fills the window instead.
    pub fn draw(&mut self, ui: &egui::Ui, palette: &Palette, rect: egui::Rect) {
        ui.painter().rect_filled(rect, 0.0, palette.content);
        let uv = drift_rect(ui);
        if let Some((_, texture)) = &self.shown {
            paint_texture(ui, texture, rect, egui::Color32::WHITE, uv);
        }
        if let Some((id, texture, started)) = self.incoming.take() {
            let t = (started.elapsed().as_secs_f32() / (TOKENS.motion.accent_lerp_ms / 1000.0))
                .clamp(0.0, 1.0);
            let alpha = (t * 255.0) as u8;
            paint_texture(
                ui,
                &texture,
                rect,
                egui::Color32::from_white_alpha(alpha),
                uv,
            );
            if t >= 1.0 {
                self.shown = Some((id, texture));
            } else {
                // The same (id, texture, started) triple: put the start
                // time back after the take.
                self.incoming = Some((id, texture, started));
                ui.ctx().request_repaint();
            }
        }
        ui.painter()
            .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(OVERLAY_ALPHA));
    }

    /// The id whose art is fully shown (the settled backdrop).
    pub fn shown_id(&self) -> Option<&str> {
        self.shown.as_ref().map(|(id, _)| id.as_str())
    }
}

fn paint_texture(
    ui: &egui::Ui,
    texture: &TextureHandle,
    rect: egui::Rect,
    tint: egui::Color32,
    uv: egui::Rect,
) {
    egui::Image::new(egui::load::SizedTexture::new(texture.id(), rect.size()))
        .uv(uv)
        .tint(tint)
        .paint_at(ui, rect);
}

/// The drifting uv window the backdrop samples through: the sampled
/// square breathes between the full texture and a slightly smaller one,
/// and the freed margin is exactly what the slow pan slides through -
/// so the window never crosses the texture's edges (no repeat wrap
/// needed; every adapter renders it). Both motions are sine-driven and
/// loop seamlessly.
fn drift_rect(ui: &egui::Ui) -> egui::Rect {
    let t = ui.input(|input| input.time);
    let tau = std::f64::consts::TAU;
    // The breath frees the margin the pan travels through: scale goes
    // 1.00 -> 0.92 -> 1.00 on its own period.
    let breath = 0.5 * (1.0 - (t * tau / SCALE_PERIOD_SECS).cos()) as f32;
    let scale = 1.0 - SCALE_AMPLITUDE * breath;
    let margin = 1.0 - scale;
    let phase_x = 0.5 * (1.0 + (t * tau / PAN_PERIOD_SECS).sin() as f32);
    let phase_y = 0.5 * (1.0 + (t * tau / (PAN_PERIOD_SECS * 1.4)).sin() as f32);
    let min = egui::pos2(margin * phase_x, margin * phase_y);
    egui::Rect::from_min_max(min, min + egui::vec2(scale, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blur output is a flat-ish colour image of the right size, and
    /// re-running it is deterministic.
    #[test]
    fn blurred_small_produces_a_32px_image() {
        let side = 224usize;
        let mut rgba = vec![0u8; side * side * 4];
        for y in 0..side {
            for x in 0..side {
                let i = (y * side + x) * 4;
                rgba[i] = ((x * 255) / side) as u8;
                rgba[i + 1] = 30;
                rgba[i + 2] = 90;
                rgba[i + 3] = 255;
            }
        }
        let image = blurred_small(&rgba, side);
        assert_eq!(image.size, [BLUR_SIDE as usize, BLUR_SIDE as usize]);
        let again = blurred_small(&rgba, side);
        assert_eq!(image.pixels, again.pixels, "deterministic");
    }
}
