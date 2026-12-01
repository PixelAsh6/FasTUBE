//! Capture-side PCM conditioning: interleaved frames down to one
//! channel, then any rate down to the fingerprint rate.

/// Interleaved f32 frames as one channel: the front left and right
/// averaged (the pair music actually lives in, even on surround outputs;
/// averaging beats taking the left alone). Other channels are dropped.
pub fn mixdown_f32(data: &[f32], channels: usize) -> Vec<f32> {
    match channels.max(1) {
        1 => data.to_vec(),
        n => data.chunks_exact(n).map(|f| (f[0] + f[1]) / 2.0).collect(),
    }
}

/// Same, from 16-bit frames.
pub fn mixdown_i16(data: &[i16], channels: usize) -> Vec<f32> {
    match channels.max(1) {
        1 => data.iter().map(|&s| s as f32 / 32768.0).collect(),
        n => data
            .chunks_exact(n)
            .map(|f| (f[0] as f32 + f[1] as f32) / 65536.0)
            .collect(),
    }
}

/// Same, from 32-bit frames (WASAPI's 24-bit-in-32 devices land here).
pub fn mixdown_i32(data: &[i32], channels: usize) -> Vec<f32> {
    match channels.max(1) {
        1 => data.iter().map(|&s| s as f32 / 2147483648.0).collect(),
        n => data
            .chunks_exact(n)
            .map(|f| (f[0] as f32 + f[1] as f32) / 4294967296.0)
            .collect(),
    }
}

/// Linear resample (`from` Hz to `to` Hz). Good enough for a
/// fingerprint: the peaks survive far coarser treatment than linear
/// interpolation between 48 kHz neighbors.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || to == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    let out_len = ((samples.len() as f64 - 1.0) / ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let i0 = (pos as usize).min(samples.len() - 1);
        let frac = (pos - i0 as f64) as f32;
        let a = samples[i0];
        let b = samples.get(i0 + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

/// What the fingerprint stage consumes: mono in, [`crate::recognize::SAMPLE_RATE`]
/// out.
pub fn to_fingerprint(samples: &[f32], rate: u32) -> Vec<f32> {
    resample(samples, rate, crate::recognize::SAMPLE_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_pair_is_what_survives_a_mixdown() {
        // 5.1 layout: front L, front R, center, LFE, back L, back R.
        let frames = [0.2f32, 0.4, 0.9, 0.9, -0.2, 0.0];
        let m = mixdown_f32(&frames, 6);
        assert_eq!(m.len(), 1);
        assert!((m[0] - 0.3).abs() < 1e-6, "front pair averaged: {}", m[0]);
        assert_eq!(mixdown_f32(&[0.5], 1), vec![0.5]);
        assert_eq!(mixdown_f32(&[], 2), Vec::<f32>::new());
    }

    #[test]
    fn i16_mixdown_spans_the_full_range() {
        assert!((mixdown_i16(&[i16::MIN], 1)[0] + 1.0).abs() < 1e-6);
        assert!((mixdown_i16(&[i16::MAX], 1)[0] - 1.0).abs() < 1e-3);
        // Stereo -32768/+32768 averages to silence (the rails differ by
        // one LSB, so the mid-point is -0.5/32768, not exactly zero).
        assert!(mixdown_i16(&[i16::MAX, i16::MIN], 2)[0].abs() < 2e-5);
    }

    #[test]
    fn i32_mixdown_spans_the_full_range() {
        assert!((mixdown_i32(&[i32::MIN], 1)[0] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn resample_48k_to_16k_triples_down() {
        let input = vec![0.25f32; 48_000];
        let out = resample(&input, 48_000, 16_000);
        assert!((out.len() as i64 - 16_000).abs() < 5, "{}", out.len());
        assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6));
        assert_eq!(
            resample(&input, 16_000, 16_000).len(),
            48_000,
            "same rate: untouched"
        );
        assert_eq!(resample(&[], 48_000, 16_000), Vec::<f32>::new());
    }

    #[test]
    fn resample_follows_a_ramp() {
        // A linear ramp must stay a line through the interpolator.
        let input: Vec<f32> = (0..9600).map(|i| i as f32 / 9600.0).collect();
        let out = resample(&input, 48_000, 16_000);
        for (i, s) in out.iter().enumerate() {
            let want = (i * 5) as f32 / 16000.0;
            assert!((s - want).abs() < 1e-4, "{i}: {s} against {want}");
        }
    }

    #[test]
    fn to_fingerprint_resamples_to_the_engine_rate() {
        let input = vec![0.5f32; 48_000];
        let out = to_fingerprint(&input, 48_000);
        // Linear interpolation lands a sample short of the exact second;
        // the fingerprint only cares that the rate is right.
        assert!((out.len() as i64 - super::super::SAMPLE_RATE as i64).abs() <= 2);
        assert!((out[0] - 0.5).abs() < 1e-6 && (out[out.len() - 1] - 0.5).abs() < 1e-6);
    }
}
