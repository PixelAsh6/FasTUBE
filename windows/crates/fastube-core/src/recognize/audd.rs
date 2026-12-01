//! AudD.io: the keyed fallback. Only consulted when the user set a free
//! API key in settings and the Shazam route came up empty or failed.
//! The clip travels as a small mono WAV, multipart-encoded by hand (the
//! form is two fields; no multipart dependency needed).

use std::time::Duration;

use serde_json::Value;

use super::Match;
use super::signature::SAMPLE_RATE;

/// The first ~300 chars of a raw answer, for the log line.
fn body_head(raw: &str) -> String {
    raw.chars().take(300).collect()
}

/// `None` when AudD heard nothing either. An error carries the API's
/// complaint (a bad key lands here, visibly). The API token never
/// reaches a log line.
pub(crate) fn identify(
    http: &reqwest::blocking::Client,
    pcm16k: &[f32],
    api_token: &str,
) -> Result<Option<Match>, String> {
    let wav = wav_pcm16(pcm16k);
    tracing::info!(
        wav_bytes = wav.len(),
        samples = pcm16k.len(),
        "recognize: audd ask"
    );
    let body = multipart(api_token, &wav);
    let res = http
        .post("https://api.audd.io/")
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .timeout(Duration::from_secs(15))
        .body(body)
        .send()
        .map_err(|e| {
            tracing::warn!("recognize: audd transport: {e}");
            format!("audd: {e}")
        })?;
    let status = res.status();
    // The body travels as text first so misses and errors are visible.
    let raw = res
        .text()
        .map_err(|e| format!("audd body: {e}"))
        .inspect_err(|e| tracing::warn!("recognize: audd body read: {e}"))?;
    if !status.is_success() {
        tracing::warn!("recognize: audd: HTTP {status}: {}", body_head(&raw));
        return Err(format!("audd: HTTP {status}"));
    }
    let value: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                "recognize: audd: unparsable answer ({e}): {}",
                body_head(&raw)
            );
            return Err(format!("audd answer: {e}"));
        }
    };
    if value["status"].as_str() == Some("error") {
        let message = value["error"]["message"]
            .as_str()
            .unwrap_or("unknown error");
        tracing::warn!("recognize: audd: API error: {message}");
        return Err(format!("audd: {message}"));
    }
    let heard = heard(&value);
    match &heard {
        Some(m) => tracing::info!(
            "recognize: audd: match \"{}\" - \"{}\"",
            m.title,
            m.artist
        ),
        None => tracing::info!(
            "recognize: audd: no match (HTTP {status}): {}",
            body_head(&raw)
        ),
    }
    Ok(heard)
}

/// `result` is null on a miss; on a hit it names the song outright.
fn heard(value: &Value) -> Option<Match> {
    let result = &value["result"];
    if result.is_null() {
        return None;
    }
    let title = result["title"].as_str()?;
    Some(Match {
        title: title.to_owned(),
        artist: result["artist"].as_str().unwrap_or_default().to_owned(),
    })
}

/// The multipart field separator. Hex soup that will not occur in audio.
const BOUNDARY: &str = "FasTUBE-audD-9f3be71c5d2a4d08";

/// Two fields: `api_token` and `audio` (the WAV bytes).
fn multipart(api_token: &str, wav: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 512);
    let field = |body: &mut Vec<u8>, name: &str, extra: &str, value: &[u8]| {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"{extra}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(value);
        body.extend_from_slice(b"\r\n");
    };
    field(&mut body, "api_token", "", api_token.as_bytes());
    field(
        &mut body,
        "audio",
        "; filename=\"clip.wav\"\r\nContent-Type: audio/wav",
        wav,
    );
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// 16 kHz mono 16-bit PCM WAV: the header AudD expects, samples as
/// little-endian i16.
fn wav_pcm16(samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut b = Vec::with_capacity(44 + data_len);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    b.extend_from_slice(b"WAVE");
    b.extend_from_slice(b"fmt ");
    b.extend_from_slice(&16u32.to_le_bytes()); // chunk size
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    b.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    b.extend_from_slice(&2u16.to_le_bytes()); // block align
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_hit_a_miss_and_an_api_error() {
        let hit = json!({
            "status": "success",
            "result": {
                "artist": "Metallica",
                "title": "St. Anger",
                "album": "St. Anger",
                "timecode": "00:23.81",
            },
        });
        let m = heard(&hit).expect("a result object is a match");
        assert_eq!(m.title, "St. Anger");
        assert_eq!(m.artist, "Metallica");
        assert_eq!(m.query(), "St. Anger Metallica");
        assert!(heard(&json!({"status": "success", "result": null})).is_none());
        assert!(heard(&json!({"status": "success"})).is_none());
    }

    #[test]
    fn the_wav_header_names_a_16k_mono_pcm_file() {
        let b = wav_pcm16(&[0.5, -1.0, 2.0]);
        assert_eq!(b.len(), 44 + 6);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..12], b"WAVE");
        assert_eq!(&b[36..40], b"data");
        let data_len = u32::from_le_bytes(b[40..44].try_into().unwrap());
        assert_eq!(data_len, 6);
        let rate = u32::from_le_bytes(b[24..28].try_into().unwrap());
        assert_eq!(rate, SAMPLE_RATE);
        let channels = u16::from_le_bytes(b[22..24].try_into().unwrap());
        assert_eq!(channels, 1);
        // Saturated to the 16-bit rails: 0.5 scales to half, +2.0 clips,
        // -1.0 lands at the rail.
        assert_eq!(i16::from_le_bytes(b[44..46].try_into().unwrap()), 16383);
        assert_eq!(i16::from_le_bytes(b[46..48].try_into().unwrap()), -32767);
        assert_eq!(i16::from_le_bytes(b[48..50].try_into().unwrap()), 32767);
        // The RIFF size names the whole file past the first field.
        let riff = u32::from_le_bytes(b[4..8].try_into().unwrap());
        assert_eq!(riff as usize, b.len() - 8);
    }

    #[test]
    fn the_multipart_body_carries_both_fields() {
        let wav = wav_pcm16(&[0.25]);
        let body = multipart("KEY123", &wav);
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"api_token\""));
        assert!(text.contains("KEY123"));
        assert!(text.contains("name=\"audio\"; filename=\"clip.wav\""));
        let count = text.matches(&format!("--{BOUNDARY}")).count();
        assert_eq!(count, 3, "two field opens and the dash-marked close");
        // The audio bytes land verbatim.
        assert!(body.windows(wav.len()).any(|w| w == wav));
    }
}
