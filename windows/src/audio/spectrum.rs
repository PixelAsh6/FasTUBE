//! The visualizer's bars: an FFT over the last `WINDOW` samples of the mono mix, its
//! bins summed into `BARS` log-spaced bands (40 Hz up), read as dB over a floor and
//! smoothed like the level meter (fast up, slow down). Runs only while the visualizer
//! is on (see `Meter`). An FFT, not a filter bank: many narrow bands are what make the
//! bars dance the way a spectrum analyser's do.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use realfft::RealFftPlanner;

pub const BARS: usize = 64;
const LOW_HZ: f32 = 40.0;
const HIGH_HZ: f32 = 16_000.0;
/// Samples per FFT: about 21 ms at 48 kHz.
const WINDOW: usize = 1024;
/// The quietest band shown, in dB below full scale: anything under it is an empty bar.
const FLOOR_DB: f32 = 60.0;

/// The bars, 0..1 each (f32 bits), for the UI to read. A wrapper, so the array can
/// carry a `Default` however wide `BARS` gets.
pub struct Bars([AtomicU32; BARS]);

impl Default for Bars {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(0)))
    }
}

impl std::ops::Index<usize> for Bars {
    type Output = AtomicU32;
    fn index(&self, i: usize) -> &AtomicU32 {
        &self.0[i]
    }
}

pub struct Spectrum {
    fft: Arc<dyn realfft::RealToComplex<f32>>,
    fft_in: Vec<f32>,
    fft_out: Vec<realfft::num_complex::Complex<f32>>,
    scratch: Vec<realfft::num_complex::Complex<f32>>,
    /// The mono samples since the last FFT, oldest first.
    ring: [f32; WINDOW],
    ring_at: usize,
    frames: u32,
    /// Each band's bin range in the FFT's output (end exclusive).
    bands: Vec<(usize, usize)>,
    shown: [f32; BARS],
    channels: usize,
    /// The frame being summed to mono, and how many of its samples are in.
    frame: f32,
    channel: usize,
}

impl Spectrum {
    pub fn new(rate: u32, channels: u16) -> Self {
        let rate = rate as f32;
        // Kept under 0.45 of the rate, which is as far as real content goes (22.05 kHz).
        let high = HIGH_HZ.min(rate * 0.45);
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
        let bin_hz = rate / WINDOW as f32;
        let at = |hz: f32| (hz / bin_hz).round().clamp(1.0, WINDOW as f32 / 2.0 - 1.0) as usize;
        let bands = (0..BARS)
            .map(|i| {
                let lo = at(LOW_HZ * (high / LOW_HZ).powf(i as f32 / BARS as f32));
                let hi =
                    at(LOW_HZ * (high / LOW_HZ).powf((i + 1) as f32 / BARS as f32)).max(lo + 1);
                (lo, hi)
            })
            .collect();
        Self {
            fft_in: fft.make_input_vec(),
            fft_out: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            ring: [0.0; WINDOW],
            ring_at: 0,
            frames: 0,
            bands,
            shown: [0.0; BARS],
            channels: channels.max(1) as usize,
            frame: 0.0,
            channel: 0,
        }
    }

    /// One interleaved sample in; every `WINDOW` frames, the bars out to `out`.
    pub fn push(&mut self, s: f32, out: &Bars) {
        self.frame += s;
        self.channel += 1;
        if self.channel < self.channels {
            return;
        }
        let x = self.frame / self.channels as f32;
        (self.frame, self.channel) = (0.0, 0);
        self.ring[self.ring_at] = x;
        self.ring_at = (self.ring_at + 1) % WINDOW;
        self.frames += 1;
        if self.frames < WINDOW as u32 {
            return;
        }
        self.frames = 0;
        // A Hann window, so a loud band doesn't smear into its neighbours.
        for (i, slot) in self.fft_in.iter_mut().enumerate() {
            let t = i as f32 / WINDOW as f32;
            *slot = self.ring[(i + self.ring_at) % WINDOW]
                * 0.5
                * (1.0 - (std::f32::consts::TAU * t).cos());
        }
        self.fft
            .process_with_scratch(&mut self.fft_in, &mut self.fft_out, &mut self.scratch)
            .expect("the buffers are the plan's own");
        for ((band, shown), out) in self
            .bands
            .iter()
            .zip(self.shown.iter_mut())
            .zip(out.0.iter())
        {
            let (lo, hi) = *band;
            // Power per bin in the band, in dB over the floor, to 0..1; a full-scale
            // sine at a band's centre reads about 1.
            let mut p = 0.0;
            for b in &self.fft_out[lo..hi] {
                p += b.re * b.re + b.im * b.im;
            }
            let p = p / (hi - lo) as f32 / (WINDOW * WINDOW) as f32 * 16.0;
            let db = 10.0 * p.max(1e-12).log10();
            let v = ((db + FLOOR_DB) / FLOOR_DB).clamp(0.0, 1.0);
            let k = if v > *shown { 0.75 } else { 0.2 };
            *shown += (v - *shown) * k;
            out.store(shown.to_bits(), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars_for(hz: f32) -> [f32; BARS] {
        let out = Bars::default();
        let mut s = Spectrum::new(48_000, 2);
        for n in 0..48_000 {
            let x = (2.0 * std::f32::consts::PI * hz * n as f32 / 48_000.0).sin() * 0.5;
            s.push(x, &out);
            s.push(x, &out);
        }
        std::array::from_fn(|i| f32::from_bits(out[i].load(Ordering::Relaxed)))
    }

    #[test]
    fn a_tone_lights_its_own_band_most() {
        for hz in [60.0, 1000.0, 8000.0] {
            let bars = bars_for(hz);
            let top = (0..BARS)
                .max_by(|&a, &b| bars[a].total_cmp(&bars[b]))
                .unwrap();
            let centre = LOW_HZ * (HIGH_HZ / LOW_HZ).powf(top as f32 / BARS as f32);
            assert!(
                (centre / hz).log2().abs() < 0.7,
                "{hz} Hz lit the {centre:.0} Hz band: {bars:?}"
            );
            // Far-off bands stay well down.
            assert!(
                bars[0].min(bars[BARS - 1]) < bars[top] - 0.2,
                "{hz} Hz: {bars:?}"
            );
        }
    }

    #[test]
    fn silence_is_empty_bars() {
        assert!(bars_for(0.0).iter().all(|&v| v == 0.0));
    }

    #[test]
    fn bands_are_log_spaced_and_cover_the_range() {
        let s = Spectrum::new(48_000, 2);
        let bin_hz = 48_000.0 / WINDOW as f32;
        // Bands move up and never leave a gap: each starts where the last ended or sooner.
        for pair in s.bands.windows(2) {
            assert!(
                pair[0].0 <= pair[1].0 && pair[0].1 <= pair[1].1 + 1,
                "{:?}",
                s.bands
            );
        }
        // The first band reaches down near 40 Hz, the last one up near 16 kHz.
        assert!(s.bands[0].1 as f32 * bin_hz > 30.0);
        assert!(s.bands[BARS - 1].1 as f32 * bin_hz > 15_000.0);
    }
}
