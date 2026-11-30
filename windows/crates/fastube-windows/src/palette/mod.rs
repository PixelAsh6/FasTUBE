//! Dynamic album-art palette engine.
//!
//! Artwork -> extracted palette -> contrast-clamped accent -> a smooth
//! lerp (the tokens' 350 ms) the whole UI reads. Repaints are requested
//! only while a transition is in flight, so idle cost stays at zero.
//!
//! Ported from TubeFast's palette engine, with the fallback accent
//! anchored on the tokens file.

pub mod extract;
pub mod wcag;

use egui::Color32;

use crate::tokens::TOKENS;

/// Fallback accent (the tokens' deep purple) when the dynamic accent is
/// off or a cover yields nothing usable. The extraction module defines it;
/// this re-export is the spelling the app reads.
pub use extract::FALLBACK_ACCENT;

/// The palette a cover maps to, contrast-clamped and ready for the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArtworkPalette {
    /// The vivid accent: WCAG-band-clamped leading cover colour.
    pub primary_vibrant: Color32,
    /// A calmer harmonic for secondary fills; the accent when none.
    pub secondary_muted: Color32,
}

impl ArtworkPalette {
    pub fn from_cover(img: &image::DynamicImage) -> Self {
        let colours = extract::palette_of(img);
        Self::from_colours(&colours)
    }

    pub fn from_colours(colours: &[[u8; 3]]) -> Self {
        let primary_vibrant = colours
            .first()
            .and_then(|c| wcag::vibrant(*c))
            .unwrap_or(FALLBACK_ACCENT);
        let secondary_muted = colours
            .get(1)
            .and_then(|c| wcag::muted(*c))
            .unwrap_or(primary_vibrant);
        Self {
            primary_vibrant,
            secondary_muted,
        }
    }
}

/// Holds the current accent and eases toward its target over the tokens'
/// accent lerp (350 ms).
pub struct PaletteEngine {
    from: Color32,
    current: Color32,
    target: Color32,
    started: Option<std::time::Instant>,
    /// Total transition length, seconds.
    duration: f32,
}

impl PaletteEngine {
    pub fn new(initial: Color32) -> Self {
        Self {
            from: initial,
            current: initial,
            target: initial,
            started: None,
            duration: TOKENS.motion.accent_lerp_ms / 1000.0,
        }
    }

    /// The accent to paint with right now.
    pub fn accent(&self) -> Color32 {
        self.current
    }

    /// Starts a transition to `target` unless it already is the target.
    pub fn set_target(&mut self, target: Color32) {
        if target == self.target && self.started.is_none() {
            return;
        }
        self.from = self.current;
        self.target = target;
        self.started = Some(std::time::Instant::now());
    }

    /// Advances the lerp. Returns `true` when the accent changed this frame
    /// (the caller should re-apply the theme). Requests a repaint only while
    /// a transition runs.
    pub fn tick(&mut self, ctx: &egui::Context) -> bool {
        let Some(started) = self.started else {
            return false;
        };
        let t = started.elapsed().as_secs_f32() / self.duration;
        if t >= 1.0 {
            self.current = self.target;
            self.from = self.target;
            self.started = None;
            return true;
        }
        let eased = ease_in_out_cubic(t);
        self.current = self.from.lerp_to_gamma(self.target, eased);
        ctx.request_repaint();
        true
    }
}

/// Ease-in-out cubic, the mockups' default curve. Shared with the
/// backdrop's cross-fade: both halves of a track change run the same
/// curve over the same tokens duration, so they read as one transition
/// (the round-5 verdict).
pub(crate) fn ease_in_out_cubic(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_is_idle_until_a_target_differs() {
        let mut engine = PaletteEngine::new(FALLBACK_ACCENT);
        engine.set_target(FALLBACK_ACCENT);
        assert_eq!(engine.accent(), FALLBACK_ACCENT);
        let other = Color32::from_rgb(30, 200, 90);
        engine.set_target(other);
        assert_eq!(engine.accent(), FALLBACK_ACCENT, "transition has not run");
        assert!(engine.tick(&egui::Context::default()));
    }

    #[test]
    fn the_lerp_snaps_to_the_target_at_the_end() {
        let mut engine = PaletteEngine::new(FALLBACK_ACCENT);
        let target = Color32::from_rgb(10, 120, 200);
        engine.set_target(target);
        engine.duration = 0.0; // complete immediately
        engine.tick(&egui::Context::default());
        assert_eq!(engine.accent(), target);
        assert!(!engine.tick(&egui::Context::default()), "idle after");
    }

    #[test]
    fn easing_is_symmetric() {
        assert!((ease_in_out_cubic(0.25) - 0.0625).abs() < 1e-4);
        assert!((ease_in_out_cubic(0.75) - 0.9375).abs() < 1e-4);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn the_duration_is_the_tokens_accent_lerp() {
        let engine = PaletteEngine::new(FALLBACK_ACCENT);
        assert!((engine.duration - 0.35).abs() < 1e-6, "350 ms from tokens");
    }
}
