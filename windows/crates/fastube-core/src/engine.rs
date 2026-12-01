//! The resolve engine: managed yt-dlp (official release, SHA-256 verified,
//! 7-day refresh), optional QuickJS runtime, client-ladder resolve with a
//! watchdog, m4a-preferred format pick, and the resolve cache wired in
//! front. The resolve path is a port of TubeFast's extractor; the tool
//! manager around it is fresh.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cache::ResolveCache;
use crate::innertube::Innertube;
use crate::models::{ResolvedAudio, Track};
use crate::resolver::{InnertubePlayer, PlayerSource};
use crate::{Error, Result};

/// Stream URLs handed out by YouTube are valid for hours; resolving costs a
/// full yt-dlp round-trip, so we trust them for half an hour.
pub const STREAM_TTL_SECS: u64 = 30 * 60;

/// A yt-dlp binary older than this gets refreshed from the official release.
const YTDLP_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// One resolve attempt gets this long before its process tree is killed.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(90);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const YTDLP_RELEASES_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";

#[cfg(windows)]
const YTDLP_NAME: &str = "yt-dlp.exe";
#[cfg(not(windows))]
const YTDLP_NAME: &str = "yt-dlp";

#[cfg(windows)]
const QJS_NAME: &str = "qjs.exe";
#[cfg(not(windows))]
const QJS_NAME: &str = "qjs";

/// A JavaScript runtime yt-dlp can use for its EJS challenge solver: the
/// yt-dlp runtime name plus the executable path.
#[derive(Debug, Clone)]
pub struct JsRuntime {
    /// yt-dlp's runtime name: `quickjs` or `node`.
    pub kind: &'static str,
    pub path: PathBuf,
}

/// Which tools the engine ended up running on, for logs and the play spike.
#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub ytdlp_path: PathBuf,
    /// True when `open` downloaded the yt-dlp binary during this process.
    pub ytdlp_downloaded_now: bool,
    /// Release tag of the downloaded binary, when it was downloaded now.
    pub ytdlp_version: Option<String>,
    /// QuickJS runtime, when found (the M2 spike prints it). The runtime
    /// actually passed to yt-dlp is [`ToolStatus::js_runtime`].
    pub qjs_path: Option<PathBuf>,
    /// The runtime passed as `--js-runtimes` (QuickJS when present, else
    /// Node). yt-dlp's own default is Deno, which is rarely installed;
    /// with no runtime at all, YouTube's n-challenge solving fails and
    /// formats go missing - invisibly for anonymous resolves (HLS
    /// fallbacks remain), fatally for cookie'd resolves where the
    /// account's SABR experiment strips every fallback.
    pub js_runtime: Option<JsRuntime>,
}

/// yt-dlp subprocess engine. Hides binary management, argument building,
/// JSON parsing, format picking, and the resolve cache. The hybrid resolve
/// seam lives in [`Engine::resolve_with_cookie`]: the native InnerTube
/// player attempt ([`PlayerSource`]) runs first, and every miss hands the
/// resolve to the yt-dlp ladder untouched. One store backs both paths.
pub struct Engine {
    tools: ToolStatus,
    data_dir: PathBuf,
    cache: Mutex<ResolveCache>,
    /// The native fast path; None only when its HTTP client could not be
    /// built (then every resolve takes yt-dlp, as before this field), or
    /// in test constructors that hand their own source in.
    native: Option<Arc<dyn PlayerSource>>,
}

impl Engine {
    /// Opens the data dir (`<data_local>/FasTUBE-rework`), makes sure a
    /// usable yt-dlp exists (download if needed), opens the resolve cache,
    /// and boots the native player source on its own InnerTube client.
    pub async fn open() -> Result<Self> {
        let data_dir = data_dir();
        std::fs::create_dir_all(data_dir.join("tools"))?;
        std::fs::create_dir_all(data_dir.join("cache"))?;
        let tools = ensure_tools(&data_dir).await?;
        let cache = ResolveCache::open(data_dir.join("cache").join("resolve.db"))?;
        let native = native_player_source().await;
        Ok(Self {
            tools,
            data_dir,
            cache: Mutex::new(cache),
            native,
        })
    }

    /// Test constructor: explicit tools, cache and native source, no
    /// downloads, no lookups. `native` may be a fixture-shaped stub (see
    /// resolver's [`PlayerSource`]); None runs the engine yt-dlp-only.
    #[cfg(test)]
    pub(crate) fn with_parts(
        tools: ToolStatus,
        data_dir: PathBuf,
        cache: ResolveCache,
        native: Option<Arc<dyn PlayerSource>>,
    ) -> Self {
        Self {
            tools,
            data_dir,
            cache: Mutex::new(cache),
            native,
        }
    }

    /// The tools this engine runs on (paths, downloaded-now flag, runtime).
    pub fn tool_status(&self) -> &ToolStatus {
        &self.tools
    }

    /// The data dir this engine works in (tools, cache, per-call jars).
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Empties the resolve cache (the settings page's cache-management
    /// button). Resolves afterward start from the network and refill
    /// the table as they run.
    pub fn clear_resolve_cache(&self) -> Result<()> {
        let guard = self.cache.lock().expect("cache mutex poisoned");
        guard.clear()
    }

    /// Resolves a video anonymously, through the resolve cache.
    pub async fn resolve(&self, video_id: &str) -> Result<(Track, ResolvedAudio)> {
        self.resolve_with_cookie(video_id, None).await
    }

    /// Resolve with an optional raw cookie header ("name=value; name=value").
    /// This is the one resolve entry the app drives. Order:
    ///
    /// 1. the shared 30-minute resolve cache (both paths store into it,
    ///    whichever won; cache hits log `path = cache`);
    /// 2. the native InnerTube player attempt, anonymous - a miss is
    ///    silent (bot-check gate, SABR-only answer, ciphered-only
    ///    formats, no m4a rung, transport error) and falls through;
    /// 3. the yt-dlp client ladder, unchanged, carrying the cookie when
    ///    one was handed in.
    ///
    /// The header lands in a Netscape jar with a unique name in the data
    /// dir, passed via `--cookies`; the jar is deleted on every exit path
    /// (M3 sign-in builds on this hook). Cookie resolves skip the cache
    /// read so a fresh resolve actually resolves: an anonymous (or
    /// expired) entry must never stand in for the authenticated answer.
    /// The native attempt still runs for them - its result is anonymous
    /// by construction and stores like one; the cookie only shapes the
    /// yt-dlp fallback.
    pub async fn resolve_with_cookie(
        &self,
        video_id: &str,
        cookie: Option<&str>,
    ) -> Result<(Track, ResolvedAudio)> {
        let started = Instant::now();
        validate_video_id(video_id)?;
        let cached = if cookie.is_none() {
            let guard = self.cache.lock().expect("cache mutex poisoned");
            guard.get(video_id, STREAM_TTL_SECS)?
        } else {
            None
        };
        if let Some(hit) = cached {
            resolve_line(video_id, "cache", started);
            return Ok(hit);
        }
        if let Some(native) = &self.native {
            match native.player_stream(video_id).await {
                Ok(stream) => {
                    let track = stream.track.clone();
                    let audio = stream.into_resolved_audio(video_id);
                    self.cache
                        .lock()
                        .expect("cache mutex poisoned")
                        .put(&track, &audio)?;
                    resolve_line(video_id, "native", started);
                    return Ok((track, audio));
                }
                Err(miss) => {
                    tracing::info!(
                        video_id,
                        reason = %miss,
                        "resolve: native player missed; using yt-dlp"
                    );
                }
            }
        }
        let jar = match cookie {
            Some(header) => Some(write_cookie_jar(&self.data_dir, header)?),
            None => None,
        };
        let outcome = self.resolve_inner(video_id, jar.as_deref()).await;
        if let Some(j) = &jar {
            let _ = std::fs::remove_file(j);
        }
        match outcome {
            Ok(pair) => {
                if jar.is_none() {
                    self.cache
                        .lock()
                        .expect("cache mutex poisoned")
                        .put(&pair.0, &pair.1)?;
                }
                resolve_line(video_id, "ytdlp", started);
                Ok(pair)
            }
            Err(e) => {
                tracing::info!(
                    video_id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    error = %e,
                    "resolve: failed on every path"
                );
                Err(e)
            }
        }
    }

    /// Client ladder: default clients first; on YouTube's bot-check
    /// ("Sign in to confirm..."), retry through clients that still pass
    /// without cookies. Cached results skip the ladder entirely.
    async fn resolve_inner(
        &self,
        video_id: &str,
        jar: Option<&Path>,
    ) -> Result<(Track, ResolvedAudio)> {
        let url = format!("https://www.youtube.com/watch?v={video_id}");
        let mut last_error: Option<Error> = None;
        for client in [
            "",
            "youtube:player_client=android",
            "youtube:player_client=tv",
        ] {
            let label = if client.is_empty() { "default" } else { client };
            let mut args = vec!["--no-playlist".into(), "--dump-single-json".into()];
            if !client.is_empty() {
                args.push("--extractor-args".into());
                args.push(client.into());
            }
            if let Some(j) = jar {
                args.push("--cookies".into());
                args.push(j.to_string_lossy().into_owned());
            }
            if let Some(rt) = &self.tools.js_runtime {
                args.push("--js-runtimes".into());
                args.push(format!("{}:{}", rt.kind, rt.path.display()));
            }
            args.push(url.clone());

            tracing::info!(client = label, "resolve: attempt");
            let json = match self.run_json(&args).await {
                Ok(json) => json,
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("Sign in to confirm") {
                        tracing::warn!(client = label, "bot-check hit; trying next client");
                        last_error = Some(Error::Extractor(
                            "YouTube is asking for a sign-in check (bot protection). Trying other clients...".into(),
                        ));
                        continue;
                    }
                    tracing::warn!(client = label, error = %e, "resolve attempt failed");
                    last_error = Some(e);
                    continue;
                }
            };
            let Some(track) = track_from_json(&json) else {
                last_error = Some(Error::Extractor("no metadata in resolve output".into()));
                continue;
            };
            let audio = match best_audio(&json, video_id) {
                Ok(a) => a,
                Err(e) => {
                    last_error = Some(e);
                    continue;
                }
            };
            tracing::info!(client = label, "resolve: success");
            return Ok((track, audio));
        }
        Err(last_error.unwrap_or_else(|| Error::Extractor("all resolve attempts failed".into())))
    }

    async fn run_json(&self, args: &[String]) -> Result<Value> {
        let mut cmd = tokio::process::Command::new(&self.tools.ytdlp_path);
        cmd.arg("--no-warnings").args(args);
        cmd.stdin(std::process::Stdio::null());
        // tokio only captures what is explicitly piped (unlike std's
        // output()); without this the JSON lands on the app's console.
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        // If the watchdog fires, the dropped child handle kills yt-dlp at
        // once; kill_process_tree is the tree-wide belt-and-braces pass.
        cmd.kill_on_drop(true);
        // No console window pops up over the app when yt-dlp runs.
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let child = cmd
            .spawn()
            .map_err(|e| Error::Extractor(format!("spawn: {e}")))?;
        let pid = child.id();
        let waited = tokio::time::timeout(RESOLVE_TIMEOUT, child.wait_with_output()).await;
        match waited {
            Ok(res) => {
                let out = res.map_err(|e| Error::Extractor(format!("wait: {e}")))?;
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr);
                    debug_log_stderr(&err);
                    let msg = err
                        .lines()
                        .rev()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("yt-dlp failed");
                    return Err(Error::Extractor(msg.to_string()));
                }
                serde_json::from_slice(&out.stdout)
                    .map_err(|e| Error::Extractor(format!("parse: {e}")))
            }
            Err(_) => {
                kill_process_tree(pid);
                Err(Error::Extractor(format!(
                    "resolve timed out after {}s",
                    RESOLVE_TIMEOUT.as_secs()
                )))
            }
        }
    }
}

fn data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("FasTUBE-rework")
}

/// The live native player source, on its own anonymous InnerTube client
/// (one page bootstrap here; the config refresh keeps it warm for hours).
/// A client-build failure is non-fatal: the engine runs yt-dlp-only and
/// every resolve logs its fallback path as before this existed.
async fn native_player_source() -> Option<Arc<dyn PlayerSource>> {
    let http = reqwest::Client::builder()
        .user_agent(concat!("FasTUBE/", env!("CARGO_PKG_VERSION")))
        .build();
    match http {
        Ok(http) => {
            let innertube = Innertube::new(http).await;
            Some(Arc::new(InnertubePlayer::new(Arc::new(
                tokio::sync::Mutex::new(innertube),
            ))))
        }
        Err(e) => {
            tracing::warn!(error = %e, "native resolver: http client failed; yt-dlp only");
            None
        }
    }
}

/// The one tracing line per completed resolve, naming the path that won
/// and how long the whole resolve took (`path = native | ytdlp | cache`).
/// Ids and error reasons only - never cookies, never stream URLs.
fn resolve_line(video_id: &str, path: &str, started: Instant) {
    tracing::info!(
        video_id,
        path,
        duration_ms = started.elapsed().as_millis() as u64,
        "resolve complete"
    );
}

/// Debug aid (FASTUBE_DEBUG=1): on a failed yt-dlp run, the tail of its
/// stderr goes to stderr, so the ladder's eaten messages stay visible.
/// yt-dlp's diagnostics name clients and errors, never cookie values.
fn debug_log_stderr(stderr: &str) {
    if std::env::var("FASTUBE_DEBUG").as_deref() != Ok("1") {
        return;
    }
    let tail: String = stderr
        .chars()
        .rev()
        .take(600)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    eprintln!("yt-dlp stderr tail: {tail}");
}

/// Tool manager: pick the freshest yt-dlp from the lookup order
/// (FASTUBE_YTDLP, `<exe dir>/tools`, `<cwd>/tools`, data dir `tools`),
/// refresh from the official GitHub release when nothing fresh exists, and
/// keep using a stale binary (with a warning) when the download fails.
async fn ensure_tools(data_dir: &Path) -> Result<ToolStatus> {
    let tools_dir = data_dir.join("tools");
    let runtime = locate_js_runtime(&tools_dir);
    match &runtime {
        Some(rt) => tracing::info!(kind = rt.kind, path = %rt.path.display(), "js runtime found"),
        None => tracing::info!("js runtime: yt-dlp default (no qjs or node found)"),
    }
    let qjs = runtime
        .as_ref()
        .filter(|rt| rt.kind == "quickjs")
        .map(|rt| rt.path.clone());

    let data_copy = tools_dir.join(YTDLP_NAME);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("FASTUBE_YTDLP") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("tools").join(YTDLP_NAME));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("tools").join(YTDLP_NAME));
    }
    candidates.push(data_copy.clone());

    let mut fallback: Option<PathBuf> = None;
    for cand in &candidates {
        if !cand.is_file() {
            continue;
        }
        if fallback.is_none() {
            fallback = Some(cand.clone());
        }
        if binary_is_fresh(cand) {
            tracing::info!(path = %cand.display(), "yt-dlp: using existing binary");
            return Ok(ToolStatus {
                ytdlp_path: cand.clone(),
                ytdlp_downloaded_now: false,
                ytdlp_version: None,
                qjs_path: qjs,
                js_runtime: runtime,
            });
        }
    }

    match download_ytdlp(&data_copy).await {
        Ok(tag) => {
            tracing::info!(version = %tag, path = %data_copy.display(), "yt-dlp: downloaded fresh release");
            Ok(ToolStatus {
                ytdlp_path: data_copy,
                ytdlp_downloaded_now: true,
                ytdlp_version: Some(tag),
                qjs_path: qjs,
                js_runtime: runtime,
            })
        }
        Err(e) => match fallback {
            Some(p) => {
                tracing::warn!(error = %e, path = %p.display(), "yt-dlp refresh failed; keeping existing binary");
                Ok(ToolStatus {
                    ytdlp_path: p,
                    ytdlp_downloaded_now: false,
                    ytdlp_version: None,
                    qjs_path: qjs,
                    js_runtime: runtime,
                })
            }
            None => Err(Error::YtDlpNotFound(format!(
                "no yt-dlp on disk and download failed: {e}"
            ))),
        },
    }
}

/// Fresh means modified within the last 7 days. A future mtime (clock skew)
/// counts as fresh so we never fight the clock.
fn binary_is_fresh(path: &Path) -> bool {
    let Ok(mtime) = std::fs::metadata(path).and_then(|m| m.modified()) else {
        return false;
    };
    match SystemTime::now().duration_since(mtime) {
        Ok(age) => age < YTDLP_MAX_AGE,
        Err(_) => true,
    }
}

/// Downloads the latest official release asset, verifies its SHA-256 against
/// the release's `digest` field, and installs it atomically (.part + rename).
/// Returns the release tag.
async fn download_ytdlp(dest: &Path) -> Result<String> {
    let client = reqwest::Client::builder()
        .user_agent("FasTUBE/0.1")
        .build()
        .map_err(|e| Error::Extractor(format!("http client: {e}")))?;
    let release: Value = client
        .get(YTDLP_RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| Error::Extractor(format!("release lookup: {e}")))?
        .error_for_status()
        .map_err(|e| Error::Extractor(format!("release lookup: {e}")))?
        .json()
        .await
        .map_err(|e| Error::Extractor(format!("release parse: {e}")))?;
    let assets = release
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Extractor("release has no assets".into()))?;
    let asset = assets
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str) == Some(YTDLP_NAME))
        .ok_or_else(|| Error::Extractor("release has no yt-dlp asset".into()))?;
    let url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Extractor("asset has no download url".into()))?;
    let expected = asset
        .get("digest")
        .and_then(Value::as_str)
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or_else(|| Error::Extractor("asset digest missing or not sha256".into()))?;
    let bytes = client
        .get(url)
        .send()
        .await
        .map_err(|e| Error::Extractor(format!("download: {e}")))?
        .error_for_status()
        .map_err(|e| Error::Extractor(format!("download: {e}")))?
        .bytes()
        .await
        .map_err(|e| Error::Extractor(format!("download: {e}")))?;
    let got_hex: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !got_hex.eq_ignore_ascii_case(expected) {
        return Err(Error::Extractor(format!(
            "yt-dlp sha256 mismatch: expected {expected}, got {got_hex}"
        )));
    }
    let part = dest.with_file_name(format!("{YTDLP_NAME}.part"));
    std::fs::write(&part, &bytes)?;
    std::fs::rename(&part, dest)?;
    Ok(release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

#[cfg(windows)]
const NODE_NAME: &str = "node.exe";
#[cfg(not(windows))]
const NODE_NAME: &str = "node";

/// Locates a JS runtime for yt-dlp's EJS challenge solver: QuickJS first
/// (the engine's bundled preference), then Node. Lookup per runtime: the
/// dedicated env var (FASTUBE_QJS / FASTUBE_NODE), `<exe dir>/tools`,
/// `<cwd>/tools`, data dir `tools`; Node additionally falls back to PATH.
/// None means yt-dlp runs with its own default (Deno), which must be
/// installed system-wide or challenge solving fails and formats go
/// missing. A located-but-too-old Node fails at resolve time inside
/// yt-dlp, whose error the ladder surfaces.
fn locate_js_runtime(tools_dir: &Path) -> Option<JsRuntime> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("tools"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("tools"));
    }
    dirs.push(tools_dir.to_path_buf());

    if let Ok(p) = std::env::var("FASTUBE_QJS") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(JsRuntime {
                kind: "quickjs",
                path: p,
            });
        }
    }
    if let Some(p) = dirs.iter().map(|d| d.join(QJS_NAME)).find(|p| p.is_file()) {
        return Some(JsRuntime {
            kind: "quickjs",
            path: p,
        });
    }
    if let Ok(p) = std::env::var("FASTUBE_NODE") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(JsRuntime {
                kind: "node",
                path: p,
            });
        }
    }
    if let Some(p) = dirs.iter().map(|d| d.join(NODE_NAME)).find(|p| p.is_file()) {
        return Some(JsRuntime {
            kind: "node",
            path: p,
        });
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(NODE_NAME))
        .find(|p| p.is_file())
        .map(|path| JsRuntime { kind: "node", path })
}

/// Best effort: on Windows `taskkill /T` walks the tree; elsewhere a plain
/// kill (the watchdog's kill_on_drop already stopped the root process).
fn kill_process_tree(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn validate_video_id(id: &str) -> Result<()> {
    let ok = id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::Extractor(format!("invalid video id: {id}")))
    }
}

/// Flat-playlist entries and full video JSON share a subset of fields; the
/// resolve output uses the same fields, so one parser covers both.
fn track_from_json(v: &Value) -> Option<Track> {
    let video_id = v.get("id").and_then(Value::as_str)?.to_string();
    Some(Track {
        title: v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        author: v
            .get("channel")
            .or_else(|| v.get("uploader"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        duration_secs: v
            .get("duration")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        thumbnail_url: thumbnail_url(v),
        video_id,
        is_music: false,
        is_episode: false,
        album_id: None,
        artist_id: None,
        album: None,
    })
}

fn thumbnail_url(v: &Value) -> Option<String> {
    v.get("thumbnail")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            v.get("thumbnails")
                .and_then(Value::as_array)
                .and_then(|ts| ts.last())
                .and_then(|t| t.get("url"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
}

/// Picks the best audio-only format (highest average bitrate), falling back
/// to any format that carries audio.
fn best_audio(json: &Value, video_id: &str) -> Result<ResolvedAudio> {
    let formats = json
        .get("formats")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::Extractor("no formats in resolve output".into()))?;

    let score = |f: &Value| -> f64 {
        f.get("abr")
            .or_else(|| f.get("tbr"))
            .and_then(Value::as_f64)
            .unwrap_or_default()
    };
    let has_audio = |f: &Value| {
        f.get("acodec")
            .and_then(Value::as_str)
            .is_some_and(|c| c != "none")
    };
    let audio_only =
        |f: &Value| has_audio(f) && f.get("vcodec").and_then(Value::as_str) == Some("none");
    // symphonia has no opus codec: prefer m4a/AAC for streaming, fall back
    // to any audio-only format (rare videos without an m4a variant).
    let is_m4a = |f: &Value| f.get("ext").and_then(Value::as_str) == Some("m4a");

    let pick = formats
        .iter()
        .filter(|f| audio_only(f) && is_m4a(f))
        .max_by(|a, b| score(a).total_cmp(&score(b)))
        .or_else(|| {
            formats
                .iter()
                .filter(|f| audio_only(f))
                .max_by(|a, b| score(a).total_cmp(&score(b)))
        })
        .or_else(|| {
            formats
                .iter()
                .filter(|f| has_audio(f))
                .max_by(|a, b| score(a).total_cmp(&score(b)))
        })
        .ok_or_else(|| Error::Extractor("no audio format found".into()))?;

    let bitrate = |key: &str| pick.get(key).and_then(Value::as_f64).unwrap_or_default();
    Ok(ResolvedAudio {
        stream_url: pick
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Extractor("format has no url".into()))?
            .to_string(),
        ext: pick
            .get("ext")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        average_bitrate: bitrate("abr").max(bitrate("tbr")) as u64,
        video_id: video_id.to_string(),
        fetched_at_secs: now_secs(),
    })
}

/// Parses a raw Cookie header into (name, value) pairs. Pairs without "=" or
/// with characters the Netscape format cannot carry are dropped.
fn parse_cookie_header(header: &str) -> Vec<(String, String)> {
    header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            let name = name.trim().to_string();
            let value = value.trim().to_string();
            if name.is_empty()
                || name.contains(['\t', '\n', '\r'])
                || value.contains(['\t', '\n', '\r'])
            {
                return None;
            }
            Some((name, value))
        })
        .collect()
}

/// Writes the cookie pairs as a Netscape jar with a unique name in the data
/// dir. Session-scoped (expiry 0), YouTube domain, path /, secure.
fn write_cookie_jar(dir: &Path, header: &str) -> Result<PathBuf> {
    let pairs = parse_cookie_header(header);
    if pairs.is_empty() {
        return Err(Error::Extractor(
            "cookie string had no name=value pairs".into(),
        ));
    }
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("cookies-{pid}-{nanos}.jar"));
    let mut body =
        String::from("# Netscape HTTP Cookie File\n# Written by FasTUBE; safe to delete.\n");
    for (name, value) in &pairs {
        body.push_str(".youtube.com\tTRUE\t/\tTRUE\t0\t");
        body.push_str(name);
        body.push('\t');
        body.push_str(value);
        body.push('\n');
    }
    std::fs::write(&path, &body)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolver::NativeStream;
    use serde_json::json;
    use std::future::Future;
    use std::pin::Pin;

    /// A fixture-shaped native source for the hybrid tests: Ok when a
    /// stream url is set, Err with the given reason otherwise. Counts the
    /// attempts so tests can pin that the cache, not the source, answers
    /// the second resolve.
    struct StubPlayer {
        stream_url: Option<String>,
        reason: &'static str,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl StubPlayer {
        fn ok(stream_url: &str) -> Self {
            Self {
                stream_url: Some(stream_url.to_owned()),
                reason: "unused",
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }
        fn missing(reason: &'static str) -> Self {
            Self {
                stream_url: None,
                reason,
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }
        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl PlayerSource for StubPlayer {
        fn player_stream<'a>(
            &'a self,
            _video_id: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<NativeStream>> + Send + 'a>> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let stream = self.stream_url.clone().map(|url| NativeStream {
                track: Track {
                    video_id: "dQw4w9WgXcQ".to_owned(),
                    title: "Stub".to_owned(),
                    author: "Stub".to_owned(),
                    duration_secs: 10,
                    thumbnail_url: None,
                    is_music: false,
                    is_episode: false,
                    album_id: None,
                    artist_id: None,
                    album: None,
                },
                stream_url: url,
                ext: "m4a".to_owned(),
                average_bitrate: 128_000,
            });
            Box::pin(async move {
                match stream {
                    Some(stream) => Ok(stream),
                    None => Err(Error::Extractor(self.reason.to_owned())),
                }
            })
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fastube-test-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Tools pointing at a binary that does not exist: any yt-dlp attempt
    /// fails at spawn, which is exactly what these tests want to observe.
    fn missing_tools(dir: &Path) -> ToolStatus {
        ToolStatus {
            ytdlp_path: dir.join("missing-yt-dlp.exe"),
            ytdlp_downloaded_now: false,
            ytdlp_version: None,
            qjs_path: None,
            js_runtime: None,
        }
    }

    /// The native win: the stub answers, yt-dlp never runs, the repeat
    /// resolve is served by the shared cache (the stub is asked once).
    #[tokio::test]
    async fn native_win_plays_and_caches() {
        let dir = temp_dir("native-win");
        let cache = ResolveCache::open(dir.join("cache.db")).unwrap();
        let stub = Arc::new(StubPlayer::ok("https://example.invalid/native.m4a"));
        let engine =
            Engine::with_parts(missing_tools(&dir), dir.clone(), cache, Some(stub.clone()));
        let first = engine.resolve("dQw4w9WgXcQ").await.unwrap();
        assert_eq!(first.1.stream_url, "https://example.invalid/native.m4a");
        assert_eq!(stub.calls(), 1);
        let second = engine.resolve("dQw4w9WgXcQ").await.unwrap();
        assert_eq!(second.1.stream_url, first.1.stream_url);
        assert_eq!(stub.calls(), 1, "the repeat resolve came from the cache");
        drop(engine); // release the sqlite handle before removing the dir
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The native miss falls through silently: the stub says what is
    /// wrong, the ladder runs (and fails to spawn, the binary being
    /// deliberately missing), so the surfaced error is the yt-dlp one,
    /// never the native reason.
    #[tokio::test]
    async fn native_miss_falls_back_to_ytdlp() {
        let dir = temp_dir("native-miss");
        let cache = ResolveCache::open(dir.join("cache.db")).unwrap();
        let stub = Arc::new(StubPlayer::missing(
            "player response not playable (LOGIN_REQUIRED): Sign in to confirm you're not a bot",
        ));
        let engine =
            Engine::with_parts(missing_tools(&dir), dir.clone(), cache, Some(stub.clone()));
        let err = engine.resolve("dQw4w9WgXcQ").await.unwrap_err().to_string();
        assert_eq!(stub.calls(), 1);
        assert!(err.contains("spawn"), "yt-dlp was attempted: {err}");
        assert!(
            !err.contains("LOGIN_REQUIRED"),
            "the native miss must not surface: {err}"
        );
        drop(engine);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One store, no distinction: the native result the first engine
    /// cached is served by a second engine that has no native source and
    /// no working yt-dlp.
    #[tokio::test]
    async fn native_result_survives_across_engines() {
        let dir = temp_dir("native-cache");
        let db = dir.join("cache.db");
        {
            let cache = ResolveCache::open(&db).unwrap();
            let stub = Arc::new(StubPlayer::ok("https://example.invalid/native.m4a"));
            let engine = Engine::with_parts(missing_tools(&dir), dir.clone(), cache, Some(stub));
            engine.resolve("dQw4w9WgXcQ").await.unwrap();
            drop(engine);
        }
        {
            let cache = ResolveCache::open(&db).unwrap();
            let engine = Engine::with_parts(missing_tools(&dir), dir.clone(), cache, None);
            let pair = engine.resolve("dQw4w9WgXcQ").await.unwrap();
            assert_eq!(pair.1.stream_url, "https://example.invalid/native.m4a");
            drop(engine);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn formats_json(entries: Value) -> Value {
        json!({
            "id": "dQw4w9WgXcQ",
            "title": "Test",
            "channel": "Someone",
            "duration": 213,
            "formats": entries
        })
    }

    #[test]
    fn picks_best_m4a_audio_only() {
        let json = formats_json(json!([
            { "ext": "webm", "acodec": "opus", "vcodec": "none", "abr": 160.0, "url": "opus" },
            { "ext": "m4a", "acodec": "mp4a.40.2", "vcodec": "none", "abr": 128.0, "url": "m4a" },
            { "ext": "m4a", "acodec": "mp4a.40.2", "vcodec": "none", "abr": 96.0, "url": "m4a-low" }
        ]));
        let audio = best_audio(&json, "dQw4w9WgXcQ").unwrap();
        // m4a wins even though the opus variant has a higher abr.
        assert_eq!(audio.stream_url, "m4a");
        assert_eq!(audio.ext, "m4a");
        assert_eq!(audio.average_bitrate, 128);
    }

    #[test]
    fn falls_back_to_audio_only_without_m4a() {
        let json = formats_json(json!([
            { "ext": "webm", "acodec": "opus", "vcodec": "none", "abr": 96.0, "url": "opus-96" },
            { "ext": "webm", "acodec": "opus", "vcodec": "none", "tbr": 160.0, "url": "opus-160" }
        ]));
        let audio = best_audio(&json, "dQw4w9WgXcQ").unwrap();
        assert_eq!(audio.stream_url, "opus-160");
        assert_eq!(audio.ext, "webm");
        assert_eq!(audio.average_bitrate, 160);
    }

    #[test]
    fn errors_when_nothing_audible() {
        let json = formats_json(json!([
            { "ext": "mp4", "acodec": "none", "vcodec": "avc1.640028", "tbr": 2000.0, "url": "video-only" }
        ]));
        let err = best_audio(&json, "dQw4w9WgXcQ").unwrap_err().to_string();
        assert!(err.contains("no audio format found"), "got: {err}");
    }

    /// The runtime locator prefers a bundled QuickJS, then falls back to
    /// a tools-dir Node (before PATH).
    #[test]
    fn js_runtime_locator_prefers_bundled_qjs_then_node() {
        let dir = std::env::temp_dir().join(format!("fastube-test-jsrt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let qjs_dir = dir.join("qjs");
        std::fs::create_dir_all(&qjs_dir).unwrap();
        std::fs::write(qjs_dir.join(QJS_NAME), b"stub").unwrap();
        let found = locate_js_runtime(&qjs_dir).expect("qjs found in tools dir");
        assert_eq!(found.kind, "quickjs");
        let node_dir = dir.join("nodeonly");
        std::fs::create_dir_all(&node_dir).unwrap();
        std::fs::write(node_dir.join(NODE_NAME), b"stub").unwrap();
        let found = locate_js_runtime(&node_dir).expect("node found in tools dir");
        assert_eq!(found.kind, "node");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cookie_header_parses_into_pairs() {
        let pairs =
            parse_cookie_header("SID=abc; HSID=d=f ; lone ;  =empty; VISITOR_INFO1_LIVE=x y");
        assert_eq!(
            pairs,
            vec![
                ("SID".to_string(), "abc".to_string()),
                ("HSID".to_string(), "d=f".to_string()),
                ("VISITOR_INFO1_LIVE".to_string(), "x y".to_string()),
            ]
        );
    }

    #[test]
    fn cookie_jar_is_valid_netscape() {
        let dir = std::env::temp_dir().join(format!("fastube-test-jar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jar = write_cookie_jar(&dir, "SID=abc; HSID=def").unwrap();
        let body = std::fs::read_to_string(&jar).unwrap();
        let cookie_lines: Vec<&str> = body
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        assert_eq!(cookie_lines.len(), 2);
        for line in &cookie_lines {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 7, "netscape line needs 7 fields: {line}");
            assert_eq!(fields[0], ".youtube.com");
            assert_eq!(fields[2], "/");
            assert_eq!(fields[4], "0");
        }
        assert!(cookie_lines[0].ends_with("\tSID\tabc"));
        std::fs::remove_file(&jar).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn cookie_jar_removed_when_resolve_fails() {
        let dir = std::env::temp_dir().join(format!("fastube-test-jarcln-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tools = ToolStatus {
            ytdlp_path: dir.join("missing-yt-dlp.exe"),
            ytdlp_downloaded_now: false,
            ytdlp_version: None,
            qjs_path: None,
            js_runtime: None,
        };
        let cache = ResolveCache::open(dir.join("cache.db")).unwrap();
        let engine = Engine::with_parts(tools, dir.clone(), cache, None);
        let res = engine
            .resolve_with_cookie("dQw4w9WgXcQ", Some("SID=abc; HSID=def"))
            .await;
        assert!(res.is_err());
        let jars = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("cookies-"))
            .count();
        assert_eq!(jars, 0, "cookie jar must not survive a failed resolve");
        drop(engine); // release the sqlite handle before removing the dir
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A cookie resolve must actually run yt-dlp even when a fresh
    /// anonymous cache entry exists: the cached answer was fetched
    /// signed-out and must not stand in for the authenticated resolve.
    #[tokio::test]
    async fn cookie_resolve_bypasses_a_fresh_cache_entry() {
        let dir =
            std::env::temp_dir().join(format!("fastube-test-jarnoread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tools = ToolStatus {
            ytdlp_path: dir.join("missing-yt-dlp.exe"),
            ytdlp_downloaded_now: false,
            ytdlp_version: None,
            qjs_path: None,
            js_runtime: None,
        };
        let cache = ResolveCache::open(dir.join("cache.db")).unwrap();
        let track = Track {
            video_id: "freshhit001".to_owned(),
            title: "Cached".to_owned(),
            author: "Someone".to_owned(),
            duration_secs: 10,
            thumbnail_url: None,
            is_music: false,
            is_episode: false,
            album_id: None,
            artist_id: None,
            album: None,
        };
        let audio = ResolvedAudio {
            video_id: "freshhit001".to_owned(),
            stream_url: "https://example.invalid/stream".to_owned(),
            ext: "m4a".to_owned(),
            average_bitrate: 128,
            fetched_at_secs: now_secs(),
        };
        cache.put(&track, &audio).unwrap();
        let engine = Engine::with_parts(tools, dir.clone(), cache, None);
        // Anonymous resolve takes the fresh cache entry.
        let anon = engine.resolve("freshhit001").await.unwrap();
        assert_eq!(anon.0.title, "Cached");
        // Cookie resolve must not: yt-dlp runs (and fails to spawn, since
        // the binary is deliberately missing), proving the cache was skipped.
        assert!(
            engine
                .resolve_with_cookie("freshhit001", Some("SID=abc; HSID=def"))
                .await
                .is_err(),
            "a cookie resolve must hit yt-dlp, not the anonymous cache"
        );
        drop(engine); // release the sqlite handle before removing the dir
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
