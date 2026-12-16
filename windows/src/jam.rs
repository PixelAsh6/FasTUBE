//! Group listening: a room on a small relay server (`server/`) that keeps
//! everyone on the same song at the same moment.
//!
//! No audio goes through the server: each member streams the song from YouTube like
//! any other. The host's app is the authority: it sends the queue and play state, and
//! guests follow it. Guests' requests (add a song, and pause/skip/seek when the host
//! allows it) go to the host, which applies them and sends the new state.
//!
//! The socket lives on the backend's tokio runtime; the UI talks to it through
//! channels and is woken when something arrives.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, unbounded};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::model::Track;

/// The relay the user deployed from inside the app (Settings › Account › the
/// Cloudflare relay). There is no built-in one: everyone brings their own, and
/// group features wait until one is set.
static RELAY: std::sync::OnceLock<std::sync::RwLock<Option<String>>> = std::sync::OnceLock::new();

/// Point group listening at `url`, or at nothing with `None`.
pub fn set_relay(url: Option<String>) {
    *RELAY
        .get_or_init(|| std::sync::RwLock::new(None))
        .write()
        .unwrap() = url.filter(|u| !u.is_empty());
}

/// The relay in use, if the app deployed one. `YTM_JAM_SERVER` overrides it (e.g.
/// `ws://127.0.0.1:8787` for `wrangler dev`).
pub fn relay() -> Option<String> {
    std::env::var("YTM_JAM_SERVER")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            RELAY
                .get_or_init(|| std::sync::RwLock::new(None))
                .read()
                .unwrap()
                .clone()
        })
}

/// Room codes: no 0/O, 1/I/L, so they survive being read out loud.
pub const ALPHABET: &str = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const CODE_LEN: usize = 6;

/// Link that opens the invite page, which opens the app with the room.
pub fn share_link(code: &str) -> String {
    format!("https://pixelash6.github.io/FasTUBE/jam/?c={code}")
}

/// A fresh random room code.
pub fn new_code() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded randomly per process; mix in the time for each call.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    let mut n = h.finish();
    let chars = ALPHABET.as_bytes();
    (0..CODE_LEN)
        .map(|_| {
            let c = chars[(n % chars.len() as u64) as usize] as char;
            n /= chars.len() as u64;
            c
        })
        .collect()
}

/// `code` cleaned up (case, spaces, dashes) if it's a valid room code: the 6 characters
/// themselves, or Morphe Music's 8-character form of them, `JM` in front (`JMAB-C234`).
pub fn normalize_code(code: &str) -> Option<String> {
    let c: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_ascii_uppercase();
    let key = if c.len() == CODE_LEN + 2 {
        c.strip_prefix("JM")?
    } else {
        &c
    };
    (key.len() == CODE_LEN && key.chars().all(|ch| ALPHABET.contains(ch))).then(|| key.to_owned())
}

#[derive(Clone, Debug, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// Steers the room without playing audio (another device of ours).
    #[serde(default)]
    pub remote: bool,
    /// The member's picture, when their server relays it (old servers: none).
    #[serde(default)]
    pub avatar: Option<String>,
}

/// An added occurrence of a song in the room's queue.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QueueEntry {
    pub id: String,
    pub owner: String,
    pub by: Option<String>,
}

impl QueueEntry {
    pub fn new(owner: String, by: Option<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            owner,
            by,
        }
    }
}

/// The host's queue and playback, as sent to guests.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RoomState {
    pub queue: Vec<Track>,
    pub index: usize,
    /// Who added which song (by video ID), for songs guests added.
    #[serde(default)]
    pub by: HashMap<String, String>,
    /// Which member added which song (video ID → member ID), for the per-guest cap.
    #[serde(default)]
    pub owner: HashMap<String, String>,
    /// Occurrence metadata aligned with queue rows. The maps are for older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Option<QueueEntry>>,
    pub vid: String,
    /// Position in ms at `ts`.
    pub pos: u64,
    pub playing: bool,
    /// The host's listening mode: the guests play the song too (true) or only follow
    /// it in silence (false, the default). The relay passes the state on as it is,
    /// so this rides along without the relay knowing of it.
    #[serde(default)]
    pub audio: bool,
}

/// Where playback is, without the queue (the host's periodic heartbeat).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tick {
    pub vid: String,
    pub pos: u64,
    pub playing: bool,
}

impl Tick {
    /// Position now, given when (locally) it was at `pos`.
    pub fn position_at(&self, at: Instant) -> Duration {
        let pos = Duration::from_millis(self.pos);
        if self.playing {
            pos + at.elapsed()
        } else {
            pos
        }
    }
}

/// What a guest asks the host to do.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Cmd {
    Add {
        track: Track,
    },
    /// Play next.
    Next {
        track: Track,
    },
    Toggle,
    Skip,
    Prev,
    Seek {
        pos: u64,
    },
    Jump {
        index: usize,
    },
    /// Set the playing device's volume (a remote steering the room).
    Vol {
        v: f32,
    },
    /// Switch the host's output device (a remote picking "PC:Speakers").
    Out {
        name: String,
    },
}

impl Cmd {
    /// Only allowed while the host lets everyone control playback.
    pub fn is_control(&self) -> bool {
        !matches!(self, Cmd::Add { .. } | Cmd::Next { .. } | Cmd::Out { .. })
    }
}

#[derive(Debug)]
pub enum Event {
    /// Joined (or rejoined after a dropped connection).
    Welcome {
        you: String,
        host: String,
        control: bool,
        queue: bool,
        members: Vec<Member>,
    },
    Members {
        host: String,
        members: Vec<Member>,
    },
    /// What guests may do: control playback, add songs.
    Control {
        on: bool,
        queue: bool,
    },
    /// The host's volume moved; everyone follows.
    Volume(f32),
    /// The host's output device and what it could switch to.
    HostInfo {
        output: Option<String>,
        dests: Vec<String>,
    },
    /// The host's state; `Instant` is when (locally) playback was at `state.pos`.
    State(RoomState, Instant),
    Tick(Tick, Instant),
    /// For the host: a guest's request.
    Req {
        from: String,
        name: String,
        cmd: Cmd,
    },
    /// A request the server turned down (`denied`, `rate`), the room keeps going.
    Notice(String),
    /// The connection is gone for good: a reason to show.
    Closed(String),
    Reconnecting,
}

enum Out {
    Text(String),
    Leave,
}

pub struct Jam {
    pub code: String,
    out: mpsc::UnboundedSender<Out>,
    events: Receiver<Event>,
}

impl Jam {
    /// Channel-backed connection for checking the UI's outbound commands without a relay.
    #[cfg(test)]
    pub(crate) fn test_connection() -> (Jam, impl FnMut() -> Vec<serde_json::Value>) {
        let (out, mut commands) = mpsc::unbounded_channel();
        let (_, events) = unbounded();
        let conn = Jam {
            code: "ABC234".into(),
            out,
            events,
        };
        let read = move || {
            std::iter::from_fn(|| commands.try_recv().ok())
                .map(|m| match m {
                    Out::Text(t) => serde_json::from_str(&t).unwrap(),
                    Out::Leave => serde_json::json!({ "t": "bye" }),
                })
                .collect()
        };
        (conn, read)
    }

    /// Connect to room `code`: `create` starts it (we're the host), otherwise join.
    /// A `remote` member steers the room and plays no audio itself.
    pub fn start(
        backend: &crate::backend::Backend,
        code: String,
        create: bool,
        name: String,
        remote: bool,
        avatar: Option<String>,
    ) -> Jam {
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = unbounded();
        let wake = backend.clone();
        let task = Conn {
            code: code.clone(),
            create,
            name,
            remote,
            avatar,
            events: ev_tx,
            wake: Arc::new(move || wake.wake()),
            offset: Arc::new(AtomicI64::new(0)),
        };
        backend.spawn(task.run(out_rx));
        Jam {
            code,
            out: out_tx,
            events: ev_rx,
        }
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    fn send(&self, v: serde_json::Value) {
        let _ = self.out.send(Out::Text(v.to_string()));
    }

    /// Ask for the room to move to `to` (as the host), or to ourselves (any member:
    /// the "play here" of another device).
    pub fn handover(&self, to: &str) {
        self.send(json!({ "t": "handover", "to": to }));
    }

    /// As the host: the slider moved, the room follows.
    pub fn broadcast_volume(&self, v: f32) {
        self.send(json!({ "t": "vol", "v": v as f64 }));
    }

    pub fn send_state(&self, s: &RoomState) {
        let mut v = serde_json::to_value(s).unwrap_or_default();
        v["t"] = "state".into();
        self.send(v);
    }

    pub fn send_tick(&self, t: &Tick) {
        let mut v = serde_json::to_value(t).unwrap_or_default();
        v["t"] = "tick".into();
        self.send(v);
    }

    /// Host: let guests control playback (`on`) and add songs (`queue`).
    pub fn set_control(&self, on: bool, queue: bool) {
        self.send(serde_json::json!({ "t": "control", "on": on, "queue": queue }));
    }

    /// Host: what this device plays through now, and what it could switch to.
    pub fn announce_host(&self, output: Option<&str>, dests: &[String]) {
        self.send(serde_json::json!({
            "t": "host",
            "output": output,
            "dests": dests,
        }));
    }

    pub fn request(&self, cmd: Cmd) {
        self.send(serde_json::json!({ "t": "req", "cmd": cmd }));
    }

    /// Host: close the room for everyone.
    pub fn end(&self) {
        self.send(serde_json::json!({ "t": "end" }));
    }

    pub fn leave(&self) {
        let _ = self.out.send(Out::Leave);
    }
}

impl Drop for Jam {
    fn drop(&mut self) {
        self.leave();
    }
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum In {
    Welcome {
        you: String,
        host: String,
        control: bool,
        #[serde(default = "yes")]
        queue: bool,
        members: Vec<Member>,
        state: Option<Stamped<RoomState>>,
        tick: Option<Stamped<Tick>>,
        now: i64,
    },
    Members {
        host: String,
        members: Vec<Member>,
    },
    Control {
        on: bool,
        #[serde(default = "yes")]
        queue: bool,
    },
    #[serde(rename = "vol")]
    Volume {
        v: f64,
    },
    State(Stamped<RoomState>),
    Tick(Stamped<Tick>),
    Req {
        from: String,
        name: String,
        cmd: Cmd,
    },
    Pong {
        c: i64,
        s: i64,
    },
    Error {
        code: String,
        msg: Option<String>,
    },
    Ended,
    #[serde(rename = "hostinfo")]
    HostInfo {
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        dests: Vec<String>,
    },
}

impl In {
    /// The message with every song in it checked (see `peer_track`): `None` when one
    /// fails, since a queue missing a song would no longer match its index.
    fn checked(self) -> Option<Self> {
        Some(match self {
            In::HostInfo { output, dests } => In::HostInfo { output, dests },
            In::Welcome {
                you,
                host,
                control,
                queue,
                members,
                state,
                tick,
                now,
            } => {
                let state = match state {
                    Some(s) => Some(Stamped {
                        v: s.v.checked()?,
                        ts: s.ts,
                    }),
                    None => None,
                };
                In::Welcome {
                    you,
                    host,
                    control,
                    queue,
                    members,
                    state,
                    tick,
                    now,
                }
            }
            In::State(s) => In::State(Stamped {
                v: s.v.checked()?,
                ts: s.ts,
            }),
            In::Req {
                from,
                name,
                cmd: Cmd::Add { track },
            } => In::Req {
                from,
                name,
                cmd: Cmd::Add {
                    track: peer_track(track)?,
                },
            },
            In::Req {
                from,
                name,
                cmd: Cmd::Next { track },
            } => In::Req {
                from,
                name,
                cmd: Cmd::Next {
                    track: peer_track(track)?,
                },
            },
            m => m,
        })
    }
}

impl RoomState {
    fn checked(mut self) -> Option<Self> {
        if !self.vid.is_empty() && !is_video_id(&self.vid) {
            return None;
        }
        self.queue = self
            .queue
            .into_iter()
            .map(peer_track)
            .collect::<Option<_>>()?;
        if !self.entries.is_empty() {
            let mut ids = std::collections::HashSet::new();
            if self.entries.len() != self.queue.len()
                || !self
                    .entries
                    .iter()
                    .flatten()
                    .all(|e| !e.id.is_empty() && ids.insert(&e.id))
            {
                return None;
            }
        }
        Some(self)
    }
}

/// A song from somewhere else (a room member, a phone), who could send anything: only a YouTube
/// video ID, which ends up in file names, and only pictures from YouTube's own image
/// hosts over https, which are fetched and handed to the system's media controls.
pub(crate) fn peer_track(mut t: Track) -> Option<Track> {
    if !is_video_id(&t.id) || t.stands_for.as_deref().is_some_and(|v| !is_video_id(v)) {
        return None;
    }
    t.thumbs.retain(|th| youtube_image(&th.url));
    Some(t)
}

/// 11 letters, digits, `-` or `_`.
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// An https link to one of the hosts YouTube's pictures come from.
pub fn youtube_image(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let ours = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|sub| sub.ends_with('.'))
    };
    host.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && (ours("ytimg.com") || ours("googleusercontent.com") || ours("ggpht.com"))
}

#[derive(Deserialize)]
struct Stamped<T> {
    #[serde(flatten)]
    v: T,
    ts: i64,
}

fn yes() -> bool {
    true
}

/// Why a connection ended.
enum End {
    /// Left, or the room ended: nothing to show or retry.
    Done(Option<String>),
    /// The server refused us (bad code, full...): show it, don't retry.
    Refused(String),
    /// The network dropped: try again.
    Dropped(String),
}

struct Conn {
    code: String,
    create: bool,
    name: String,
    /// A role=remote member: steers the room, plays no audio.
    remote: bool,
    /// Our picture, handed over as the `avatar` join parameter.
    avatar: Option<String>,
    events: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Server clock minus ours, in ms.
    offset: Arc<AtomicI64>,
}

impl Conn {
    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    /// When (locally) the server time `ts` was.
    fn local_instant(&self, ts: i64) -> Instant {
        let age =
            ((crate::unix_ms() as i64) + self.offset.load(Ordering::Relaxed) - ts).clamp(0, 60_000);
        Instant::now() - Duration::from_millis(age as u64)
    }

    async fn run(mut self, mut out: mpsc::UnboundedReceiver<Out>) {
        let mut retries = 0;
        loop {
            let started = Instant::now();
            let end = self.session(&mut out).await;
            // Drops spread over a long jam shouldn't add up to giving up.
            if started.elapsed() > Duration::from_secs(120) {
                retries = 0;
            }
            match end {
                End::Done(msg) => {
                    if let Some(m) = msg {
                        self.emit(Event::Closed(m));
                    }
                    return;
                }
                End::Refused(msg) => {
                    self.emit(Event::Closed(msg));
                    return;
                }
                End::Dropped(e) => {
                    log::warn!("jam: connection dropped: {e}");
                    // The room survives a few minutes without anyone in it; rejoin it.
                    self.create = false;
                    retries += 1;
                    if retries > 6 {
                        self.emit(Event::Closed(crate::tr!("jam-connection-lost").to_owned()));
                        return;
                    }
                    self.emit(Event::Reconnecting);
                    tokio::time::sleep(Duration::from_secs(2 * retries)).await;
                    // Leaving while reconnecting.
                    if matches!(out.try_recv(), Ok(Out::Leave)) || out.is_closed() {
                        return;
                    }
                }
            }
        }
    }

    async fn session(&mut self, out: &mut mpsc::UnboundedReceiver<Out>) -> End {
        let Some(base) = relay() else {
            // No relay deployed: there is nothing to connect to. The UI checks this
            // before starting, so this only happens when the setting cleared mid-run.
            self.emit(Event::Closed(crate::tr!("jam-no-relay").to_owned()));
            return End::Done(None);
        };
        // The relay's address is an https:// page; the socket speaks wss://. Only ws
        // and wss are valid to tungstenite, so the scheme follows the address.
        let base = match base.split_once("://") {
            Some(("https", rest)) => format!("wss://{rest}"),
            Some(("http", rest)) => format!("ws://{rest}"),
            _ => base,
        };
        let create = if self.create { "1" } else { "0" };
        let mut params = vec![
            ("create", create.to_owned()),
            ("name", self.name.clone()),
            ("v", "1".to_owned()),
        ];
        if self.remote {
            params.push(("role", "remote".to_owned()));
        }
        if let Some(avatar) = &self.avatar {
            params.push(("avatar", avatar.clone()));
        }
        let url = url::Url::parse_with_params(
            &format!("{}/jam/{}", base.trim_end_matches('/'), self.code),
            &params,
        );
        // Through the proxy setting, like everything else.
        let connect = async {
            let u = url?;
            let host = u.host_str().unwrap_or_default().to_owned();
            let port = u.port_or_known_default().unwrap_or(443);
            let tcp = crate::proxy::connect(&host, port).await?;
            anyhow::Ok(tokio_tungstenite::client_async_tls(u.as_str(), tcp).await?)
        };
        let ws = match tokio::time::timeout(Duration::from_secs(10), connect).await {
            Ok(Ok((ws, _))) => ws,
            Ok(Err(e)) => return End::Dropped(e.to_string()),
            Err(_) => return End::Dropped("timed out".into()),
        };
        let (mut tx, mut rx) = ws.split();
        let mut keepalive = tokio::time::interval(Duration::from_secs(25));
        keepalive.tick().await;
        // Clock sync: a few pings right after joining; the quickest round trip wins.
        let mut sync = tokio::time::interval(Duration::from_millis(200));
        let mut pings_left = 0u32;
        let mut best_rtt = i64::MAX;
        let mut last_rx = Instant::now();
        loop {
            tokio::select! {
                msg = out.recv() => match msg {
                    Some(Out::Text(t)) => {
                        if let Err(e) = tx.send(Message::text(t)).await {
                            return End::Dropped(e.to_string());
                        }
                    }
                    Some(Out::Leave) | None => {
                        let _ = tx.send(Message::text(r#"{"t":"bye"}"#)).await;
                        let _ = tx.close().await;
                        return End::Done(None);
                    }
                },
                _ = keepalive.tick() => {
                    // The server answers every ping; silence means the connection is dead.
                    if last_rx.elapsed() > Duration::from_secs(60) {
                        return End::Dropped("no reply from the server".into());
                    }
                    if let Err(e) = tx.send(Message::text("ping")).await {
                        return End::Dropped(e.to_string());
                    }
                }
                _ = sync.tick(), if pings_left > 0 => {
                    pings_left -= 1;
                    let _ = tx.send(Message::text(format!(r#"{{"t":"ping","c":{}}}"#, crate::unix_ms()))).await;
                }
                msg = rx.next() => {
                    last_rx = Instant::now();
                    let text = match msg {
                        Some(Ok(Message::Text(t))) => t,
                        Some(Ok(Message::Close(_))) | None => return End::Dropped("closed by server".into()),
                        Some(Ok(_)) => continue,
                        Some(Err(e)) => return End::Dropped(e.to_string()),
                    };
                    if text.as_str() == "pong" {
                        continue;
                    }
                    let Ok(m) = serde_json::from_str::<In>(&text) else {
                        log::warn!("jam: unreadable message {text}");
                        continue;
                    };
                    // What other members sent is checked before anything uses it.
                    let Some(m) = m.checked() else {
                        log::warn!("jam: dropped a message with a song that isn't a YouTube video");
                        continue;
                    };
                    match m {
                        In::Welcome { you, host, control, queue, members, state, tick, now } => {
                            // A first guess until the pings answer.
                            self.offset.store(now - (crate::unix_ms() as i64), Ordering::Relaxed);
                            pings_left = 5;
                            self.create = false;
                            self.emit(Event::Welcome { you, host, control, queue, members });
                            if let Some(s) = state {
                                let at = self.local_instant(s.ts);
                                self.emit(Event::State(s.v, at));
                            }
                            if let Some(t) = tick {
                                let at = self.local_instant(t.ts);
                                self.emit(Event::Tick(t.v, at));
                            }
                        }
                        In::Members { host, members } => self.emit(Event::Members { host, members }),
                        In::HostInfo { output, dests } => self.emit(Event::HostInfo { output, dests }),
                        In::Control { on, queue } => self.emit(Event::Control { on, queue }),
                        In::Volume { v } => self.emit(Event::Volume(v as f32)),
                        In::State(s) => {
                            let at = self.local_instant(s.ts);
                            self.emit(Event::State(s.v, at));
                        }
                        In::Tick(t) => {
                            let at = self.local_instant(t.ts);
                            self.emit(Event::Tick(t.v, at));
                        }
                        In::Req { from, name, cmd } => self.emit(Event::Req { from, name, cmd }),
                        In::Pong { c, s } => {
                            let rtt = (crate::unix_ms() as i64) - c;
                            if rtt >= 0 && rtt < best_rtt {
                                best_rtt = rtt;
                                self.offset.store(s - (c + rtt / 2), Ordering::Relaxed);
                            }
                        }
                        In::Error { code, msg } => {
                            let text = match code.as_str() {
                                "not_found" => crate::tr!("jam-not-found").to_owned(),
                                "taken" => crate::tr!("jam-code-taken").to_owned(),
                                "full" => crate::tr!("jam-full").to_owned(),
                                // The relay says why in English: the reasons it gives, in the app's language.
                                "denied" => match msg.as_deref() {
                                    Some("Only the host can control playback") => crate::tr!("jam-host-only-playback").to_owned(),
                                    Some("The host turned off adding songs") => crate::tr!("jam-adding-off").to_owned(),
                                    Some(m) if !m.eq_ignore_ascii_case("only the host can do that") => m.to_owned(),
                                    _ => crate::tr!("jam-host-only").to_owned(),
                                },
                                "rate" => crate::tr!("jam-slow-down").to_owned(),
                                _ => msg.unwrap_or(code.clone()),
                            };
                            if matches!(code.as_str(), "denied" | "rate") {
                                self.emit(Event::Notice(text));
                            } else {
                                return End::Refused(text);
                            }
                        }
                        In::Ended => return End::Done(Some(crate::tr!("jam-host-ended").to_owned())),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        for _ in 0..50 {
            let c = new_code();
            assert_eq!(normalize_code(&c).as_deref(), Some(c.as_str()));
            assert_eq!(
                normalize_code(&format!("JM{c}")).as_deref(),
                Some(c.as_str())
            );
        }
        assert_eq!(normalize_code(" abc-234 ").as_deref(), Some("ABC234"));
        // Morphe Music's form: JM in front, with or without its hyphen, any case.
        assert_eq!(normalize_code(" jmab-c234 ").as_deref(), Some("ABC234"));
        assert_eq!(normalize_code("JMABC234").as_deref(), Some("ABC234"));
        // A plain code may start with JM itself.
        assert_eq!(normalize_code("JMAB23").as_deref(), Some("JMAB23"));
        assert_eq!(normalize_code("JMJMAB23").as_deref(), Some("JMAB23"));
        assert_eq!(normalize_code("XXAB-C234"), None);
        assert_eq!(normalize_code("JMAB-C23O"), None);
        assert_eq!(normalize_code("JMABC2345"), None);
        assert_eq!(normalize_code("ABC23O"), None);
        assert_eq!(normalize_code("ABC2345"), None);
    }

    #[test]
    fn songs_from_the_room_are_checked() {
        let song = |id: &str, thumb: &str| Track {
            id: id.into(),
            thumbs: vec![crate::model::Thumb {
                url: thumb.into(),
                width: 60,
                height: 60,
            }],
            ..Default::default()
        };
        let ok = "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg";
        assert!(peer_track(song("dQw4w9WgXcQ", ok)).is_some_and(|t| t.thumbs.len() == 1));
        // An ID that would be a path, or anything that isn't a video ID.
        for id in [
            "../../../../x",
            r"C:\Windows\x",
            r"\\host\share\x",
            "/tmp/ytmrs-poc",
            "dQw4w9WgXcQ/",
            "short",
            "",
        ] {
            assert!(peer_track(song(id, ok)).is_none(), "{id}");
        }
        // Pictures from anywhere else are dropped; the song stays.
        for url in [
            r"file://\\host\share\a.jpg",
            "http://i.ytimg.com/vi/x/a.jpg",
            "https://evil.example/a.jpg",
            "https://ytimg.com.evil.example/a.jpg",
            "https://evilytimg.com/a.jpg",
            "https://user@i.ytimg.com/a.jpg",
            "https://i.ytimg.com:8080/a.jpg",
            "https://127.0.0.1/a.jpg",
        ] {
            assert!(
                peer_track(song("dQw4w9WgXcQ", url)).is_some_and(|t| t.thumbs.is_empty()),
                "{url}"
            );
        }
        assert!(youtube_image("https://lh3.googleusercontent.com/abc=w120"));
        assert!(youtube_image("https://yt3.ggpht.com/abc"));
        // One bad song drops the whole state, whose index counts its queue.
        let state = |q: Vec<Track>| RoomState {
            queue: q,
            vid: "dQw4w9WgXcQ".into(),
            ..Default::default()
        };
        assert!(state(vec![song("dQw4w9WgXcQ", ok)]).checked().is_some());
        assert!(
            state(vec![song("dQw4w9WgXcQ", ok), song("../x", ok)])
                .checked()
                .is_none()
        );
        assert!(
            RoomState {
                vid: "../x".into(),
                ..Default::default()
            }
            .checked()
            .is_none()
        );
        let req = |track| In::Req {
            from: "a".into(),
            name: "Sam".into(),
            cmd: Cmd::Add { track },
        };
        assert!(req(song("../../x", ok)).checked().is_none());
        assert!(req(song("dQw4w9WgXcQ", ok)).checked().is_some());
    }

    #[test]
    fn parses_server_messages() {
        let m: In =
            serde_json::from_str(r#"{"t":"tick","vid":"x","pos":1200,"playing":true,"ts":5}"#)
                .unwrap();
        assert!(matches!(m, In::Tick(Stamped { ts: 5, .. })));
        let m: In = serde_json::from_str(
            r#"{"t":"req","from":"a","name":"Sam","cmd":{"k":"seek","pos":3000}}"#,
        )
        .unwrap();
        assert!(matches!(
            m,
            In::Req {
                cmd: Cmd::Seek { pos: 3000 },
                ..
            }
        ));
        let m: In = serde_json::from_str(r#"{"t":"welcome","you":"a","host":"a","control":false,"members":[{"id":"a","name":"Sam"}],"state":null,"tick":null,"now":1}"#).unwrap();
        assert!(matches!(m, In::Welcome { .. }));
    }

    /// An old server sends no `avatar` on its members at all; a new one can.
    #[test]
    fn members_parse_with_or_without_avatars() {
        let m: In = serde_json::from_str(
            r#"{"t":"welcome","you":"a","host":"a","control":false,
                "members":[{"id":"a","name":"Sam"},{"id":"b","name":"Jo",
                "avatar":"https://yt3.ggpht.com/abc"}],"state":null,"tick":null,"now":1}"#,
        )
        .unwrap();
        let In::Welcome { members, .. } = m else {
            panic!("not a welcome");
        };
        assert_eq!(members[0].avatar, None);
        assert_eq!(
            members[1].avatar.as_deref(),
            Some("https://yt3.ggpht.com/abc")
        );
    }
}
