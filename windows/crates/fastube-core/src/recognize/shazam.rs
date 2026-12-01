//! The match endpoint Shazam's own Android client posts signatures to
//! (unofficial, no key): the blob rides inside a small JSON envelope as
//! a base64 data URI, and the answer carries a `track` object when the
//! fingerprint hit. The endpoint's shape (URL, envelope fields, the
//! stock Android user agent it answers) follows the protocol the
//! open-source clients document; this client is fresh code. LIVE-CHECK:
//! the URL and envelope pass one live recognition run before release.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::Match;
use super::signature::Signature;

/// What a real Android device sends; the endpoint answers it without a key.
const USER_AGENT: &str = "Dalvik/2.1.0 (Linux; U; Android 6.0.1; SM-G920F Build/MMB29K)";

/// Some servers are picky about a locale line on this route.
const CONTENT_LANGUAGE: &str = "en_US";

/// The first ~300 chars of a raw answer, for the log line (char-boundary
/// safe; the endpoint's answers are UTF-8 JSON).
fn body_head(raw: &str) -> String {
    raw.chars().take(300).collect()
}

/// `None` when the endpoint knew no song like it.
pub(crate) fn identify(
    http: &reqwest::blocking::Client,
    sig: &Signature,
) -> Result<Option<Match>, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let blob = sig.to_binary();
    let url = format!(
        "https://amp.shazam.com/discovery/v5/en/US/android/-/tag/{}/{}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3",
        tag_id(true),
        tag_id(false)
    );
    tracing::info!(
        blob_bytes = blob.len(),
        samples = sig.sample_count(),
        samplems = sig.duration_ms(),
        url = %url,
        "recognize: shazam ask"
    );
    let body = json!({
        "geolocation": { "altitude": 300, "latitude": 45, "longitude": 2 },
        "signature": {
            "samplems": sig.duration_ms(),
            "timestamp": now,
            "uri": sig.to_uri(),
        },
        "timestamp": now,
        "timezone": "Europe/Paris",
    });
    let res = http
        .post(url)
        .header("User-Agent", USER_AGENT)
        .header("Content-Language", CONTENT_LANGUAGE)
        .timeout(Duration::from_secs(8))
        .json(&body)
        .send()
        .map_err(|e| {
            tracing::warn!("recognize: shazam transport: {e}");
            format!("shazam: {e}")
        })?;
    let status = res.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        tracing::warn!("recognize: shazam: HTTP 429 (rate limited)");
        return Err("shazam: rate limited".to_owned());
    }
    // The body travels as text first so a miss, an error and a match are
    // equally visible in the log.
    let raw = res
        .text()
        .map_err(|e| format!("shazam body: {e}"))
        .inspect_err(|e| tracing::warn!("recognize: shazam body read: {e}"))?;
    if !status.is_success() {
        tracing::warn!("recognize: shazam: HTTP {status}: {}", body_head(&raw));
        return Err(format!("shazam: HTTP {status}"));
    }
    let value: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                "recognize: shazam: unparsable answer ({e}): {}",
                body_head(&raw)
            );
            return Err(format!("shazam answer: {e}"));
        }
    };
    let heard = heard(&value);
    match &heard {
        Some(m) => tracing::info!(
            "recognize: shazam: match \"{}\" - \"{}\"",
            m.title,
            m.artist
        ),
        None => tracing::info!(
            "recognize: shazam: no match (HTTP {status}): {}",
            body_head(&raw)
        ),
    }
    Ok(heard)
}

/// The `track` object is the verdict: a title means a match. `subtitle`
/// carries the artist line.
fn heard(value: &Value) -> Option<Match> {
    let track = &value["track"];
    let title = track["title"].as_str()?;
    Some(Match {
        title: title.to_owned(),
        artist: track["subtitle"].as_str().unwrap_or_default().to_owned(),
    })
}

/// A tag id for the URL: two fresh 8-4-4-4-12 hex strings per attempt
/// (the route takes a device tag and a request id; the reference client
/// sends the first uppercase and the second lowercase). Version 4 bits
/// set, uniqueness from the clock and a process counter - no uuid
/// dependency.
fn tag_id(uppercase: bool) -> String {
    static TICK: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = TICK.fetch_add(1, Ordering::Relaxed);
    let high = nanos;
    let low = nanos.rotate_left(17) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut bits = [0u8; 16];
    bits[0..8].copy_from_slice(&high.to_le_bytes());
    bits[8..16].copy_from_slice(&low.to_le_bytes());
    bits[6] = (bits[6] & 0x0f) | 0x40; // version 4
    bits[8] = (bits[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex = if uppercase {
        bits.iter().map(|b| format!("{b:02X}")).collect::<String>()
    } else {
        bits.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_track_or_none() {
        let hit = json!({
            "matches": [{"offset": 12}],
            "status": "done",
            "track": {"title": "St. Anger", "subtitle": "Metallica"},
        });
        let m = heard(&hit).expect("a track is a match");
        assert_eq!(m.title, "St. Anger");
        assert_eq!(m.artist, "Metallica");
        assert_eq!(m.query(), "St. Anger Metallica");
        // No track: the endpoint answered, but knows nothing.
        assert!(heard(&json!({"matches": [], "retryms": 6000})).is_none());
        // A malformed track is no match either.
        assert!(heard(&json!({"track": {"subtitle": "only a name"}})).is_none());
    }

    #[test]
    fn tag_ids_have_the_uuid_shape_and_differ() {
        let a = tag_id(true);
        let b = tag_id(false);
        let shape = |id: &str| {
            let parts: Vec<_> = id.split('-').map(str::len).collect();
            parts == vec![8, 4, 4, 4, 12] && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        };
        assert!(shape(&a) && shape(&b), "{a} / {b}");
        assert_ne!(a, b, "two ids in one URL must differ");
        // The reference client sends the device tag uppercase, the
        // request id lowercase.
        assert!(a.chars().any(|c| c.is_ascii_uppercase()));
        assert!(b.chars().all(|c| !c.is_ascii_uppercase()));
        // Version 4 in the third group's head, variant bits in the fourth.
        let c = tag_id(true);
        assert!(c.split('-').nth(2).unwrap().starts_with('4'));
        let variant_head = u8::from_str_radix(&c.split('-').nth(3).unwrap()[..1], 16).unwrap();
        assert_eq!(variant_head & 0xC, 0x8);
    }
}
