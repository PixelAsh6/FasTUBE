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
/// A phone says hello every few seconds while it's linked. One that stopped
/// for this long is off the "Play on" list: its app is closed, or it's asleep.
const PHONE_GONE: Duration = Duration::from_secs(45);
/// The channel counted fewer devices than are listed: after this long, a phone
/// whose last hello is older than `HELLO_STALE` is the one that left. A phone
/// that's there has said hello in the last ten seconds; one that's left,
/// fifteen ago at least.
const RECOUNT_WAIT: Duration = Duration::from_secs(15);
const HELLO_STALE: Duration = Duration::from_secs(12);
/// How many phones "Play on" lists.
const MAX_PHONES: usize = 8;
/// What a phone goes by there, at most.
const MAX_NAME: usize = 40;

/// A phone linked to this PC, as its hellos name it. It is a place to play:
/// picked in "Play on", the PC goes silent and that phone carries the sound.
#[derive(Debug)]
pub struct Phone {
    pub id: String,
    pub name: String,
    /// Its last hello.
    seen: Instant,
}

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
                if app.device_controllers != n {
                    log::info!(
                        "device: {n} controller{} connected",
                        if n == 1 { "" } else { "s" }
                    );
                }
                app.device_controllers = n;
                if n == 0 {
                    // No phone is listening any more: the PC is the speaker again.
                    app.device_phones.clear();
                    app.device_recount = None;
                    set_speaker(app, None);
                } else if app.device_phones.len() > n {
                    // One of them left. Which one shows when the rest say hello again.
                    app.device_recount = Some(Instant::now());
                }
            }
            device::Event::Notice(m) => log::info!("device: {m}"),
            device::Event::Closed => {
                // The session ended for good; the next frame starts a fresh one,
                // and the phones say hello again once they're back on it.
                app.device = None;
                app.device_phones.clear();
                app.device_recount = None;
                set_speaker(app, None);
            }
        }
    }
    forget_phones(app);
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
        "pause" => app.pause(),
        "resume" => app.resume(),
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
        // A phone says it's there: when it links, and every few seconds after.
        "hello" => hello(app, cmd),
        // A song already in the queue, by its index and id: up to play next, a copy
        // at the end, or out.
        "inq" => in_queue(app, cmd),
        // Where the sound comes out: a phone asked to be the speaker, or
        // handed back to the PC.
        "speaker" => {
            let id = cmd["id"].as_str().unwrap_or_default();
            let to = if cmd["phone"].as_bool() == Some(true) && browse_id_ok(&Some(id.to_owned())) {
                Some(id.to_owned())
            } else {
                None
            };
            // Listed before it's picked, so "Play on" shows where the sound goes.
            if let Some(id) = &to
                && phone_at(app, id).is_none()
            {
                add_phone(app, id.to_owned(), crate::tr!("settings-phone").to_string());
            }
            set_speaker(app, to);
        }
        // Where the PC plays is also handing the sound back to it.
        "out" => {
            let name = cmd["name"].as_str().unwrap_or_default().to_owned();
            set_speaker(app, None);
            super::jam::switch_output(app, &name);
        }
        _ => {}
    }
}

/// A phone's hello: its id and what to call it in "Play on". A name that is
/// nothing but control characters makes the phone unknown; the id is only ever
/// compared (the shape of a browse id: see `browse_id_ok`).
fn hello(app: &mut App, cmd: &serde_json::Value) {
    let id = cmd["id"].as_str().unwrap_or_default();
    let name: String = cmd["name"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() || !browse_id_ok(&Some(id.to_owned())) {
        return;
    }
    match app.device_phones.iter_mut().find(|p| p.id == id) {
        Some(phone) => {
            phone.name = name;
            phone.seen = Instant::now();
        }
        None => {
            log::info!("device: a phone linked: {name}");
            add_phone(app, id.to_owned(), name);
        }
    }
}

fn phone_at(app: &App, id: &str) -> Option<usize> {
    app.device_phones.iter().position(|p| p.id == id)
}

/// A song already queued, named by its place in the PC's queue and its video id
/// (a phone's row may be stale by the time the request lands): moved to play
/// after the one playing, copied to the end, or taken out. The song playing
/// stays where it is, and anything that names nothing in the queue is nothing.
fn in_queue(app: &mut App, cmd: &serde_json::Value) {
    let id = cmd["id"].as_str().unwrap_or_default();
    let current = app.queue.index;
    let at = cmd["index"]
        .as_u64()
        .map(|i| i as usize)
        .filter(|i| *i < app.queue.entries.len() && app.queue.entries[*i].track.id == id)
        .or_else(|| {
            app.queue
                .entries
                .iter()
                .enumerate()
                .find(|(i, e)| e.track.id == id && Some(*i) != current)
                .map(|(i, _)| i)
        });
    let Some(index) = at.filter(|i| Some(*i) != current) else {
        return;
    };
    match cmd["op"].as_str() {
        // Up to play after the one playing, as the PC's own queue menu does it.
        Some("next") => {
            let gap = app.queue.index.map_or(0, |c| c + 1);
            if app.queue.move_track(index, gap) {
                // The PC's own order now, which By listener would undo.
                app.jam.order = super::jam::Order::Added;
                app.prefetch_next();
            }
        }
        // A copy at the end of the queue.
        Some("end") => {
            let entry = app.queue.entries[index].clone();
            if app.queue.enqueue(entry) {
                app.play_current();
            }
        }
        // Out of the queue.
        Some("remove") if app.queue.remove(index).is_some() => app.prefetch_next(),
        _ => {}
    }
}

/// A phone on the list, newest last. A full list makes room by dropping the
/// oldest that isn't the speaker.
fn add_phone(app: &mut App, id: String, name: String) {
    if app.device_phones.len() >= MAX_PHONES {
        let oldest = app
            .device_phones
            .iter()
            .enumerate()
            .filter(|(_, p)| Some(&p.id) != app.device_speaker.as_ref())
            .min_by_key(|(_, p)| p.seen)
            .map(|(at, _)| at);
        match oldest {
            Some(at) => {
                app.device_phones.remove(at);
            }
            None => return,
        }
    }
    app.device_phones.push(Phone {
        id,
        name,
        seen: Instant::now(),
    });
}

/// Phones that stopped saying hello leave the "Play on" list. The speaker
/// stays on it while the channel counts it, so it picks the sound back up when
/// it returns; once it's gone for good, the PC makes the sound again.
fn forget_phones(app: &mut App) {
    if let Some(at) = app.device_recount
        && at.elapsed() >= RECOUNT_WAIT
    {
        app.device_recount = None;
        app.device_phones.retain(|p| p.seen.elapsed() < HELLO_STALE);
    }
    app.device_phones
        .retain(|p| p.seen.elapsed() < PHONE_GONE || Some(&p.id) == app.device_speaker.as_ref());
    if let Some(id) = app.device_speaker.clone()
        && phone_at(app, &id).is_none()
    {
        set_speaker(app, None);
    }
}

/// The phone carrying the sound, when one is.
pub fn speaker_phone(app: &App) -> Option<&Phone> {
    let id = app.device_speaker.as_deref()?;
    app.device_phones.get(phone_at(app, id)?)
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

/// A phone is the speaker (`Some` with its id): the PC plays silently while
/// the phone follows its song, its queue and its playhead. `None` is the PC's
/// own output.
pub(super) fn set_speaker(app: &mut App, phone: Option<String>) {
    if app.device_speaker == phone {
        return;
    }
    app.device_speaker = phone;
    app.audio
        .set_silent(app.device_speaker.is_some() || app.jam_silent);
}

/// A browse id (an artist's channel, an album): letters, digits, `-` and `_`,
/// up to 64 of them. It only goes into a YouTube request, never a file name.
/// A phone's id is held to the same shape; it is only ever compared.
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
        // A pause held for a song still on its way wins over the audio's own flag,
        // which says "playing" from the moment the song landed.
        None if app.buffering && app.pause_when_started => (app.audio.status.position(), false),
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
    let speaker = app.device_speaker.clone();

    let mut h = std::collections::hash_map::DefaultHasher::new();
    for entry in &app.queue.entries {
        entry.track.id.hash(&mut h);
    }
    index.hash(&mut h);
    vid.hash(&mut h);
    playing.hash(&mut h);
    shuffle.hash(&mut h);
    repeat.hash(&mut h);
    speaker.hash(&mut h);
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
    // The id of the phone that carries the sound, or the PC's own output.
    let speaker = speaker.as_deref().unwrap_or("pc");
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
