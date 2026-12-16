//! The UI side of device control: drains the session's events, applies
//! controller requests to the app directly, and publishes the PC's real
//! playback - its queue, its playhead, its output device - to the phone.

use std::hash::{Hash, Hasher};

use super::{Action, App};
use crate::device;

/// How often the playhead goes out, and a full state when it changed.
const TICK_EVERY: std::time::Duration = std::time::Duration::from_secs(4);

pub fn tick(app: &mut App) {
    // Started here rather than at App::new: the relay static is filled
    // later in startup, and a first-time deploy lands mid-session. When
    // no relay is configured this is one cheap check per frame.
    if app.device.is_none() {
        app.device = device::start(&app.backend);
        if app.device.is_some() {
            app.device_sig = 0;
            app.device_tick_at = None;
        }
    }
    // Drained first, applied after: the session borrows the app's device
    // field, and a request mutates the app itself.
    let mut events = Vec::new();
    if let Some(device) = app.device.as_ref() {
        while let Some(event) = device.try_recv() {
            events.push(event);
        }
    }
    for event in events {
        match event {
            device::Event::Req(cmd) => apply(app, &cmd),
            device::Event::Controllers(n) => app.device_controllers = n,
            device::Event::Notice(m) => log::info!("device: {m}"),
            device::Event::Closed => {}
        }
    }
    publish(app);
}

/// A controller's request, applied straight to the app: no jam gating, no
/// toasts. Device control is its own permission.
fn apply(app: &mut App, cmd: &serde_json::Value) {
    let k = cmd["k"].as_str().unwrap_or_default().to_owned();
    match k.as_str() {
        "toggle" => app.toggle(),
        "skip" => app.next(),
        "prev" => app.prev(),
        "seek" => {
            let pos = cmd["pos"].as_f64().unwrap_or(0.0) / 1000.0;
            app.apply(Action::Seek(pos as f32));
        }
        "vol" => {
            let v = cmd["v"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0);
            app.audio.set_volume(v as f32);
        }
        "jump" => {
            let index = cmd["index"].as_u64().unwrap_or(0) as usize;
            if index < app.queue.entries.len() {
                app.queue.index = Some(index);
                app.queue.drop_explicit();
                app.play_current();
            }
        }
        "add" => {
            if let Ok(track) = serde_json::from_value::<crate::model::Track>(cmd["track"].clone()) {
                let entry = super::queue::Entry::new(track, None);
                let appended = app.queue.enqueue(entry);
                if appended && app.queue.index.is_none() {
                    app.play_current();
                }
            }
        }
        "out" => {
            let name = cmd["name"].as_str().unwrap_or_default().to_owned();
            super::jam::switch_output(app, &name);
        }
        _ => {}
    }
}

/// Publish state on change and the playhead on a timer. The queue, the
/// index, the position: the PC's own, whatever it happens to be playing.
fn publish(app: &mut App) {
    let Some(device) = app.device.as_ref() else {
        return;
    };
    let index = app.queue.index.unwrap_or(0);
    let vid = app.current().map(|t| t.id.clone()).unwrap_or_default();
    let (pos, playing) = match app.resume_at {
        Some(at) => (at, false),
        None => (app.audio.status.position(), app.playing()),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for entry in &app.queue.entries {
        entry.track.id.hash(&mut h);
    }
    index.hash(&mut h);
    vid.hash(&mut h);
    playing.hash(&mut h);
    let sig = h.finish();

    let changed = sig != app.device_sig;
    let due = app.device_tick_at.is_none_or(|t| t.elapsed() >= TICK_EVERY);
    if !changed && !due {
        return;
    }
    if changed {
        let queue: Vec<crate::model::Track> =
            app.queue.entries.iter().map(|e| e.track.clone()).collect();
        let state = serde_json::json!({
            "queue": queue,
            "index": index,
            "vid": vid,
            "pos": pos.as_millis() as u64,
            "playing": playing,
            // The relay's validator expects the jam's member field; the
            // device channel has no members, so it carries an empty one.
            "by": {},
        });
        device.publish_state(state);
        // The output follows every state: the phone's "PC:G435" label and
        // its output-switch list stay fresh without their own timer.
        let mut current = app.destination_name.trim().to_owned();
        if current.is_empty() {
            current = "Speakers".to_owned();
        }
        let mut dests: Vec<String> = crate::audio::output_devices(match &app.destination {
            crate::destination::Destination::Local(id) => id.as_deref(),
            _ => None,
        })
        .into_iter()
        .map(|d| d.name)
        .collect();
        dests.extend(crate::destination::receivers().into_iter().map(|r| r.name));
        dests.dedup();
        device.publish_hostinfo(Some(&current), &dests);
    } else if due {
        device.publish_tick(&vid, pos.as_millis() as u64, playing);
    }
    app.device_sig = sig;
    app.device_tick_at = Some(std::time::Instant::now());
}
