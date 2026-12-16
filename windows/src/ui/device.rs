//! The UI side of device control: drains the session's events, applies
//! controller requests to the app directly, and publishes the PC's real
//! playback - its queue, its playhead, its modes, where its sound comes out -
//! to the phone.

use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use super::{Action, App, queue::Repeat};
use crate::device;
use crate::model::Track;

/// How often the playhead goes out, and a full state when it changed.
const TICK_EVERY: Duration = Duration::from_secs(4);
/// A playhead this far from where the last tick left it is a seek or a jump.
const DRIFT_MS: i64 = 1200;
/// A volume move this big goes out at once; smaller ones wait for the tick.
const VOL_STEP: f32 = 0.01;
/// What a queue request may hold: a playlist, not a library.
const MAX_TRACKS: usize = 1000;
/// How much of the queue goes out: the relay caps a frame at 256 KiB, and a
/// queue that autoplay grew for hours would be dropped whole. The window holds
/// up to 200 songs from 20 behind the current one, and `first` in the state
/// says where it starts in the PC's own queue.
const WINDOW: usize = 200;
const BEHIND: usize = 20;
const WINDOW_BYTES: usize = 192 * 1024;

pub fn tick(app: &mut App, ctx: &egui::Context) {
    // Started here rather than at App::new: the relay static is filled
    // later in startup, and a first-time deploy lands mid-session. When
    // no relay is configured this is one cheap check per frame.
    if app.device.is_none() {
        // The id is made the first time a relay is there to use it, and kept.
        if !device::valid_id(&app.device_id) {
            app.device_id = device::new_id();
        }
        app.device = device::start(&app.backend, &app.device_id);
        app.device_sig = 0;
        app.device_last = None;
    }
    // No relay: nothing to publish, and no timer keeping the window awake.
    if app.device.is_none() {
        return;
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
            device::Event::Controllers(n) => {
                app.device_controllers = n;
                // No phone is listening any more: the PC is the speaker again.
                if n == 0 && app.device_speaker_phone {
                    set_speaker(app, false);
                }
            }
            device::Event::Notice(m) => log::info!("device: {m}"),
            device::Event::Closed => {
                // The session ended for good; the next frame starts a fresh one.
                app.device = None;
            }
        }
    }
    publish(app);
    // An idle window doesn't redraw on its own; the playhead still goes out.
    ctx.request_repaint_after(TICK_EVERY);
}

/// A controller's request, applied straight to the app: no jam gating, no
/// toasts. Device control is its own permission.
fn apply(app: &mut App, cmd: &serde_json::Value) {
    let k = cmd["k"].as_str().unwrap_or_default();
    match k {
        "toggle" => app.toggle(),
        "pause" => {
            if app.playing() {
                app.toggle();
            }
        }
        "resume" => {
            if !app.playing() {
                app.toggle();
            }
        }
        "skip" => app.next(),
        "prev" => app.prev(),
        "seek" => {
            let pos = cmd["pos"].as_f64().unwrap_or(0.0).max(0.0);
            app.apply(Action::Seek(pos as f32 / 1000.0));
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
        // A song tapped on the phone. "add" is what the first builds sent.
        "play" | "add" => {
            if let Some(track) = track_of(&cmd["track"]) {
                play_now(app, track);
            }
        }
        // Songs queued from the phone's song menu: next up, in their order, not now.
        "next" => {
            let tracks: Vec<Track> = match cmd["tracks"].as_array() {
                Some(rows) => rows.iter().filter_map(track_of).collect(),
                None => cmd["track"]
                    .as_object()
                    .and_then(|t| track_of(&serde_json::Value::Object(t.clone())))
                    .into_iter()
                    .collect(),
            };
            let entries: Vec<_> = tracks
                .into_iter()
                .map(|t| super::queue::Entry::new(t, None))
                .collect();
            if !entries.is_empty() {
                if app.queue.add_many(entries, true) {
                    app.play_current();
                } else {
                    app.prefetch_next();
                }
            }
        }
        // A playlist or an album started on the phone: the whole list.
        "queue" => {
            if let Some(tracks) = tracks_of(&cmd["tracks"]) {
                let index = cmd["index"].as_u64().unwrap_or(0) as usize;
                if !tracks.is_empty() {
                    let index = index.min(tracks.len() - 1);
                    app.play_list(tracks, index);
                }
            }
        }
        // A playlist added to the queue from the phone.
        "addmany" => {
            if let Some(tracks) = tracks_of(&cmd["tracks"]) {
                let entries: Vec<_> = tracks
                    .into_iter()
                    .map(|t| super::queue::Entry::new(t, None))
                    .collect();
                if app.queue.add_many(entries, false) {
                    app.play_current();
                }
            }
        }
        "shuffle" => {
            let on = cmd["on"].as_bool().unwrap_or(false);
            if app.queue.shuffled() != on {
                app.toggle_shuffle();
            }
        }
        "repeat" => {
            app.queue.repeat = match cmd["mode"].as_str() {
                Some("all") => Repeat::All,
                Some("one") => Repeat::One,
                _ => Repeat::Off,
            };
        }
        // Where the sound comes out: a phone asked to be the speaker, or
        // handed back to the PC.
        "speaker" => set_speaker(app, cmd["phone"].as_bool().unwrap_or(false)),
        "out" => {
            let name = cmd["name"].as_str().unwrap_or_default().to_owned();
            super::jam::switch_output(app, &name);
        }
        _ => {}
    }
}

/// A song starts now, right after the one playing: the rest of the queue
/// stays where it was, so what was next is still next.
fn play_now(app: &mut App, track: Track) {
    let at = app
        .queue
        .index
        .map_or(0, |i| i + 1)
        .min(app.queue.entries.len());
    if !app.queue.play_next(super::queue::Entry::new(track, None)) {
        app.queue.index = Some(at);
        app.queue.drop_explicit();
    }
    app.play_current();
}

/// The PC plays silently while a phone is the speaker: the song still runs,
/// so the queue and the playhead stay the PC's and the phone follows them.
fn set_speaker(app: &mut App, phone: bool) {
    if app.device_speaker_phone == phone {
        return;
    }
    app.device_speaker_phone = phone;
    app.audio.set_silent(phone);
}

/// A browse id (an artist's channel, an album): letters, digits, `-` and `_`,
/// up to 64 of them. It only goes into a YouTube request, never a file name.
fn browse_id_ok(id: &Option<String>) -> bool {
    id.as_deref().is_none_or(|s| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// A song as a phone sends it, checked before anything uses it: the id must be
/// a video ID (it ends up in file names) and every picture must be YouTube's
/// own. Names are cut short; they go into notifications and media controls.
fn track_of(v: &serde_json::Value) -> Option<Track> {
    let mut t = serde_json::from_value::<Track>(v.clone()).ok()?;
    t.title = t.title.chars().take(200).collect();
    for a in &mut t.artists {
        a.name = a.name.chars().take(100).collect();
        if !browse_id_ok(&a.id) {
            a.id = None;
        }
    }
    if let Some(album) = &mut t.album {
        album.name = album.name.chars().take(200).collect();
        if !browse_id_ok(&album.id) {
            t.album = None;
        }
    }
    crate::jam::peer_track(t)
}

fn tracks_of(v: &serde_json::Value) -> Option<Vec<Track>> {
    let rows = v.as_array()?;
    if rows.len() > MAX_TRACKS {
        return None;
    }
    rows.iter().map(track_of).collect()
}

/// Publish the whole state when it changed and the playhead at every jump and
/// on a timer. The queue, the index, the position: the PC's own, whatever it
/// happens to be playing.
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
    let pos_ms = pos.as_millis() as u64;
    let volume = app.audio.volume();
    let shuffle = app.queue.shuffled();
    let repeat = match app.queue.repeat {
        Repeat::Off => "off",
        Repeat::All => "all",
        Repeat::One => "one",
    };
    let phone = app.device_speaker_phone;

    let mut h = std::collections::hash_map::DefaultHasher::new();
    for entry in &app.queue.entries {
        entry.track.id.hash(&mut h);
    }
    index.hash(&mut h);
    vid.hash(&mut h);
    playing.hash(&mut h);
    shuffle.hash(&mut h);
    repeat.hash(&mut h);
    phone.hash(&mut h);
    let sig = h.finish();

    // Where the playhead should be by now if nothing moved it.
    let (jumped, vol_moved, due) = match app.device_last {
        None => (true, true, true),
        Some((was_pos, was_playing, was_vol, at)) => {
            let expected = if was_playing {
                was_pos.saturating_add(at.elapsed().as_millis() as u64)
            } else {
                was_pos
            };
            (
                (expected as i64 - pos_ms as i64).abs() > DRIFT_MS || playing != was_playing,
                (volume - was_vol).abs() >= VOL_STEP,
                at.elapsed() >= TICK_EVERY,
            )
        }
    };
    let changed = sig != app.device_sig;
    if !changed && !jumped && !vol_moved && !due {
        return;
    }
    let speaker = if phone { "phone" } else { "pc" };
    if changed {
        let first = index.saturating_sub(BEHIND);
        let mut bytes = 0usize;
        let queue: Vec<Track> = app
            .queue
            .entries
            .iter()
            .skip(first)
            .take(WINDOW)
            .filter_map(|e| {
                // Two pictures are plenty for a row, and keep the frame small.
                let mut t = e.track.clone();
                if t.thumbs.len() > 2 {
                    t.thumbs.sort_by_key(|th| std::cmp::Reverse(th.width));
                    t.thumbs.truncate(2);
                }
                bytes += serde_json::to_string(&t).map_or(0, |j| j.len());
                (bytes <= WINDOW_BYTES).then_some(t)
            })
            .collect();
        device.publish_state(serde_json::json!({
            "queue": queue,
            "first": first,
            "index": index,
            "vid": vid,
            "pos": pos_ms,
            "playing": playing,
            // The relay's validator expects the jam's member field; the
            // device channel has no members, so it carries an empty one.
            "by": {},
            "shuffle": shuffle,
            "repeat": repeat,
            "volume": volume,
            "speaker": speaker,
        }));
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
    } else {
        device.publish_tick(serde_json::json!({
            "vid": vid,
            "pos": pos_ms,
            "playing": playing,
            "shuffle": shuffle,
            "repeat": repeat,
            "volume": volume,
            "speaker": speaker,
            "i": index,
        }));
    }
    app.device_sig = sig;
    app.device_last = Some((pos_ms, playing, volume, Instant::now()));
}
