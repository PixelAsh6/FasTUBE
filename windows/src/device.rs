//! Device control: the PC's always-on channel that a phone's FasTUBE app
//! connects to. Separate from the jam in every way that matters - the PC
//! publishes its own playback, phones mirror it and send requests back;
//! there are no hosts to promote and no guest toggles. The wire reuses the
//! jam's state and tick shapes, so the phone parses both identically.

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::unbounded;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// A fresh device id: eight random letters and digits that read unambiguously.
/// It is the only thing that lets a phone in, so it is random and kept, never
/// derived from anything somebody could work out.
pub fn new_id() -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let alphabet = b"abcdefghijkmnpqrstuvwxyz23456789";
    debug_assert_eq!(alphabet.len(), 32);
    bytes
        .iter()
        .map(|b| alphabet[(b & 31) as usize] as char)
        .collect()
}

/// Whether a stored id is one this app could have made.
pub fn valid_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b"abcdefghijkmnpqrstuvwxyz23456789".contains(&b))
}

enum Out {
    Text(String),
}

/// What the session tells the UI, drained each frame from `ui::device`.
#[derive(Debug)]
pub enum Event {
    /// A controller asked for something (`{"k":"toggle"}` and friends).
    Req(Value),
    /// How many devices are connected right now.
    Controllers(usize),
    /// Something worth showing (a refused join, a dropped connection).
    Notice(String),
    /// The channel is over; the UI stops ticking it.
    Closed,
}

pub struct Device {
    pub id: String,
    out: mpsc::UnboundedSender<Out>,
    events: crossbeam_channel::Receiver<Event>,
}

impl Device {
    fn send(&self, v: Value) {
        let _ = self.out.send(Out::Text(v.to_string()));
    }

    /// Publish the PC's playback: the room-state shape the phone parses.
    pub fn publish_state(&self, mut state: Value) {
        state["t"] = "state".into();
        self.send(state);
    }

    /// The playhead with whatever rides on it (the modes, the speaker), every
    /// few seconds and at every jump.
    pub fn publish_tick(&self, mut tick: Value) {
        tick["t"] = "tick".into();
        self.send(tick);
    }

    /// The output device and what it could switch to.
    pub fn publish_hostinfo(&self, output: Option<&str>, dests: &[String]) {
        self.send(json!({ "t": "hostinfo", "output": output, "dests": dests }));
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

/// Starts the device session under `id`. `None` without a relay configured.
pub fn start(backend: &crate::backend::Backend, id: &str) -> Option<Device> {
    let relay = crate::jam::relay()?;
    let id = id.to_owned();
    let (out_tx, out_rx) = mpsc::unbounded_channel::<Out>();
    let (ev_tx, ev_rx) = unbounded::<Event>();
    let b = backend.clone();
    let task = DeviceTask {
        relay,
        id: id.clone(),
        out_rx,
        events: ev_tx,
        wake: Arc::new(move || b.wake()),
    };
    backend.spawn(task.run());
    Some(Device {
        id,
        out: out_tx,
        events: ev_rx,
    })
}

enum End {
    Done,
    /// The network dropped: try again.
    Dropped(String),
}

struct DeviceTask {
    relay: String,
    id: String,
    out_rx: mpsc::UnboundedReceiver<Out>,
    events: crossbeam_channel::Sender<Event>,
    /// Asks the UI for a frame. A paused window only draws on a timer, and a
    /// request from a phone is read at the next frame.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl DeviceTask {
    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    async fn run(mut self) {
        // A relay that is down gets a longer wait each time, up to a minute, so
        // the log doesn't fill with a line every three seconds.
        let mut wait = 3u64;
        loop {
            let started = std::time::Instant::now();
            match self.session().await {
                End::Done => {
                    self.emit(Event::Closed);
                    return;
                }
                End::Dropped(reason) => {
                    self.emit(Event::Notice(reason));
                    // The PC republishes everything, so a reconnect is invisible.
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    if started.elapsed() >= Duration::from_secs(30) {
                        wait = 3;
                    } else {
                        wait = (wait * 2).min(60);
                    }
                }
            }
        }
    }

    async fn session(&mut self) -> End {
        let base = match self.relay.split_once("://") {
            Some(("https", rest)) => format!("wss://{rest}"),
            Some(("http", rest)) => format!("ws://{rest}"),
            _ => self.relay.clone(),
        };
        let url = match url::Url::parse_with_params(
            &format!("{}/device/{}", base.trim_end_matches('/'), self.id),
            &[("create", "1".to_owned()), ("v", "1".to_owned())],
        ) {
            Ok(u) => u,
            Err(e) => return End::Dropped(e.to_string()),
        };
        let connect = async {
            let host = url.host_str().unwrap_or_default().to_owned();
            let port = url.port_or_known_default().unwrap_or(443);
            let tcp = crate::proxy::connect(&host, port).await?;
            anyhow::Ok(tokio_tungstenite::client_async_tls(url.as_str(), tcp).await?)
        };
        let ws = match tokio::time::timeout(Duration::from_secs(10), connect).await {
            Ok(Ok((ws, _))) => ws,
            Ok(Err(e)) => return End::Dropped(e.to_string()),
            Err(_) => return End::Dropped("timed out".into()),
        };
        let (mut tx, mut rx) = ws.split();
        let mut keepalive = tokio::time::interval(Duration::from_secs(25));
        keepalive.tick().await;
        loop {
            tokio::select! {
                msg = self.out_rx.recv() => match msg {
                    Some(Out::Text(t)) => {
                        if tx.send(Message::text(t)).await.is_err() {
                            return End::Dropped("send failed".into());
                        }
                    }
                    // Only exits when the app itself is shutting down: the
                    // channel is always on, there is no Leave.
                    None => {
                        let _ = tx.send(Message::text(r#"{"t":"bye"}"#)).await;
                        let _ = tx.close().await;
                        return End::Done;
                    }
                },
                msg = rx.next() => match msg {
                    Some(Ok(Message::Text(t))) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            match v["t"].as_str() {
                                Some("req") => self.emit(Event::Req(v["cmd"].clone())),
                                Some("controllers") => self.emit(Event::Controllers(
                                    v["n"].as_u64().unwrap_or(0) as usize,
                                )),
                                Some("error") => self.emit(Event::Notice(
                                    v["msg"].as_str().unwrap_or("error").to_owned(),
                                )),
                                Some("ended") => {
                                    self.emit(Event::Closed);
                                    return End::Done;
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return End::Dropped(e.to_string()),
                    None => return End::Dropped("closed".into()),
                },
                _ = keepalive.tick() => {
                    let _ = tx.send(Message::text(
                        format!(r#"{{"t":"ping","c":{}}}"#, crate::unix_ms()),
                    )).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_random_and_keeps_its_shape() {
        let a = new_id();
        let b = new_id();
        assert!(valid_id(&a) && valid_id(&b), "{a} {b}");
        assert_ne!(a, b);
    }

    #[test]
    fn anything_else_is_not_an_id() {
        for bad in [
            "",
            "short",
            "6tt6fms",
            "6tt6fmsww",
            "6tt6fm/w",
            "6TT6FMSW",
            "../etc/..",
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
    }
}
