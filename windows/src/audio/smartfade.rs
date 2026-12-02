//! The filter sweep a Smart fade rides: the outgoing song muffles away through a
//! low-pass sliding down, the incoming one opens up through a high-pass sliding
//! down to nothing. One gentle biquad per channel per song, re-cut as the fade
//! goes by (redesigning per sample would be waste, per block is inaudible).

use std::f64::consts::PI;

/// Where the outgoing song's low-pass lands when the fade is done (Hz): bass
/// only, and the ramp's own gain takes even that away.
const SWEEP_OUT_END: f64 = 150.0;
/// Where it starts: everything below this is untouched as the fade begins.
const SWEEP_OUT_START: f64 = 18_000.0;
/// The incoming song's high-pass: treble only as it comes in, gone by the end.
const SWEEP_IN_START: f64 = 6_000.0;
const SWEEP_IN_END: f64 = 28.0;

/// Mild resonance: enough slope to be heard, not enough to ring.
const Q: f64 = 0.6;

/// One normalized RBJ biquad (a0 = 1), direct form, in f64.
#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        // Passes samples through until the first sweep cut gives it real coefficients.
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }
}

impl Biquad {
    fn design(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// The low-pass at `cutoff` Hz, from the Audio EQ Cookbook.
    pub(crate) fn lowpass(cutoff: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * cutoff / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha;
        Self::design(
            (1.0 - cos) / 2.0,
            1.0 - cos,
            (1.0 - cos) / 2.0,
            a0,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    /// The high-pass at `cutoff` Hz, from the same cookbook page.
    pub(crate) fn highpass(cutoff: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * cutoff / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha;
        Self::design(
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            a0,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y as f32
    }

    /// The gain of steady tones at 0 Hz, which says what the filter leaves of the
    /// bass: the low-pass keeps it (1), the high-pass lets none through (0).
    #[cfg(test)]
    fn dc_gain(&self) -> f64 {
        (self.b0 + self.b1 + self.b2) / (1.0 + self.a1 + self.a2)
    }
}

/// The outgoing song's low-pass cutoff as its fade goes by (`p` 0..1): a log
/// slide from untouched to bass only.
pub(crate) fn sweep_out(p: f32) -> f64 {
    SWEEP_OUT_START * (SWEEP_OUT_END / SWEEP_OUT_START).powf(f64::from(p))
}

/// The incoming song's high-pass cutoff (`p` 0..1): a log slide down from
/// treble only to fully open.
pub(crate) fn sweep_in(p: f32) -> f64 {
    SWEEP_IN_START * (SWEEP_IN_END / SWEEP_IN_START).powf(f64::from(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeps_slide_down_as_the_fade_goes_by() {
        let mut last_out = f64::INFINITY;
        let mut last_in = f64::INFINITY;
        for i in 0..=20 {
            let p = i as f32 / 20.0;
            let out = sweep_out(p);
            let into = sweep_in(p);
            assert!(out < last_out, "out at {p}");
            assert!(into < last_in, "in at {p}");
            last_out = out;
            last_in = into;
        }
        assert!((sweep_out(0.0) - 18_000.0).abs() < 1.0);
        assert!((sweep_out(1.0) - 150.0).abs() < 1.0);
        assert!((sweep_in(0.0) - 6_000.0).abs() < 1.0);
        assert!((sweep_in(1.0) - 28.0).abs() < 1.0);
    }

    #[test]
    fn the_low_pass_keeps_the_bass_and_the_high_pass_drops_it() {
        let rate = 44_100.0;
        let lp = Biquad::lowpass(500.0, rate);
        assert!((lp.dc_gain() - 1.0).abs() < 1e-9);
        let hp = Biquad::highpass(500.0, rate);
        assert!(hp.dc_gain().abs() < 1e-9);
    }

    #[test]
    fn an_impulse_rings_out_staying_bounded() {
        let rate = 44_100.0;
        for (name, mut b) in [
            ("lp", Biquad::lowpass(1_000.0, rate)),
            ("hp", Biquad::highpass(1_000.0, rate)),
        ] {
            let mut peak = 0.0_f32;
            for i in 0..2_000 {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let y = b.process(x);
                assert!(y.is_finite(), "{name}");
                peak = peak.max(y.abs());
            }
            // Settled, not still ringing loud.
            assert!(peak < 1.0, "{name}: {peak}");
        }
    }

    #[test]
    fn the_default_filter_passes_what_it_gets() {
        let mut b = Biquad::default();
        assert_eq!(b.process(0.25), 0.25);
        assert_eq!(b.process(-0.75), -0.75);
    }
}
