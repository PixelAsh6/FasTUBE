//! The native fast resolver: one InnerTube `player` round trip that hands
//! back a directly playable m4a stream, plus the seam the resolve engine
//! drives ([`PlayerSource`], [`NativeStream`], [`parse_player_stream`]).
//!
//! The player request uses the TV client context (clientName TVHTML5).
//! That surface still answers with plain `url` fields on its audio
//! formats, which the WEB clients stopped doing long ago: web answers
//! ship `signatureCipher` blobs that need the on-page JavaScript
//! decipher (and the n-challenge rewrite on top) before the URL plays.
//! This milestone does not decipher. Every response that fails to yield
//! a directly playable audio-only m4a - bot-check gate, SABR-only
//! answer, ciphered formats, no m4a rung at all, transport error - is
//! an Err. The engine treats that Err as the silent fallback signal and
//! hands the resolve to the yt-dlp ladder, exactly as it did before
//! this module existed.
//!
//! InnerTube wire knowledge only; nothing here is ported from any
//! extractor project.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::sync::Mutex;

use crate::innertube::Innertube;
use crate::models::{ResolvedAudio, Track};
use crate::{Error, Result};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// One directly playable audio stream lifted from a player response: the
/// picked rung's URL plus the display metadata the engine caches beside
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeStream {
    pub track: Track,
    pub stream_url: String,
    /// Container extension as the mime names it ("m4a" for every rung
    /// this module can pick; the pick is m4a-only by design).
    pub ext: String,
    pub average_bitrate: u64,
}

impl NativeStream {
    /// The engine's cache/playback shape, stamped as fetched right now.
    pub fn into_resolved_audio(self, video_id: &str) -> ResolvedAudio {
        ResolvedAudio {
            video_id: video_id.to_owned(),
            stream_url: self.stream_url,
            ext: self.ext,
            average_bitrate: self.average_bitrate,
            fetched_at_secs: now_secs(),
        }
    }
}

/// The native player attempt, behind a trait so the engine can run the
/// full hybrid resolve in unit tests against a fixture-shaped source:
/// no network, no InnerTube client, no yt-dlp. The engine holds it as
/// `Arc<dyn PlayerSource>`, so the future is boxed by hand instead of
/// pulling in an async-trait dependency.
pub trait PlayerSource: Send + Sync {
    /// One native resolve attempt for `video_id`: Ok when a directly
    /// playable stream came out of the player response, Err when it
    /// left nothing the app can play without deciphering (the engine's
    /// fallback trigger).
    fn player_stream<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NativeStream>> + Send + 'a>>;
}

/// The live source: a shared anonymous InnerTube client plus the
/// parse/pick of this module. The client is shared behind the same tokio
/// mutex pattern the catalog jobs use, so concurrent resolves serialize
/// on one bootstrapped client instead of paying the page fetch per call.
pub struct InnertubePlayer {
    innertube: Arc<Mutex<Innertube>>,
}

impl InnertubePlayer {
    /// Wraps an already-bootstrapped InnerTube client.
    pub fn new(innertube: Arc<Mutex<Innertube>>) -> Self {
        Self { innertube }
    }
}

impl PlayerSource for InnertubePlayer {
    fn player_stream<'a>(
        &'a self,
        video_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NativeStream>> + Send + 'a>> {
        Box::pin(async move {
            let client = self.innertube.lock().await;
            let json = client.player(video_id).await?;
            parse_player_stream(video_id, &json)
        })
    }
}

/// Validates a player response and picks the stream. The gates, in
/// order:
///
/// 1. `playabilityStatus.status` must read `OK` (anything else - the
///    bot-check `LOGIN_REQUIRED`, `ERROR`, age gates - is a fallback
///    signal, with the server's reason carried in the error for the
///    tracing line).
/// 2. `videoDetails` must identify the video (the cache stores this
///    metadata; a response without it would store junk).
/// 3. `streamingData` must hold an audio-only m4a rung with a direct
///    `url` (web-shaped `signatureCipher` rungs and SABR-only answers
///    have none).
///
/// Among the usable rungs, itag 140 (the standard 128 kbps AAC-LC rung)
/// wins when present - a predictable codec/samplerate every decode path
/// here handles - and otherwise the highest average bitrate m4a does.
/// Opus/webm rungs are ignored: symphonia has no opus codec, and the
/// rare videos without an m4a rung resolve through yt-dlp instead,
/// which picks its own fallback rung.
///
/// Pure over the response, so the recorded fixtures pin every gate.
pub fn parse_player_stream(video_id: &str, json: &Value) -> Result<NativeStream> {
    let status = json
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if status != "OK" {
        let reason = json
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("no reason given");
        let message = format!("player response not playable ({status}): {reason}");
        return Err(Error::Extractor(message));
    }
    let details = json
        .get("videoDetails")
        .filter(|d| d.get("videoId").and_then(Value::as_str).is_some())
        .ok_or_else(|| Error::Extractor("player response has no videoDetails".into()))?;
    let mut candidates = Vec::new();
    for key in ["formats", "adaptiveFormats"] {
        let rungs = json
            .pointer("/streamingData")
            .and_then(|sd| sd.get(key))
            .and_then(Value::as_array);
        for rung in rungs.into_iter().flatten() {
            if let Some(picked) = usable_m4a(rung) {
                candidates.push(picked);
            }
        }
    }
    // itag 140 first; among the rest, the highest average bitrate (the
    // plain `bitrate` peak stands in when the average is not worded).
    let (_, picked) = candidates
        .iter()
        .find(|(itag, _)| *itag == 140)
        .or_else(|| candidates.iter().max_by_key(|(_, rung)| rung_bitrate(rung)))
        .ok_or_else(|| {
            Error::Extractor(
                "player response carries no directly playable m4a (ciphered or SABR-only)".into(),
            )
        })?;
    Ok(NativeStream {
        track: Track {
            video_id: details
                .get("videoId")
                .and_then(Value::as_str)
                .unwrap_or(video_id)
                .to_owned(),
            title: details
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            author: details
                .get("author")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            duration_secs: details
                .get("lengthSeconds")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
            thumbnail_url: best_thumbnail(details),
            is_music: false,
            is_episode: false,
            album_id: None,
            artist_id: None,
            album: None,
        },
        stream_url: picked
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        ext: "m4a".to_owned(),
        average_bitrate: rung_bitrate(picked),
    })
}

/// A rung this app can stream as-is: an audio-only m4a mime carrying a
/// direct `url` (web-shaped rungs carry `signatureCipher` and no `url`;
/// video rungs name a video/ mime). Returns (itag, rung) so the pick can
/// apply the itag preference without re-reading the mime.
fn usable_m4a(rung: &Value) -> Option<(u64, &Value)> {
    let mime = rung.get("mimeType").and_then(Value::as_str)?;
    if !mime.starts_with("audio/mp4") {
        return None;
    }
    let url = rung.get("url").and_then(Value::as_str)?;
    if url.is_empty() {
        return None;
    }
    let itag = rung.get("itag").and_then(Value::as_u64)?;
    Some((itag, rung))
}

/// The rung's bitrate as a ranking number: the average when worded,
/// else the peak, else zero.
fn rung_bitrate(rung: &Value) -> u64 {
    rung.get("averageBitrate")
        .or_else(|| rung.get("bitrate"))
        .and_then(Value::as_u64)
        .unwrap_or_default()
}

/// The largest cover URL worded in `videoDetails` (widths rank the
/// entries; a width-less entry still outranks nothing).
fn best_thumbnail(details: &Value) -> Option<String> {
    let thumbs = details.pointer("/thumbnail/thumbnails")?.as_array()?;
    thumbs
        .iter()
        .filter_map(|t| {
            Some((
                t.get("width").and_then(Value::as_u64).unwrap_or(0),
                t.get("url")?.as_str()?.to_owned(),
            ))
        })
        .max_by_key(|(width, _)| *width)
        .map(|(_, url)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let raw: &[u8] = match name {
            "ok" => include_bytes!("../tests/fixtures/innertube_player_ok.json"),
            "playability_error" => {
                include_bytes!("../tests/fixtures/innertube_player_playability_error.json")
            }
            "signature_cipher" => {
                include_bytes!("../tests/fixtures/innertube_player_signature_cipher.json")
            }
            "sabr" => include_bytes!("../tests/fixtures/innertube_player_sabr.json"),
            other => panic!("unknown fixture name: {other}"),
        };
        serde_json::from_slice(raw).expect("fixture json")
    }

    /// The OK + progressive-m4a fixture: itag 140 wins over the higher
    /// bitrate 141 rung (the deliberate codec-compatibility preference),
    /// progressive video rungs and the opus rung are ignored, and the
    /// metadata rides along for the cache.
    #[test]
    fn ok_fixture_picks_itag_140() {
        let json = fixture("ok");
        let stream = parse_player_stream("dQw4w9WgXcQ", &json).expect("usable response");
        assert!(
            stream.stream_url.contains("itag=140"),
            "picked: {}",
            stream.stream_url
        );
        assert_eq!(stream.ext, "m4a");
        assert_eq!(stream.average_bitrate, 129_496, "the 140 rung's average");
        assert_eq!(stream.track.video_id, "dQw4w9WgXcQ");
        assert_eq!(stream.track.title, "Never Gonna Give You Up");
        assert_eq!(stream.track.author, "Rick Astley");
        assert_eq!(stream.track.duration_secs, 213);
        assert_eq!(
            stream.track.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg"),
            "the largest worded cover"
        );
    }

    /// The conversion stamps the engine/cache shape: url, ext and
    /// bitrate carried, freshness recorded, video id from the caller.
    #[test]
    fn native_stream_converts_to_resolved_audio() {
        let json = fixture("ok");
        let stream = parse_player_stream("dQw4w9WgXcQ", &json).expect("usable response");
        let audio = stream.into_resolved_audio("dQw4w9WgXcQ");
        assert_eq!(audio.video_id, "dQw4w9WgXcQ");
        assert_eq!(audio.ext, "m4a");
        assert_eq!(audio.average_bitrate, 129_496);
        assert!(audio.stream_url.contains("itag=140"));
        assert!(audio.fetched_at_secs > 0, "freshness stamped");
    }

    /// The bot-check answer: NOT OK status, nothing playable, the
    /// reason named so the fallback tracing line carries it.
    #[test]
    fn playability_error_is_the_fallback_signal() {
        let json = fixture("playability_error");
        let err = parse_player_stream("dQw4w9WgXcQ", &json)
            .unwrap_err()
            .to_string();
        assert!(err.contains("LOGIN_REQUIRED"), "got: {err}");
        assert!(err.contains("not a bot"), "got: {err}");
    }

    /// The web-shaped answer: every m4a rung ciphered (signatureCipher,
    /// no url). Unusable without the decipher, so it is a fallback
    /// signal too.
    #[test]
    fn signature_cipher_only_is_the_fallback_signal() {
        let json = fixture("signature_cipher");
        let err = parse_player_stream("dQw4w9WgXcQ", &json)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no directly playable m4a"), "got: {err}");
    }

    /// The SABR-only answer: OK status, metadata, but the stream is a
    /// server-side ABR session URL with no per-rung URLs at all.
    #[test]
    fn sabr_only_is_the_fallback_signal() {
        let json = fixture("sabr");
        let err = parse_player_stream("dQw4w9WgXcQ", &json)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no directly playable m4a"), "got: {err}");
    }

    /// A response with neither playability status nor videoDetails (a
    /// reshaped or empty body) is unusable, never a panic.
    #[test]
    fn empty_response_is_the_fallback_signal() {
        let err = parse_player_stream("dQw4w9WgXcQ", &serde_json::json!({}))
            .unwrap_err()
            .to_string();
        assert!(err.contains("not playable"), "got: {err}");
        let no_details = serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "adaptiveFormats": [
                { "itag": 140, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                  "averageBitrate": 129496, "url": "https://x/140" }
            ]}
        });
        let err = parse_player_stream("dQw4w9WgXcQ", &no_details)
            .unwrap_err()
            .to_string();
        assert!(err.contains("videoDetails"), "got: {err}");
    }

    /// itag preference degrades gracefully: without a 140 rung the best
    /// remaining m4a wins by average bitrate.
    #[test]
    fn without_itag_140_the_best_bitrate_wins() {
        let json = serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "videoId": "dQw4w9WgXcQ", "title": "T", "author": "A",
                "lengthSeconds": "10" },
            "streamingData": { "adaptiveFormats": [
                { "itag": 139, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                  "averageBitrate": 49_000, "url": "https://x/139" },
                { "itag": 141, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                  "bitrate": 256_000, "averageBitrate": 255_000, "url": "https://x/141" },
                { "itag": 251, "mimeType": "audio/webm; codecs=\"opus\"",
                  "averageBitrate": 130_000, "url": "https://x/251" }
            ]}
        });
        let stream = parse_player_stream("dQw4w9WgXcQ", &json).expect("usable response");
        assert!(
            stream.stream_url.ends_with("/141"),
            "picked: {}",
            stream.stream_url
        );
        assert_eq!(stream.average_bitrate, 255_000);
    }
}
