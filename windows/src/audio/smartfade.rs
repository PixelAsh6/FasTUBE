//! The filter sweep a Smart fade rides: both songs pass through a low-pass, the
//! outgoing one's sliding down till only bass is left, the incoming one's sliding
//! up from muffled till it's fully open. No high-pass: a rising low-pass gives
//! the same opening-up feel without ever leaving a narrow treble band ringing.
//! The filter keeps its memory while its cutoff slides - a state wipe would
//! click every block, a steady tone left ringing would ping.

use std::f64::consts::PI;

/// Where the outgoing song's low-pass lands when its fade is done (Hz): bass
/// only, and the ramp's own gain takes even that away.
const SWEEP_END: f64 = 150.0;
/// Where the outgoing sweep starts: everything below this is untouched as the
/// fade begins (and where the incoming sweep ends, fully open).
const SWEEP_START: f64 = 18_000.0;

/// Soft, no resonance bump: the character comes from the slide, not a peak.
const Q: f64 = 0.5;

/// Normalized low-pass coefficients (a0 = 1), from the Audio EQ Cookbook.
#[derive(Clone, Copy)]
struct Coefs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// One low-pass biquad, direct form, in f64. `retune` slides the cutoff while
/// keeping the filter's memory, so the sweep never steps. The default passes
/// samples through until the first retune gives it real coefficients.
#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    k: Coefs,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            k: Coefs {
                b0: 1.0,
                b1: 0.0,
                b2: 0.0,
                a1: 0.0,
                a2: 0.0,
            },
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }
}

impl Biquad {
    /// A fresh filter at `cutoff` Hz.
    #[cfg(test)]
    pub(crate) fn lowpass(cutoff: f64, rate: f64) -> Self {
        let mut b = Self::default();
        b.retune(cutoff, rate);
        b
    }

    /// Slide the cutoff, keeping the delays: the sound glides, never steps.
    pub(crate) fn retune(&mut self, cutoff: f64, rate: f64) {
        let w0 = 2.0 * PI * cutoff / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha;
        self.k = Coefs {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        };
    }

    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let k = &self.k;
        let y = k.b0 * x + k.b1 * self.x1 + k.b2 * self.x2 - k.a1 * self.y1 - k.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y as f32
    }

    /// The gain of steady tones at 0 Hz, which says what the filter leaves of
    /// the bass: a low-pass keeps it all (1).
    #[cfg(test)]
    fn dc_gain(&self) -> f64 {
        (self.k.b0 + self.k.b1 + self.k.b2) / (1.0 + self.k.a1 + self.k.a2)
    }
}

/// The outgoing song's low-pass cutoff as its fade goes by (`p` 0..1): a log
/// slide from untouched to bass only.
pub(crate) fn sweep_out(p: f32) -> f64 {
    SWEEP_START * (SWEEP_END / SWEEP_START).powf(f64::from(p))
}

/// The incoming song's low-pass cutoff (`p` 0..1): a log slide up from bass
/// only to fully open - it arrives muffled and clears as the old one goes.
pub(crate) fn sweep_in(p: f32) -> f64 {
    SWEEP_END * (SWEEP_START / SWEEP_END).powf(f64::from(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_side_muffles_down_while_the_other_opens_up() {
        let mut last_out = f64::INFINITY;
        let mut last_in = f64::NEG_INFINITY;
        for i in 0..=20 {
            let p = i as f32 / 20.0;
            let out = sweep_out(p);
            let into = sweep_in(p);
            assert!(out < last_out, "out at {p}");
            assert!(into > last_in, "in at {p}");
            last_out = out;
            last_in = into;
        }
        assert!((sweep_out(0.0) - 18_000.0).abs() < 1.0);
        assert!((sweep_out(1.0) - 150.0).abs() < 1.0);
        assert!((sweep_in(0.0) - 150.0).abs() < 1.0);
        assert!((sweep_in(1.0) - 18_000.0).abs() < 1.0);
    }

    #[test]
    fn the_low_pass_keeps_the_bass() {
        let lp = Biquad::lowpass(500.0, 44_100.0);
        assert!((lp.dc_gain() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn an_impulse_rings_out_staying_bounded() {
        let mut b = Biquad::lowpass(1_000.0, 44_100.0);
        let mut peak = 0.0_f32;
        for i in 0..2_000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let y = b.process(x);
            assert!(y.is_finite());
            peak = peak.max(y.abs());
        }
        // Settled, not still ringing loud.
        assert!(peak < 1.0, "{peak}");
    }

    #[test]
    fn retuning_keeps_the_memory_and_stays_steady() {
        // A steady tone across a retune: the output may wobble a little as the
        // cutoff slides, but wiping the delays would step it hard instead.
        let mut b = Biquad::lowpass(2_000.0, 44_100.0);
        let mut worst = 0.0_f32;
        let mut prev = 0.0_f32;
        for i in 0..4_000 {
            let x = if i % 2 == 0 { 0.5 } else { -0.5 }; // near Nyquist square
            if i == 2_000 {
                b.retune(200.0, 44_100.0);
            }
            let y = b.process(x);
            worst = worst.max((y - prev).abs());
            prev = y;
        }
        assert!(worst < 0.5, "{worst}");
    }

    #[test]
    fn the_default_filter_passes_what_it_gets() {
        let mut b = Biquad::default();
        assert_eq!(b.process(0.25), 0.25);
        assert_eq!(b.process(-0.75), -0.75);
    }
}
