//! Song recognition: turn audio a capture fed in into a music search
//! query. The pipeline is the classic Shazam one - mix down and resample,
//! pick fingerprint peaks from a spectrogram, pack them into Shazam's
//! signature blob, and ask its match endpoint (no API key; the blob
//! travels as a base64 data URI inside a JSON envelope). When that comes
//! up empty and the user configured a key, AudD.io is tried as the
//! fallback.
//!
//! This module is passive glue: network runs only when the caller calls
//! [`listen_once`], which the app does exactly once per user click, on a
//! worker thread, for one 15 s window. Nothing is persisted - no
//! recognition history exists anywhere (v1).

pub mod pcm;

mod audd;
mod shazam;
mod signature;

/// The fingerprint rate every stage downstream of the capture works at.
pub const SAMPLE_RATE: u32 = signature::SAMPLE_RATE;

/// A song the engine named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub title: String,
    /// One line, artists included ("Metallica").
    pub artist: String,
}

impl Match {
    /// What goes into the search field: title plus artist, the way a
    /// person would type it ("St. Anger Metallica").
    pub fn query(&self) -> String {
        format!("{} {}", self.title, self.artist)
    }
}

/// The end of one recognition attempt.
#[derive(Clone, Debug)]
pub enum Outcome {
    Found(Match),
    /// Every enabled source answered without a match.
    Nothing,
    /// Every enabled source errored (transport, rate limit, bad answer).
    Failed(String),
}

/// One attempt: fingerprint `pcm` (mono samples at `rate`) and ask the
/// sources. Shazam first; AudD only when `audd_key` is a non-blank
/// string, and only once Shazam has missed or failed. Blocking HTTP:
/// run on a worker thread.
pub fn listen_once(
    http: &reqwest::blocking::Client,
    pcm: &[f32],
    rate: u32,
    audd_key: Option<&str>,
) -> Outcome {
    let clip = pcm::to_fingerprint(pcm, rate);
    let sig = signature::Signature::from_samples(&clip);
    let mut outcome = match shazam::identify(http, &sig) {
        Ok(Some(m)) => return Outcome::Found(m),
        Ok(None) => Outcome::Nothing,
        Err(e) => Outcome::Failed(e),
    };
    if let Some(key) = audd_key.map(str::trim).filter(|k| !k.is_empty()) {
        // A clean AudD miss keeps whatever the Shazam leg concluded (a
        // transport failure there is the more useful verdict than a
        // plain miss here); an AudD hit or error replaces it.
        outcome = match audd::identify(http, &clip, key) {
            Ok(Some(m)) => Outcome::Found(m),
            Ok(None) => outcome,
            Err(e) => Outcome::Failed(e),
        };
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, hz: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f32) as usize)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / SAMPLE_RATE as f32).sin() * 0.4)
            .collect()
    }

    /// A quiet run that fingerprints real audio: the engine side must
    /// produce a well-formed attempt without any network. The Shazam and
    /// AudD parsers are covered by their own modules' fixture tests.
    #[test]
    fn fingerprints_a_clip_of_real_shape() {
        // Chirp: a few tones so every band sees something.
        let mut clip = tone(2.0, 440.0);
        clip.extend(tone(2.0, 1000.0));
        clip.extend(tone(2.0, 3000.0));
        let sig = signature::Signature::from_samples(&clip);
        assert!(sig.peaks() > 0, "a musical clip must pick peaks");
        assert!(sig.duration_ms() >= 5900 && sig.duration_ms() <= 6100);
        let blob = sig.to_binary();
        assert!(
            blob.len() > 56,
            "peaks must serialize: {} bytes",
            blob.len()
        );
    }
}
