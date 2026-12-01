//! A few bars of what the capture hears, low to high, for the listening
//! strip to animate while recognition runs. The newest two-thousand-ish
//! samples at the device rate get one FFT per poll; each bar takes the
//! loudest bin in its logarithmically spaced slice of the spectrum,
//! normalized from a -70 dB floor to a -12 dB full-scale line.

use std::sync::Arc;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

/// Bars the strip draws.
pub const BARS: usize = 16;

/// Samples per update (about 43 ms at 48 kHz, enough for the low bars).
const WINDOW: usize = 2048;
/// The bars' range, from the first bar's bottom edge up, in Hz.
const LOW_HZ: f32 = 60.0;
const HIGH_HZ: f32 = 12_000.0;
/// Empty to full, in dB below a full-scale sine.
const FLOOR_DB: f32 = -70.0;
const FULL_DB: f32 = -12.0;

pub struct Meter {
    fft: Arc<dyn realfft::RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    /// The newest `WINDOW` mono samples.
    tail: Vec<f32>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
        let window: Vec<f32> = (0..WINDOW)
            .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / WINDOW as f64).cos()) as f32)
            .collect();
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            fft,
            window,
            tail: Vec::with_capacity(WINDOW),
        }
    }

    /// Feeds new samples and, once a full window exists, answers with
    /// the bars: 0 to 1 from the floor to full scale. `None` until
    /// enough audio and a rate arrived.
    pub fn update(&mut self, samples: &[f32], rate: u32) -> Option<[f32; BARS]> {
        if rate == 0 {
            return None;
        }
        self.tail.extend_from_slice(samples);
        if self.tail.len() > WINDOW {
            let extra = self.tail.len() - WINDOW;
            self.tail.drain(..extra);
        }
        if self.tail.len() < WINDOW {
            return None;
        }
        for (slot, (sample, weight)) in self
            .input
            .iter_mut()
            .zip(self.tail.iter().zip(&self.window))
        {
            *slot = sample * weight;
        }
        self.fft.process(&mut self.input, &mut self.output).ok()?;
        let bin_hz = rate as f32 / WINDOW as f32;
        let top = HIGH_HZ.min(rate as f32 / 2.0);
        let edge = |bar: usize| LOW_HZ * (top / LOW_HZ).powf(bar as f32 / BARS as f32);
        Some(std::array::from_fn(|bar| {
            let first = ((edge(bar) / bin_hz) as usize).min(self.output.len() - 1);
            let last = ((edge(bar + 1) / bin_hz) as usize).clamp(first + 1, self.output.len());
            let peak = self.output[first..last]
                .iter()
                .map(|c| c.norm())
                .fold(0.0f32, f32::max);
            // A full-scale sine peaks at a quarter of the window through
            // it. Music leans quiet up high, so tilt 3 dB an octave
            // above 1 kHz and the bars stay busy across the range.
            let db = 20.0 * (peak / (WINDOW as f32 / 4.0)).max(1e-9).log10()
                + 3.0 * (edge(bar) / 1000.0).log2();
            ((db - FLOOR_DB) / (FULL_DB - FLOOR_DB)).clamp(0.0, 1.0)
        }))
    }

    #[cfg(test)]
    fn fed(&self) -> usize {
        self.tail.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, seconds: f32) -> Vec<f32> {
        let rate = 48_000u32;
        (0..(seconds * rate as f32) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn a_tone_lights_its_own_bar() {
        let mut m = Meter::new();
        assert!(
            m.update(&tone(1000.0, 0.02), 48_000).is_none(),
            "nothing before a full window"
        );
        let bars = m
            .update(&tone(1000.0, 0.03), 48_000)
            .expect("a full window");
        let loudest = (0..BARS)
            .max_by(|a, b| bars[*a].total_cmp(&bars[*b]))
            .unwrap();
        let bottom = |bar: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(bar as f32 / BARS as f32);
        assert!(
            bottom(loudest) <= 1000.0 * 1.15 && 1000.0 <= bottom(loudest + 1) * 1.15,
            "1 kHz belongs in bar {loudest}, edges {:?}",
            (bottom(loudest), bottom(loudest + 1))
        );
        assert!(bars[loudest] > 0.8, "loud tone near full scale: {bars:?}");
        assert!(bars[0] < 0.2, "the low bars stay quiet: {bars:?}");
    }

    #[test]
    fn silence_reads_empty() {
        let mut m = Meter::new();
        let quiet = vec![0.0f32; WINDOW];
        let bars = m.update(&quiet, 48_000).unwrap();
        assert!(bars.iter().all(|b| *b < 0.05), "{bars:?}");
    }

    #[test]
    fn the_tail_keeps_one_window() {
        let mut m = Meter::new();
        m.update(&tone(440.0, 0.05), 48_000);
        assert_eq!(m.fed(), WINDOW, "the ring trims to one window");
        assert!(
            m.update(&tone(440.0, 0.01), 0).is_none(),
            "no rate, no bars"
        );
    }
}
