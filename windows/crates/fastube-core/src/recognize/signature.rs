//! The Shazam signature: 16 kHz mono audio condensed to a handful of
//! spectral peaks per frequency band, packed into the binary blob the
//! match endpoint accepts.
//!
//! The algorithm is the published fingerprinting scheme Shazam's clients
//! use: a 2048-sample sliding window (one FFT every 128 samples), local
//! maxima refined against spread spectra, corrected to a 64th-of-a-bin
//! grid, and filed into four bands by frequency. The wire constants
//! (header words, sample-rate id, band chunk ids, the delta encoding,
//! the CRC) are the format the endpoint parses; they were derived from
//! the format's public documentation in the open-source clients, and
//! every line here is fresh. LIVE-CHECK: the blob's acceptance by the
//! live endpoint can only be confirmed against the real service; the
//! parent's user check covers one live recognition run.

use std::sync::{Arc, LazyLock};

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

/// Samples per second the whole fingerprint stage works at.
pub(crate) const SAMPLE_RATE: u32 = 16_000;

/// Window length per spectrum (128 ms).
const FFT: usize = 2048;
/// Bins the real FFT yields.
const BINS: usize = FFT / 2 + 1;
/// One new FFT every `STEP` input samples.
const STEP: usize = 128;
/// How many recent spectra (and their spread versions) the ring keeps.
const RING: usize = 256;
/// Peaks are judged against the spectrum `SPECTRUM_LAG` steps back and
/// the spread `SPREAD_LAG` steps back.
const SPECTRUM_LAG: usize = 46;
const SPREAD_LAG: usize = 49;
/// Bins the peak scan walks (the edges carry no reliable neighborhood).
const SCAN_FROM: usize = 10;
const SCAN_TO: usize = 1014;
/// Frequency neighbors (bins) a candidate beats.
const NEAR: [i32; 8] = [-10, -7, -4, -3, 1, 2, 5, 8];
/// Time lags (passes) a candidate beats; the format's own lag set.
const LAGS: [i32; 14] = [
    -53, -45, 165, 172, 179, 186, 193, 200, 214, 221, 228, 235, 242, 249,
];

/// One fingerprint peak: which pass it came from, its loudness, and its
/// frequency corrected onto the 64ths grid.
struct Peak {
    pass: u32,
    magnitude: u16,
    position: u16,
}

/// The four bands the peaks are filed into (250-5500 Hz).
pub struct Signature {
    samples: u32,
    bands: [Vec<Peak>; 4],
}

impl Signature {
    /// Fingerprints 16 kHz mono samples in -1..1.
    pub fn from_samples(samples: &[f32]) -> Self {
        // The endpoint fingerprints 16-bit audio; quantize the way a
        // player would when it plays the samples out.
        let s16: Vec<i16> = samples
            .iter()
            .map(|&s| (s * 32768.0).clamp(-32768.0, 32767.0) as i16)
            .collect();
        let mut fp = Fingerprinter::new();
        for chunk in s16.as_chunks::<STEP>().0 {
            fp.feed(chunk);
        }
        Self {
            samples: samples.len().min(u32::MAX as usize) as u32,
            bands: fp.bands,
        }
    }

    /// What the caller sent, in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        (u64::from(self.samples) * 1000 / u64::from(SAMPLE_RATE)) as u32
    }

    /// The input sample count at the fingerprint rate (16 kHz), for
    /// diagnostics.
    pub(crate) fn sample_count(&self) -> u32 {
        self.samples
    }

    /// Peak count across every band (tests; a sanity knob).
    #[cfg(test)]
    pub(crate) fn peaks(&self) -> usize {
        self.bands.iter().map(Vec::len).sum()
    }

    /// The binary blob: a 56-byte header, then one chunk per non-empty
    /// band. Sizes and the CRC are self-consistent by construction.
    pub fn to_binary(&self) -> Vec<u8> {
        let word = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        let mut b = Vec::with_capacity(64);
        word(&mut b, 0xcafe_2580); // format magic
        word(&mut b, 0); // CRC32 of everything from here on, patched below
        word(&mut b, 0); // payload size (total minus 48), patched below
        word(&mut b, 0x9411_9c00); // second magic
        for _ in 0..3 {
            word(&mut b, 0);
        }
        // Sample-rate id 3 (16 kHz) in the top bits.
        word(&mut b, 3 << 27);
        for _ in 0..2 {
            word(&mut b, 0);
        }
        // Total sample count, padded by a quarter second's worth.
        word(&mut b, self.samples + (SAMPLE_RATE as f32 * 0.24) as u32);
        word(&mut b, (15 << 19) + 0x0004_0000); // fixed header words the
        word(&mut b, 0x4000_0000); // endpoint expects
        word(&mut b, 0); // payload size again, patched below

        for (band, peaks) in self.bands.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            // Delta-coded passes: a byte per gap, 0xff escapes to a full
            // u32 when a peak sits more than 254 passes on.
            let mut payload = Vec::with_capacity(peaks.len() * 5);
            let mut last = 0u32;
            for p in peaks {
                if p.pass.saturating_sub(last) >= 255 {
                    payload.push(0xff);
                    payload.extend_from_slice(&p.pass.to_le_bytes());
                    last = p.pass;
                }
                payload.push((p.pass - last) as u8);
                payload.extend_from_slice(&p.magnitude.to_le_bytes());
                payload.extend_from_slice(&p.position.to_le_bytes());
                last = p.pass;
            }
            word(&mut b, 0x6003_0040 + band as u32);
            word(&mut b, payload.len() as u32);
            b.extend_from_slice(&payload);
            // Chunks pad to whole words.
            let pad = (4 - payload.len() % 4) % 4;
            b.resize(b.len() + pad, 0);
        }

        let payload_len = (b.len() - 48) as u32;
        b[8..12].copy_from_slice(&payload_len.to_le_bytes());
        b[52..56].copy_from_slice(&payload_len.to_le_bytes());
        let crc = crc32(&b[8..]);
        b[4..8].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// The blob as the data URI the request envelope embeds.
    pub fn to_uri(&self) -> String {
        format!(
            "data:audio/vnd.shazam.sig;base64,{}",
            base64(&self.to_binary())
        )
    }
}

/// A 2048-point Hann window without its zero ends (the endpoints divide
/// by `FFT + 1`, so index 0 and 2048 both sit at zero amplitude).
static WINDOW: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..FFT)
        .map(|i| {
            (0.5 - 0.5 * (2.0 * std::f64::consts::PI * (i + 1) as f64 / (FFT + 1) as f64).cos())
                as f32
        })
        .collect()
});

struct Fingerprinter {
    /// The input samples, one ring of `FFT`.
    ring: [i16; FFT],
    ring_at: usize,
    fft: Arc<dyn realfft::RealToComplex<f32>>,
    fft_in: Vec<f32>,
    fft_out: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    /// The last `RING` spectra (power).
    spectra: Vec<[f32; BINS]>,
    spectra_at: usize,
    /// Frequency- and time-spread copies of those spectra.
    spread: Vec<[f32; BINS]>,
    spread_at: usize,
    passes: u32,
    bands: [Vec<Peak>; 4],
}

impl Fingerprinter {
    fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
        let fft_in = fft.make_input_vec();
        let fft_out = fft.make_output_vec();
        let fft_scratch = fft.make_scratch_vec();
        Self {
            ring: [0; FFT],
            ring_at: 0,
            fft,
            fft_in,
            fft_out,
            fft_scratch,
            spectra: vec![[0.0; BINS]; RING],
            spectra_at: 0,
            spread: vec![[0.0; BINS]; RING],
            spread_at: 0,
            passes: 0,
            bands: Default::default(),
        }
    }

    /// One new window of samples: spectrum, spread, then judge what
    /// enough history now covers.
    fn feed(&mut self, chunk: &[i16; STEP]) {
        self.ring[self.ring_at..self.ring_at + STEP].copy_from_slice(chunk);
        self.ring_at = (self.ring_at + STEP) & (FFT - 1);
        for (bin, weight) in WINDOW.iter().enumerate() {
            self.fft_in[bin] = self.ring[(bin + self.ring_at) & (FFT - 1)] as f32 * weight;
        }
        self.fft
            .process_with_scratch(&mut self.fft_in, &mut self.fft_out, &mut self.fft_scratch)
            .expect("the plan's own buffers");
        // Power, scaled into a range the logarithm likes, floored away
        // from zero.
        let row = &mut self.spectra[self.spectra_at];
        for (slot, c) in row.iter_mut().zip(&self.fft_out) {
            *slot = ((c.re * c.re + c.im * c.im) / (1 << 17) as f32).max(1e-10);
        }
        self.spectra_at = (self.spectra_at + 1) & (RING - 1);
        self.spread_row();
        self.passes += 1;
        if self.passes >= SPECTRUM_LAG as u32 {
            self.pick_peaks();
        }
    }

    /// Copies the newest spectrum and widens it: each bin takes the max
    /// over itself and the next two (frequency), and the previous
    /// spread rows at 1, 3 and 6 steps take the max against it (time).
    fn spread_row(&mut self) {
        let at = (self.spectra_at + RING - 1) & (RING - 1);
        let mut wide = self.spectra[at];
        for bin in 0..=(BINS - 3) {
            wide[bin] = wide[bin].max(wide[bin + 1]).max(wide[bin + 2]);
        }
        self.spread[self.spread_at] = wide;
        for back in [1usize, 3, 6] {
            let former = &mut self.spread[(self.spread_at + RING - back) & (RING - 1)];
            for (slot, value) in former.iter_mut().zip(&wide) {
                *slot = slot.max(*value);
            }
        }
        self.spread_at = (self.spread_at + 1) & (RING - 1);
    }

    /// Peaks in the spectrum `SPECTRUM_LAG` passes back, measured
    /// against the spread `SPREAD_LAG` passes back: a peak is a local
    /// maximum in both directions, loud enough, and lands in one of the
    /// four fingerprint bands.
    fn pick_peaks(&mut self) {
        let spectrum = &self.spectra[(self.spectra_at + RING - SPECTRUM_LAG) & (RING - 1)];
        let reference = &self.spread[(self.spread_at + RING - SPREAD_LAG) & (RING - 1)];
        let pass = self.passes - SPECTRUM_LAG as u32;
        let loudness = |power: f32| power.ln().max(1.0 / 64.0) * 1477.3 + 6144.0;
        // A ring index the signed lag lands on, wrapping both ways.
        let lagged =
            |at: usize, lag: i32| -> usize { (at as i32 + lag).rem_euclid(RING as i32) as usize };
        for bin in SCAN_FROM..=SCAN_TO {
            let power = spectrum[bin];
            if power < 1.0 / 64.0 || power < reference[bin - 1] {
                continue;
            }
            let mut around = NEAR
                .iter()
                .map(|o| reference[(bin as i32 + o) as usize])
                .fold(0.0f32, f32::max);
            if power <= around {
                continue;
            }
            for lag in LAGS {
                around = around.max(self.spread[lagged(self.spread_at, lag)][bin - 1]);
            }
            if power <= around {
                continue;
            }
            // Quadratic touch-up across the two neighbor bins, onto the
            // 64ths grid the format stores.
            let (mid, left, right) = (
                loudness(power),
                loudness(spectrum[bin - 1]),
                loudness(spectrum[bin + 1]),
            );
            let curvature = mid * 2.0 - left - right;
            // Tested against a spread row, a "peak" can still be flat
            // or even saddle-shaped here; a flat one has nowhere to go.
            if curvature <= 0.0 || !curvature.is_finite() {
                continue;
            }
            let lean = (right - left) * 32.0 / curvature;
            let position = ((bin * 64) as i32 + lean as i32) as u16;
            let Some(band) = band_of(position) else {
                continue;
            };
            self.bands[band].push(Peak {
                pass,
                magnitude: mid as u16,
                position,
            });
        }
    }
}

/// A stored position to its frequency, then to the band it belongs to.
/// The grid step is one 64th of a bin, and a bin spans
/// `SAMPLE_RATE / 2 / (BINS - 1)` Hz.
fn band_of(position: u16) -> Option<usize> {
    let hz = f32::from(position) * (SAMPLE_RATE as f32 / 2.0 / (BINS - 1) as f32 / 64.0);
    match hz as u32 {
        250..=519 => Some(0),
        520..=1449 => Some(1),
        1450..=3499 => Some(2),
        3500..=5500 => Some(3),
        _ => None,
    }
}

/// The CRC the blob header carries: CRC-32/IEEE.
fn crc32(data: &[u8]) -> u32 {
    static TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
        let mut table = [0u32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        table
    });
    let mut crc = !0u32;
    for &byte in data {
        crc = TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Standard base64 with padding (the URI scheme wants it).
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_rises_to_one_and_falls_back() {
        let expected = [0.000_002_350_8f32, 0.000_009_403_2, 1.0, 0.000_002_350_8];
        for (i, want) in [
            (0, expected[0]),
            (1, expected[1]),
            (1024, expected[2]),
            (2047, expected[3]),
        ] {
            assert!(
                (WINDOW[i] - want).abs() <= want * 5e-5,
                "{i}: {} against {want}",
                WINDOW[i]
            );
        }
    }

    #[test]
    fn crc32_matches_the_known_vectors() {
        // The classic check value and the empty input.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"a"), 0xE8B7_BE43);
    }

    #[test]
    fn base64_pads_and_carries_the_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // Binary bytes round-trip through the alphabet untouched.
        let blob: Vec<u8> = (0..=255u8).collect();
        assert_eq!(base64(&blob).len(), 344, "256 bytes pad to 344 chars");
    }

    fn gated_tone(seconds: f32, hz: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f32) as usize)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                let on = if ((t * 4.0) as u32).is_multiple_of(2) {
                    0.5
                } else {
                    0.0
                };
                on * (2.0 * std::f32::consts::PI * hz * t).sin()
            })
            .collect()
    }

    #[test]
    fn a_tone_gives_peaks_in_its_own_band() {
        let sig = Signature::from_samples(&gated_tone(3.0, 1000.0));
        assert!(sig.peaks() > 0, "an on/off tone has onsets to pick");
        assert!(!sig.bands[1].is_empty(), "1 kHz sits in the 520-1450 band");
        assert_eq!(sig.duration_ms(), 3000);
    }

    #[test]
    fn the_blob_is_self_consistent() {
        let sig = Signature::from_samples(&gated_tone(4.0, 700.0));
        let b = sig.to_binary();
        assert!(b.len() > 56, "{}", b.len());
        assert_eq!(
            &b[0..4],
            &0xcafe_2580u32.to_le_bytes(),
            "format magic first"
        );
        assert_eq!(&b[12..16], &0x9411_9c00u32.to_le_bytes(), "second magic");
        let payload = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
        assert_eq!(
            payload,
            b.len() - 48,
            "size field counts everything past byte 48"
        );
        assert_eq!(
            b[52..56],
            b[8..12],
            "the payload size appears again at the header's end"
        );
        assert_eq!(
            u32::from_le_bytes(b[4..8].try_into().unwrap()),
            crc32(&b[8..]),
            "the CRC covers everything past its own field"
        );
        // The sample-rate word: id 3 in the top three bits.
        let rate_word = u32::from_le_bytes(b[28..32].try_into().unwrap());
        assert_eq!(rate_word >> 27, 3);
    }

    #[test]
    fn the_same_audio_fingerprints_the_same() {
        let clip = gated_tone(2.5, 880.0);
        let a = Signature::from_samples(&clip).to_binary();
        let b = Signature::from_samples(&clip).to_binary();
        assert_eq!(a, b);
    }

    #[test]
    fn a_short_clip_survives_without_peaks() {
        // Under one window: no complete pass, an empty header blob, no panic.
        let sig = Signature::from_samples(&vec![0.5f32; 3000]);
        assert_eq!(sig.peaks(), 0);
        let b = sig.to_binary();
        assert_eq!(b.len(), 56);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize, 8);
    }

    #[test]
    fn the_uri_carries_the_blob() {
        let sig = Signature::from_samples(&gated_tone(2.0, 500.0));
        let uri = sig.to_uri();
        assert!(uri.starts_with("data:audio/vnd.shazam.sig;base64,"));
        let encoded = uri.trim_start_matches("data:audio/vnd.shazam.sig;base64,");
        let raw = sig.to_binary();
        assert_eq!(encoded.len(), raw.len().div_ceil(3) * 4, "standard padding");
    }
}
