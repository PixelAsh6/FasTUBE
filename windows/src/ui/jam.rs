//! Group listening: the page (start, join, the room), the host sending its playback
//! to the room, and guests following it. The connection itself is `crate::jam`.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use fast_qr::ECL;
use fast_qr::qr::QRBuilder;

use super::pages::{divider, page_title, section_label, setting_row, settings_card, toggle};
use super::widgets::{icon_at, named, paint_remote, pill};
use super::{Action, App, Page};
use crate::audio::AudioCmd;
use crate::jam::{Cmd, Event, Jam, Member, RoomState, Tick};
use crate::model::Target;
use crate::theme::{self, icon};

/// Guests further than this from the host jump to where the host is.
const MAX_DRIFT: Duration = Duration::from_millis(350);
/// The host re-sends its position this often while playing, so drift gets corrected.
const TICK_EVERY: Duration = Duration::from_secs(15);
/// Songs before / after the current one sent to guests (liked-songs queues are huge).
const BEFORE: usize = 20;
const AFTER: usize = 100;
/// Songs one guest may have waiting in the queue at once.
const GUEST_WAITING: usize = 5;

#[derive(Default)]
pub struct Session {
    conn: Option<Jam>,
    /// We started the room (until the server says who the host is).
    created: bool,
    welcomed: bool,
    reconnecting: bool,
    you: String,
    host: String,
    control: bool,
    /// Guests may add songs.
    queue: bool,
    /// The guests play the song too (the old behaviour) or only follow it in silence.
    /// The host's choice, told to the guests with the room's state.
    audio: bool,
    pub members: Vec<Member>,
    /// Who added which song (video ID → name), for songs guests added.
    pub by: HashMap<String, String>,
    /// Who added which song (video ID → member ID).
    pub owner: HashMap<String, String>,
    /// The code typed on the page.
    code_input: String,
    /// The name others see (saved); empty: the account's name.
    pub name: String,
    error: Option<String>,

    // host
    /// Fingerprint of the last state sent, and where playback was then.
    sent_sig: u64,
    sent: Option<(Tick, Instant)>,
    /// Index in our queue of the first song sent (guests' indexes are relative to it).
    sent_from: usize,

    // guest
    /// The host's latest position.
    last: Option<(Tick, Instant)>,
    /// The song we started for the room, and when we asked for it.
    loaded: Option<String>,
    /// The last song reported to YouTube as played, so pauses don't count it twice.
    reported: Option<String>,
    load_started: Option<Instant>,
    /// How long songs take to start here, so they're opened that far ahead.
    load_ms: u64,
    /// The volume the room was last told about, and when: the host's slider
    /// broadcasts it, coalesced to stay inside the server's rate limit.
    vol_sent: Option<(f32, Instant)>,
    /// Steps of the YTM_JAM_SCRIPT dev hook already run.
    script_done: usize,
}

impl Session {
    pub fn active(&self) -> bool {
        self.conn.is_some()
    }

    pub fn is_host(&self) -> bool {
        self.active()
            && if self.welcomed {
                self.you == self.host
            } else {
                self.created
            }
    }

    /// In a room someone else hosts: playback follows the host.
    pub fn guest(&self) -> bool {
        self.active() && !self.is_host()
    }

    /// A guest the host hasn't let control playback.
    pub fn guest_without_control(&self) -> bool {
        self.guest() && !self.control
    }

    /// The room's code, once it has let you in.
    pub fn code(&self) -> Option<&str> {
        self.conn
            .as_ref()
            .filter(|_| self.welcomed)
            .map(|c| c.code.as_str())
    }

    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    fn leave(&mut self) {
        // is_host() depends on conn still being present.
        let host = self.is_host();
        if let Some(c) = self.conn.take() {
            if host {
                c.end();
            }
            c.leave();
        }
    }
}

fn my_name(app: &App) -> String {
    [Some(app.jam.name.clone()), app.account_name.clone()]
        .into_iter()
        .flatten()
        .map(|n| n.trim().to_owned())
        .find(|n| !n.is_empty())
        .unwrap_or_else(|| crate::tr!("jam-guest").to_owned())
}

/// Our picture for the room: the account's, only if it's a YouTube image link
/// (the relay takes those alone).
fn my_avatar(app: &App) -> Option<String> {
    app.account_avatar
        .as_deref()
        .filter(|u| u.len() <= 200 && crate::jam::youtube_image(u))
        .map(|u| u.to_owned())
}

/// A new session, keeping what the page holds (the typed code, the name).
fn fresh(app: &mut App, created: bool) {
    let code_input = std::mem::take(&mut app.jam.code_input);
    let name = std::mem::take(&mut app.jam.name);
    app.jam = Session {
        created,
        code_input,
        name,
        // The host's toggles as last left: a new room opens the way they like it. A
        // guest starts silent: the host's choice comes with the room's state.
        queue: app.jam_add,
        control: app.jam_control,
        audio: created && app.jam_audio,
        load_ms: 800,
        ..Default::default()
    };
}

pub fn start(app: &mut App) {
    start_with(app, crate::jam::new_code());
}

fn start_with(app: &mut App, code: String) {
    if crate::jam::relay().is_none() {
        app.jam.error = Some(crate::tr!("jam-no-relay").into());
        return;
    }
    leave(app);
    fresh(app, true);
    app.jam.conn = Some(Jam::start(
        &app.backend,
        code,
        true,
        my_name(app),
        false,
        my_avatar(app),
    ));
    // The host hears the room.
    app.audio.set_silent(false);
    // Guests get the host's exact upload: a song version standing in for a music video
    // goes back to the video, from the same point.
    app.play_listed_upload();
}

pub fn join(app: &mut App, code: &str) {
    if crate::jam::relay().is_none() {
        app.jam.error = Some(crate::tr!("jam-no-relay").into());
        return;
    }
    let Some(code) = crate::jam::normalize_code(code) else {
        app.jam.error = Some(crate::tr!("jam-code-length").into());
        return;
    };
    if app.jam.conn.as_ref().is_some_and(|c| c.code == code) {
        return;
    }
    leave(app);
    fresh(app, false);
    app.jam.conn = Some(Jam::start(
        &app.backend,
        code,
        false,
        my_name(app),
        false,
        my_avatar(app),
    ));
    // A guest hears nothing until the host's state says they may.
    app.audio.set_silent(true);
    app.play_listed_upload();
}

/// Leave the room (the host ends it for everyone). Playback carries on locally.
pub fn leave(app: &mut App) {
    app.jam.leave();
    fresh(app, false);
    // The room's silence was the host's choice: it goes with the room.
    app.audio.set_silent(false);
    // A guest's queue was the host's: hidden explicit songs leave it.
    app.queue.drop_explicit();
}

/// Dev hooks: YTM_JAM_HOST=<code> starts a room with that code, YTM_JAM_JOIN=<code> joins one.
pub fn dev_hooks(app: &mut App) {
    if let Some(code) = super::dev_var("YTM_JAM_HOST").and_then(crate::jam::normalize_code) {
        app.go(Page::Jam);
        start_with(app, code);
    } else if let Some(code) = super::dev_var("YTM_JAM_JOIN") {
        app.go(Page::Jam);
        join(app, code);
    }
}

/// Dev hook: YTM_JAM_SCRIPT="<secs>:<action>,…" presses buttons at those app times, as
/// whoever this instance is (a guest's go to the host as requests). Actions: skip, prev,
/// toggle, seek=<secs>, add=<videoId>, control=on|off.
pub fn dev_script(app: &mut App, ctx: &egui::Context, now: f64) {
    let Some(script) = super::dev_var("YTM_JAM_SCRIPT") else {
        return;
    };
    for (i, step) in script.split(',').enumerate() {
        let Some((t, act)) = step.split_once(':') else {
            continue;
        };
        let Ok(t) = t.parse::<f64>() else { continue };
        if i < app.jam.script_done {
            continue;
        }
        if now < t {
            // A paused app doesn't redraw on its own.
            ctx.request_repaint_after(Duration::from_secs_f64(t - now));
            break;
        }
        app.jam.script_done = i + 1;
        log::info!("jam: script {act}");
        match act {
            "skip" => app.next(),
            "prev" => app.prev(),
            "toggle" => app.toggle(),
            "control=on" => set_control(app, true, app.jam.queue),
            "control=off" => set_control(app, false, app.jam.queue),
            "queue=on" => set_control(app, app.jam.control, true),
            "queue=off" => set_control(app, app.jam.control, false),
            a if a.starts_with("add=") => {
                let track = crate::model::Track {
                    id: a[4..].to_owned(),
                    title: "Test song".into(),
                    artists: vec![],
                    ..Default::default()
                };
                app.apply(Action::Enqueue(track));
            }
            a if a.starts_with("seek=") => {
                if let Ok(s) = a[5..].parse() {
                    app.apply(Action::Seek(s));
                }
            }
            _ => {}
        }
    }
}

/// A link (or a code from another launch) asked to join a room: its code is filled in on
/// the page, and joining waits for Join, so a web page can't put anyone in a room.
pub fn open_link(app: &mut App, code: String) {
    app.go(Page::Jam);
    let normalized = crate::jam::normalize_code(&code);
    if normalized.is_some()
        && app.jam.conn.as_ref().map(|c| Some(&c.code)) == Some(normalized.as_ref())
    {
        return;
    }
    app.jam.code_input = normalized.unwrap_or(code);
    app.jam.error = None;
    if app.jam.conn.is_some() {
        app.toast(crate::tr!("jam-leave-before-joining"));
    }
}

/// Every frame: handle what arrived, then (host) send changes or (guest) catch up.
pub fn tick(app: &mut App) {
    let Some(conn) = &app.jam.conn else { return };
    let mut events = Vec::new();
    while let Some(e) = conn.try_recv() {
        events.push(e);
    }
    for e in events {
        on_event(app, e);
    }
    if !app.jam.welcomed || app.jam.reconnecting {
        return;
    }
    if app.jam.is_host() {
        host_send(app);
    } else {
        guest_follow(app);
    }
}

fn on_event(app: &mut App, e: Event) {
    let s = &mut app.jam;
    // The host's remembered toggles, pushed once the room is up (the borrow of
    // `s` ends with the match, and the push goes out after it).
    let mut push_control: Option<(bool, bool)> = None;
    match e {
        // The host's slider moved: follow it here, too (one playback, one volume).
        Event::Volume(v) => {
            app.audio.set_volume(v.clamp(0.0, 1.0));
        }
        Event::Welcome {
            you,
            host,
            control,
            queue,
            members,
        } => {
            let rejoin = s.welcomed;
            s.welcomed = true;
            s.reconnecting = false;
            s.error = None;
            s.you = you;
            s.host = host;
            s.control = control;
            s.queue = queue;
            s.members = members;
            // Send our state straight away when hosting.
            s.sent_sig = 0;
            // The room comes up with the server's defaults; the host's remembered
            // toggles go out over them.
            if s.is_host() && (s.control != app.jam_control || s.queue != app.jam_add) {
                push_control = Some((app.jam_control, app.jam_add));
                s.control = app.jam_control;
                s.queue = app.jam_add;
            }
            if !rejoin && s.created {
                app.toast(crate::tr!("jam-started"));
            } else if !rejoin {
                app.toast(crate::tr!("jam-joined"));
            }
        }
        Event::Members { host, members } => {
            let promoted = s.you != s.host && host == s.you;
            s.host = host;
            s.members = members;
            if promoted {
                s.sent_sig = 0;
                // The room is ours now: the music is ours to hear.
                app.audio.set_silent(false);
                // The queue is ours now: hidden explicit songs leave it.
                app.queue.drop_explicit();
                app.toast(crate::tr!("jam-became-host"));
            }
        }
        Event::Control { on, queue } => {
            s.control = on;
            s.queue = queue;
        }
        Event::State(state, at) => {
            if s.is_host() {
                return;
            }
            apply_state(app, state, at);
        }
        Event::Tick(t, at) => {
            if s.is_host() {
                return;
            }
            app.jam.last = Some((t, at));
            sync(app);
        }
        Event::Req { from, name, cmd } => {
            log::info!("jam: {name} asks {cmd:?}");
            host_request(app, from, name, cmd);
        }
        Event::Notice(m) => {
            log::info!("jam: {m}");
            app.toast(m);
        }
        Event::Reconnecting => s.reconnecting = true,
        Event::Closed(msg) => {
            let first = !s.welcomed;
            leave(app);
            if first {
                app.jam.error = Some(msg);
            } else {
                app.toast(msg);
            }
        }
    }
    if let Some((on, queue)) = push_control
        && let Some(c) = &app.jam.conn
    {
        c.set_control(on, queue);
    }
}

// ------------------------------------------------------------------------ host

/// The part of the queue the room sees, the playing song's position, and a signature
/// of what would be sent: it runs every frame, so the state itself is only built
/// (`host_state`) when the signature changed.
fn host_tick(app: &App) -> (std::ops::Range<usize>, Tick, u64) {
    let index = app.queue.index.unwrap_or(0);
    let from = index.saturating_sub(BEFORE);
    let to = (index + AFTER).min(app.queue.tracks.len()).max(from);
    let vid = app.current().map(|t| t.id.clone()).unwrap_or_default();
    let (pos, playing) = match app.resume_at {
        Some(at) => (at, false),
        None => (app.audio.status.position(), app.playing()),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in app.queue.tracks.get(from..to).unwrap_or_default() {
        t.id.hash(&mut h);
    }
    (index - from).hash(&mut h);
    vid.hash(&mut h);
    playing.hash(&mut h);
    app.generation.hash(&mut h);
    // The listening mode rides in the state, so a change of it has to send one.
    app.jam.audio.hash(&mut h);
    (
        from..to,
        Tick {
            vid,
            pos: pos.as_millis() as u64,
            playing,
        },
        h.finish() | 1,
    )
}

fn host_state(app: &App, range: std::ops::Range<usize>, tick: &Tick) -> RoomState {
    let index = app.queue.index.unwrap_or(0) - range.start;
    let queue = app
        .queue
        .tracks
        .get(range)
        .map(<[_]>::to_vec)
        .unwrap_or_default();
    let ids: std::collections::HashSet<&str> = queue.iter().map(|t| t.id.as_str()).collect();
    let pick = |m: &HashMap<String, String>| {
        m.iter()
            .filter(|(id, _)| ids.contains(id.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let (by, owner) = (pick(&app.jam.by), pick(&app.jam.owner));
    RoomState {
        queue,
        index,
        by,
        owner,
        vid: tick.vid.clone(),
        pos: tick.pos,
        playing: tick.playing,
        audio: app.jam.audio,
    }
}

fn host_send(app: &mut App) {
    // A song still loading has no real position yet: send once it plays.
    if app.buffering {
        return;
    }
    let (range, tick, sig) = host_tick(app);
    let now = Instant::now();
    if app.jam.conn.is_none() {
        return;
    }
    let state = (sig != app.jam.sent_sig).then(|| host_state(app, range, &tick));
    let s = &mut app.jam;
    let Some(conn) = &s.conn else { return };
    if let Some(state) = state {
        log::info!(
            "jam: sending state ({} songs, {} KB, {} at {} ms, playing {})",
            state.queue.len(),
            serde_json::to_vec(&state).map_or(0, |v| v.len() / 1024),
            state.vid,
            state.pos,
            state.playing
        );
        conn.send_state(&state);
        s.sent_sig = sig;
        s.sent_from = app.queue.index.unwrap_or(0).saturating_sub(BEFORE);
        s.sent = Some((tick, now));
        return;
    }
    // The group volume follows the host's slider; a change broadcasts, coalesced
    // to the server's rate limit.
    let vol = app.audio.volume();
    let due = s.vol_sent.is_none_or(|(v, at)| {
        (v - vol).abs() > 0.004 && at.elapsed() >= Duration::from_millis(250)
    });
    if due {
        conn.broadcast_volume(vol);
        s.vol_sent = Some((vol, now));
    }
    let Some((sent, at)) = &s.sent else { return };
    // A seek: the position moved away from where it should be.
    let expected = sent.position_at(*at).as_millis() as i64;
    let jumped = (expected - tick.pos as i64).abs() > 1500;
    if jumped || (tick.playing && at.elapsed() >= TICK_EVERY) {
        log::debug!("jam: sending tick at {} ms", tick.pos);
        conn.send_tick(&tick);
        s.sent = Some((tick, now));
    }
}

/// Songs `member` added that haven't played yet.
fn waiting(app: &App, member: &str) -> usize {
    let start = app.queue.index.map_or(0, |i| i + 1);
    app.queue
        .tracks
        .get(start..)
        .unwrap_or_default()
        .iter()
        .filter(|t| app.jam.owner.get(&t.id).is_some_and(|m| m == member))
        .count()
}

// ------------------------------------------------------------------ trusted home

/// The trusted-home room: a second, quiet host connection the phone walks into on
/// its own (both sides derive the room's code from the Cloudflare account id). It
/// runs beside any party group, and carries nothing the UI needs - just the host's
/// sends and the guests' requests.
pub struct HomeRoom {
    conn: Jam,
    sent_sig: u64,
    sent_from: usize,
    sent: Option<(Tick, Instant)>,
    vol_sent: Option<(f32, Instant)>,
}

/// Spawn, drive, and retire the home room. Called beside `tick` every frame.
pub fn home_tick(app: &mut App) {
    if !app.jam_home {
        if let Some(mut home) = app.home_room.take() {
            home.conn.leave();
        }
        return;
    }
    if app.home_room.is_none() {
        let (Some(account), Some(_relay)) =
            (app.relay_account.clone(), crate::jam::relay())
        else {
            return;
        };
        let Some(code) = crate::jam::home_code(&account) else {
            return;
        };
        app.home_room = Some(HomeRoom {
            conn: Jam::start(
                &app.backend,
                code,
                true,
                my_name(app),
                false,
                my_avatar(app),
            ),
            sent_sig: 0,
            sent_from: 0,
            sent: None,
            vol_sent: None,
        });
        return;
    }
    let Some(home) = app.home_room.as_mut() else { unreachable!() };
    let mut requests = Vec::new();
    let mut closed = false;
    while let Some(e) = home.conn.try_recv() {
        match e {
            Event::Req { from, name, cmd } => requests.push((from, name, cmd)),
            // The room is gone for good (an idle wipe, a relay restart): the home
            // connection comes back on a later tick, fresh.
            Event::Closed(_) => closed = true,
            _ => {}
        }
    }
    let sent_from = home.sent_from;
    drop(home);
    if closed {
        if let Some(mut home) = app.home_room.take() {
            home.conn.leave();
        }
        return;
    }
    let has_requests = !requests.is_empty();
    for (from, name, cmd) in requests {
        apply_cmd(app, &from, &name, cmd, sent_from, true);
    }
    if app.buffering {
        return;
    }
    let (range, tick, sig) = host_tick(app);
    let needs_state = has_requests || sig != app.home_room.as_ref().unwrap().sent_sig;
    let state = needs_state.then(|| host_state(app, range, &tick));
    let now = Instant::now();
    let Some(home) = app.home_room.as_mut() else { unreachable!() };
    if let Some(state) = state {
        home.conn.send_state(&state);
        home.sent_sig = sig;
        home.sent_from = app.queue.index.unwrap_or(0).saturating_sub(BEFORE);
        home.sent = Some((tick, now));
        return;
    }
    let vol = app.audio.volume();
    let due = home.vol_sent.is_none_or(|(v, at)| {
        (v - vol).abs() > 0.004 && at.elapsed() >= Duration::from_millis(250)
    });
    if due {
        home.conn.broadcast_volume(vol);
        home.vol_sent = Some((vol, now));
    }
    let Some((sent, at)) = &home.sent else { return };
    let expected = sent.position_at(*at).as_millis() as i64;
    let jumped = (expected - tick.pos as i64).abs() > 1500;
    if jumped || (tick.playing && at.elapsed() >= TICK_EVERY) {
        home.conn.send_tick(&tick);
        home.sent = Some((tick, now));
    }
}

fn host_request(app: &mut App, from: String, name: String, cmd: Cmd) {
    if !app.jam.is_host() {
        return;
    }
    let sent_from = app.jam.sent_from;
    apply_cmd(app, &from, &name, cmd, sent_from, false);
}

/// The body of a guest's request, shared by the party host and the home room: the
/// queue and playback move here, where the music is. `from_home` skips the party's
/// waiting limit (the phone is trusted) and carries its own state window.
fn apply_cmd(
    app: &mut App,
    from: &str,
    name: &str,
    cmd: Cmd,
    sent_from: usize,
    from_home: bool,
) {
    if let Cmd::Add { track } | Cmd::Next { track } = &cmd {
        // The host's setting decides what the jam plays.
        if app.hide_explicit && track.explicit {
            app.toast(crate::tr!("jam-explicit-skipped", name = name));
            return;
        }
        // Their app checks this too; two adds can cross the latest state, though.
        if !from_home && waiting(app, from) >= GUEST_WAITING && from != app.jam.you {
            log::info!("jam: {name} already has {GUEST_WAITING} songs waiting");
            return;
        }
        app.jam.owner.insert(track.id.clone(), from.to_owned());
    }
    match cmd {
        // A remote steering the room: the volume moves here, where playback is.
        Cmd::Vol { v } => app.audio.set_volume(v.clamp(0.0, 1.0)),
        Cmd::Add { track } | Cmd::Next { track } if track.id.is_empty() => {}
        Cmd::Add { track } => {
            app.toast(crate::tr!(
                "jam-guest-added",
                name = name,
                title = track.title.as_str()
            ));
            app.jam.by.insert(track.id.clone(), name.to_owned());
            let Some(i) = app.queue.index else {
                app.queue.tracks.push(track);
                app.queue.index = Some(app.queue.tracks.len() - 1);
                app.play_current();
                return;
            };
            // After the current song and the other songs people added, ahead of autoplay.
            let mut at = i + 1;
            while app
                .queue
                .tracks
                .get(at)
                .is_some_and(|t| app.jam.by.contains_key(&t.id))
            {
                at += 1;
            }
            app.queue
                .tracks
                .insert(at.min(app.queue.tracks.len()), track);
            app.prefetch_next();
        }
        Cmd::Next { track } => {
            app.toast(crate::tr!(
                "jam-guest-queued-next",
                name = name,
                title = track.title.as_str()
            ));
            app.jam.by.insert(track.id.clone(), name.to_owned());
            let at = app
                .queue
                .index
                .map_or(0, |i| i + 1)
                .min(app.queue.tracks.len());
            app.queue.tracks.insert(at, track);
            if app.queue.index.is_none() {
                app.queue.index = Some(0);
                app.play_current();
            } else {
                app.prefetch_next();
            }
        }
        // The server only passes these on while guests may control playback.
        Cmd::Toggle => app.toggle(),
        Cmd::Skip => app.next(),
        Cmd::Prev => app.prev(),
        Cmd::Seek { pos } => app.apply(Action::Seek(pos as f32 / 1000.0)),
        Cmd::Jump { index } => {
            let i = sent_from + index;
            if i < app.queue.tracks.len() {
                app.queue.index = Some(i);
                app.queue.drop_explicit();
                app.play_current();
            }
        }
    }
}

/// Host: what guests may do (control playback, add songs).
fn set_control(app: &mut App, on: bool, queue: bool) {
    app.jam.control = on;
    app.jam.queue = queue;
    // Remembered for the next room.
    app.jam_add = queue;
    app.jam_control = on;
    if let Some(c) = &app.jam.conn {
        c.set_control(on, queue);
    }
}

/// Host: the guests play the song too, or only follow it in silence.
fn set_audio(app: &mut App, on: bool) {
    app.jam.audio = on;
    // Remembered for the next room.
    app.jam_audio = on;
    // The room's state carries it, so the guests hear about it at once.
    app.jam.sent_sig = 0;
}

// ----------------------------------------------------------------------- guest

fn apply_state(app: &mut App, state: RoomState, at: Instant) {
    let tick = Tick {
        vid: state.vid.clone(),
        pos: state.pos,
        playing: state.playing,
    };
    app.jam.by = state.by;
    app.jam.owner = state.owner;
    // The host's choice: the guests play the song too, or only follow it in silence.
    app.jam.audio = state.audio;
    app.audio.set_silent(!state.audio);
    app.queue_source = None;
    app.queue.fill = None;
    // The host's queue, in the host's order.
    app.queue.clear_shuffle();
    app.play_pending = None;
    if state.queue.is_empty() {
        app.queue.tracks.clear();
        app.queue.index = None;
        app.jam.loaded = None;
        app.audio.send(AudioCmd::Stop);
        app.jam.last = None;
        return;
    }
    app.queue.index = Some(state.index.min(state.queue.len() - 1));
    app.queue.tracks = state.queue;
    app.jam.last = Some((tick, at));
    sync(app);
}

/// Get playback to where the host is.
fn sync(app: &mut App) {
    let Some((tick, at)) = app.jam.last.clone() else {
        return;
    };
    if tick.vid.is_empty() {
        return;
    }
    // A tick can name a song before its state arrives: wait for the state then.
    if app.current_id() != Some(tick.vid.as_str()) {
        match app.queue.tracks.iter().position(|t| t.id == tick.vid) {
            Some(i) => app.queue.index = Some(i),
            None => return,
        }
    }
    let target = tick.position_at(at);
    if app.jam.loaded.as_deref() != Some(tick.vid.as_str()) || app.resume_at.is_some() {
        if tick.playing {
            // Opened a little ahead: by the time it starts, the host is there.
            let ahead = Duration::from_millis(app.jam.load_ms);
            // Joining a song counts as a play; catching up on the same one doesn't.
            let report = app.jam.reported.as_deref() != Some(tick.vid.as_str());
            app.jam.reported = Some(tick.vid.clone());
            app.jam.loaded = Some(tick.vid.clone());
            app.jam.load_started = Some(Instant::now());
            app.play_current_at(target + ahead, report);
        } else if app.jam.loaded.as_deref() != Some(tick.vid.as_str())
            || app.resume_at != Some(target)
        {
            // Paused: show the song at the host's position without loading it.
            app.audio.send(AudioCmd::Stop);
            app.jam.loaded = None;
            app.resume_at = Some(target);
            app.audio
                .status
                .position_ms
                .store(target.as_millis() as u64, Ordering::Relaxed);
            app.audio.status.duration_ms.store(
                app.current()
                    .and_then(|t| t.duration)
                    .map_or(0, |d| d as u64 * 1000),
                Ordering::Relaxed,
            );
            app.request_art();
            if let Some(t) = app.current().cloned() {
                app.show_in_media(&t);
            }
        }
        return;
    }
    if app.buffering {
        return;
    }
    if tick.playing != app.playing() {
        app.audio.send(if tick.playing {
            AudioCmd::Resume
        } else {
            AudioCmd::Pause
        });
    }
    let pos = app.audio.status.position_smooth();
    let off = pos.as_millis() as i64 - target.as_millis() as i64;
    log::debug!(
        "jam: {off:+} ms from the host (at {} ms, host {} ms)",
        pos.as_millis(),
        target.as_millis()
    );
    if off.unsigned_abs() > MAX_DRIFT.as_millis() as u64 {
        log::info!("jam: {off:+} ms from the host, seeking");
        app.audio.send(if tick.playing {
            AudioCmd::SeekLive {
                pos: target,
                at: Instant::now(),
            }
        } else {
            AudioCmd::Seek(target)
        });
    }
}

fn guest_follow(app: &mut App) {
    // A guest hears nothing until the host says they may: the room's state carries
    // the choice, and before it arrives the room is silent.
    app.audio.set_silent(!app.jam.audio);
    // A song we started for the room just began: learn how long that took, and
    // line up with the host.
    if let Some(t) = app.jam.load_started
        && !app.buffering
        && app.playing()
    {
        app.jam.load_started = None;
        let took = t.elapsed().as_millis() as u64;
        app.jam.load_ms = ((app.jam.load_ms + took.min(8000)) / 2).max(200);
        if let Some((tick, at)) = &app.jam.last {
            let off = app.audio.status.position().as_millis() as i64
                - tick.position_at(*at).as_millis() as i64;
            log::info!("jam: song started after {took} ms, {off:+} ms from the host");
        }
        sync(app);
    }
}

/// Ask the host to do something (as a guest).
pub fn request(app: &mut App, cmd: Cmd) {
    if cmd.is_control() && !app.jam.control {
        app.toast(crate::tr!("jam-host-only-playback"));
        return;
    }
    if !cmd.is_control() && !app.jam.queue {
        app.toast(crate::tr!("jam-adding-off"));
        return;
    }
    if let Cmd::Add { track } | Cmd::Next { track } = &cmd
        && app.explicit_hidden(track)
    {
        return;
    }
    if !cmd.is_control() && waiting(app, &app.jam.you) >= GUEST_WAITING {
        log::info!("jam: {GUEST_WAITING} songs already waiting");
        app.toast(crate::tr!("jam-queue-limit", count = GUEST_WAITING));
        return;
    }
    match &cmd {
        Cmd::Add { .. } => app.toast(crate::tr!("jam-added")),
        Cmd::Next { .. } => app.toast(crate::tr!("jam-next")),
        _ => {}
    }
    if let Some(c) = &app.jam.conn {
        c.request(cmd);
    }
}

/// A guest's action: things that would change the room's playback go to the host
/// instead. Returns the action if it should run locally.
pub fn guest_action(app: &mut App, a: Action) -> Option<Action> {
    match a {
        Action::Play(tracks, i) | Action::PlayFound(tracks, i) => {
            if let Some(t) = tracks.into_iter().nth(i) {
                if app.current_id() == Some(t.id.as_str()) {
                    request(app, Cmd::Toggle);
                } else {
                    request(app, Cmd::Add { track: t });
                }
            }
        }
        Action::Open(Target::Song(t)) | Action::Radio(t) | Action::Enqueue(t) => {
            request(app, Cmd::Add { track: t })
        }
        Action::PlayNext(t) => request(app, Cmd::Next { track: t }),
        Action::PlayCollection(..) | Action::Shuffle(_) => app.toast(crate::tr!("jam-add-one")),
        Action::QueueJump(i) => request(app, Cmd::Jump { index: i }),
        Action::QueueRemove(_) => app.toast(crate::tr!("jam-host-only-queue")),
        Action::QueueClear => app.toast(crate::tr!("jam-host-only-queue")),
        Action::QueueMoveSection { .. } | Action::QueueInsertInto { .. } => {
            app.toast(crate::tr!("jam-host-only-queue"))
        }
        Action::Seek(secs) => request(
            app,
            Cmd::Seek {
                pos: (secs.max(0.0) * 1000.0) as u64,
            },
        ),
        Action::TogglePlay => request(app, Cmd::Toggle),
        a => return Some(a),
    }
    None
}

// ------------------------------------------------------------------------ page

pub fn page(app: &mut App, ui: &mut Ui) {
    let avail = ui.available_width();
    let w = avail.min(720.0);
    ui.horizontal(|ui| {
        ui.add_space(((avail - w) / 2.0).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(w);
            page_title(ui, crate::tr!("nav-listen-together"));
            if app.jam.active() {
                room(app, ui);
            } else {
                lobby(app, ui);
            }
        });
    });
}

fn dim(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::regular(13.5))
            .color(theme::text_dim()),
    );
}

fn lobby(app: &mut App, ui: &mut Ui) {
    dim(ui, crate::tr!("jam-intro"));
    section_label(ui, crate::tr!("jam-start"), None);
    let mut start_now = false;
    settings_card(ui, |ui| {
        let hint = app
            .account_name
            .clone()
            .unwrap_or_else(|| crate::tr!("jam-guest").to_owned());
        setting_row(
            ui,
            crate::tr!("jam-name"),
            Some(crate::tr!("jam-name-desc")),
            |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(200.0, 36.0), Sense::hover());
                ui.painter().rect_filled(rect, 10.0, theme::glass(0.08));
                let inner = rect.shrink2(vec2(12.0, 4.0));
                let edit = ui.put(
                    inner,
                    egui::TextEdit::singleline(&mut app.jam.name)
                        .hint_text(RichText::new(hint).color(theme::text_faint()))
                        .font(theme::regular(14.0))
                        .char_limit(32)
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(inner.width()),
                );
                // Enter in the name box starts, like the pill.
                start_now |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        divider(ui);
        setting_row(
            ui,
            crate::tr!("jam-host-session"),
            Some(crate::tr!("jam-host-desc")),
            |ui| {
                if pill(ui, crate::tr!("jam-start-button"), Some(icon::USERS), true).clicked() {
                    start_now = true;
                }
            },
        );
    });
    if start_now {
        start(app);
    }
    section_label(ui, crate::tr!("jam-join-session"), None);
    settings_card(ui, |ui| {
        ui.add_space(12.0);
        dim(ui, crate::tr!("jam-join-desc"));
        ui.add_space(10.0);
        let mut join_now = false;
        // Button on the right edge, the field filling the rest, both one height.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 42.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                join_now |= pill(ui, crate::tr!("jam-join-button"), None, true).clicked();
                ui.add_space(10.0);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                ui.painter().rect_filled(rect, 10.0, theme::glass(0.08));
                let inner = rect.shrink2(vec2(14.0, 4.0));
                let edit = ui.put(
                    inner,
                    egui::TextEdit::singleline(&mut app.jam.code_input)
                        .hint_text(RichText::new("ABC234").color(theme::text_faint()))
                        .font(theme::semibold(16.0))
                        .char_limit(8)
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(inner.width()),
                );
                if edit.changed() {
                    app.jam.error = None;
                }
                join_now |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        if join_now {
            let code = app.jam.code_input.clone();
            join(app, &code);
        }
        if let Some(e) = &app.jam.error {
            ui.add_space(8.0);
            ui.label(
                RichText::new(e)
                    .font(theme::regular(13.0))
                    .color(theme::RED),
            );
        }
        ui.add_space(14.0);
    });
}

fn room(app: &mut App, ui: &mut Ui) {
    let code = app
        .jam
        .conn
        .as_ref()
        .map(|c| c.code.clone())
        .unwrap_or_default();
    let host = app.jam.is_host();
    let status = if !app.jam.welcomed {
        Some(crate::tr!("jam-connecting"))
    } else if app.jam.reconnecting {
        Some(crate::tr!("jam-reconnecting"))
    } else {
        None
    };
    settings_card(ui, |ui| {
        ui.add_space(16.0);
        dim(
            ui,
            if host {
                crate::tr!("jam-share-code")
            } else {
                crate::tr!("jam-you-joined")
            },
        );
        ui.add_space(6.0);
        let spaced: String = code
            .chars()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        ui.label(
            RichText::new(spaced)
                .font(theme::bold(40.0))
                .color(theme::text()),
        );
        if let Some(s) = status {
            ui.horizontal(|ui| {
                super::widgets::loader(ui);
                dim(ui, s);
            });
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if pill(ui, crate::tr!("ui-copy-link"), Some(icon::LINK), true).clicked() {
                app.share_pending = Some(crate::jam::share_link(&code));
                app.toast(crate::tr!("status-link-copied"));
            }
            ui.add_space(8.0);
            if pill(ui, crate::tr!("jam-copy-code"), Some(icon::COPY), false).clicked() {
                app.share_pending = Some(code.clone());
                app.toast(crate::tr!("jam-code-copied"));
            }
        });
        ui.add_space(16.0);
    });

    section_label(ui, crate::tr!("settings-playback"), None);
    settings_card(ui, |ui| {
        if host {
            let (mut queue, mut on, mut audio) = (app.jam.queue, app.jam.control, app.jam.audio);
            setting_row(
                ui,
                crate::tr!("jam-allow-add"),
                Some(crate::tr!("jam-allow-add-desc")),
                |ui| {
                    if toggle(ui, &mut queue, crate::tr!("jam-allow-add")).changed() {
                        set_control(app, on, queue);
                    }
                },
            );
            divider(ui);
            setting_row(
                ui,
                crate::tr!("jam-allow-control"),
                Some(crate::tr!("jam-allow-control-desc")),
                |ui| {
                    if toggle(ui, &mut on, crate::tr!("jam-allow-control")).changed() {
                        set_control(app, on, queue);
                    }
                },
            );
            divider(ui);
            setting_row(
                ui,
                crate::tr!("jam-allow-audio"),
                Some(crate::tr!("jam-allow-audio-desc")),
                |ui| {
                    if toggle(ui, &mut audio, crate::tr!("jam-allow-audio")).changed() {
                        set_audio(app, audio);
                    }
                },
            );
        } else {
            let desc = match (app.jam.queue, app.jam.control) {
                (true, true) => crate::tr!("jam-guest-can-do-both"),
                (true, false) => crate::tr!("jam-guest-can-add"),
                (false, true) => crate::tr!("jam-guest-can-control"),
                (false, false) => crate::tr!("jam-host-controls"),
            };
            setting_row(ui, crate::tr!("jam-follow-host"), Some(desc), |_| {});
            if !app.jam.audio {
                divider(ui);
                setting_row(
                    ui,
                    crate::tr!("jam-follow-silent"),
                    Some(crate::tr!("jam-follow-silent-desc")),
                    |_| {},
                );
            }
        }
        divider(ui);
        let (title, desc, label) = if host {
            (
                crate::tr!("jam-end"),
                crate::tr!("jam-end-desc"),
                crate::tr!("jam-end-button"),
            )
        } else {
            (
                crate::tr!("jam-leave"),
                crate::tr!("jam-leave-desc"),
                crate::tr!("jam-leave-button"),
            )
        };
        setting_row(ui, title, Some(desc), |ui| {
            if pill(ui, label, Some(icon::LOG_OUT), false).clicked() {
                leave(app);
            }
        });
    });

    let n = app.jam.members.len();
    section_label(
        ui,
        crate::tr!("jam-people"),
        Some(&crate::tr!("jam-listening-count", count = n)),
    );
    settings_card(ui, |ui| {
        ui.add_space(6.0);
        for m in &app.jam.members {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let is_host = m.id == app.jam.host;
            icon_at(
                ui,
                pos2(rect.left() + 12.0, rect.center().y),
                if is_host {
                    icon::CROWN
                } else {
                    icon::HEADPHONES
                },
                17.0,
                if is_host {
                    app.accent
                } else {
                    theme::text_dim()
                },
            );
            let you = if m.id == app.jam.you { " (you)" } else { "" };
            ui.painter().text(
                pos2(rect.left() + 34.0, rect.center().y),
                Align2::LEFT_CENTER,
                format!("{}{you}", m.name),
                theme::semibold(14.5),
                theme::text(),
            );
            if is_host {
                ui.painter().text(
                    pos2(rect.right() - 4.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    crate::tr!("jam-host"),
                    theme::regular(12.5),
                    theme::text_dim(),
                );
            }
        }
        ui.add_space(6.0);
    });
}

// ------------------------------------------------------------------ devices menu

/// Group listening in the devices menu, under the output devices: a name and Start, then
/// a code or a pasted invite, while out of a room; the count, the link, the QR, the
/// people and the host's switches while in one.
pub fn popup_section(app: &mut App, ui: &mut Ui, width: f32) {
    let inner = (width - 32.0).max(160.0);
    // The heading, a couple of steps in from the device rows' edge (while a room is
    // on, its count sits in the pills row below).
    let font = theme::bold(14.5);
    let (r, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), ui.fonts_mut(|f| f.row_height(&font))),
        Sense::hover(),
    );
    ui.painter().text(
        pos2(r.left() + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        crate::tr!("nav-listen-together"),
        font,
        theme::text_dim(),
    );
    ui.add_space(4.0);
    if !app.jam.active() {
        ui.add_space(8.0);
        // One row: Create Group on the left, the join box filling the rest. The name
        // lives on the group's page; here the account's name stands in for it.
        let mut join_now = false;
        ui.allocate_ui_with_layout(
            vec2(inner, 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if pill(ui, crate::tr!("jam-start-button"), Some(icon::USERS), true).clicked() {
                    start(app);
                }
                ui.add_space(8.0);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                ui.painter().rect_filled(rect, 8.0, theme::glass(0.08));
                let field = rect.shrink2(vec2(10.0, 3.0));
                let edit = ui.put(
                    field,
                    egui::TextEdit::singleline(&mut app.jam.code_input)
                        .hint_text(
                            RichText::new(crate::tr!("jam-paste-invite"))
                                .color(theme::text_faint()),
                        )
                        .font(theme::regular(13.5))
                        .char_limit(128)
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(field.width()),
                );
                if edit.changed() {
                    app.jam.error = None;
                }
                // Enter in the box joins, like the pill.
                join_now |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        if join_now {
            let pasted = app.jam.code_input.clone();
            let code = invite_code(&pasted).unwrap_or(pasted);
            join(app, &code);
        }
        if let Some(e) = &app.jam.error {
            ui.add_space(6.0);
            ui.label(
                RichText::new(e)
                    .font(theme::regular(13.0))
                    .color(theme::RED),
            );
        }
        ui.add_space(10.0);
        return;
    }
    let code = app.jam.code().map(str::to_owned);
    let host = app.jam.is_host();
    ui.add_space(8.0);
    // One row in halves: Copy link pinned left, End group (the host's) or Leave at
    // the right. The people count lives on the host's row below.
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 38.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let full = ui.available_rect_before_wrap();
            let half = full.width() / 2.0;
            let x = full.left();
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_x_y_ranges(x..=x + half, full.y_range()))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if let Some(code) = &code
                        && pill(ui, crate::tr!("ui-copy-link"), Some(icon::LINK), false).clicked()
                    {
                        app.share_pending = Some(crate::jam::share_link(code));
                        app.toast(crate::tr!("status-link-copied"));
                    }
                    if !app.jam.welcomed {
                        // Connecting: just the spinner beside it, so the row can't overflow; a
                        // row that overflows drags the whole section's left edge with it.
                        ui.add_space(6.0);
                        super::widgets::loader(ui);
                    }
                },
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_x_y_ranges(
                        x + half..=full.right(),
                        full.y_range(),
                    ))
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    if pill(
                        ui,
                        if host {
                            crate::tr!("jam-end-button")
                        } else {
                            crate::tr!("jam-leave-button")
                        },
                        Some(icon::LOG_OUT),
                        false,
                    )
                    .clicked()
                    {
                        leave(app);
                    }
                },
            );
        },
    );
    // The invite as a QR, clicked to fill the window: one square on the menu's own
    // width, so the plate lines up with the device rows above; the frame's inset
    // (6 px, under 2% of the menu) is the padding around it.
    if let Some(code) = &code {
        ui.add_space(8.0);
        let side = ui.available_width().min(width).max(160.0);
        let (qr_rect, qr) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
        let qr =
            named(qr, crate::tr!("jam-scan-title")).on_hover_cursor(egui::CursorIcon::PointingHand);
        qr_paint(ui, qr_rect, &crate::jam::share_link(code));
        if qr.clicked() {
            app.qr_screen = true;
        }
        ui.add_space(12.0);
    } else {
        ui.add_space(10.0);
    }
    // Playing elsewhere: this device takes the room over onto itself.
    if app.jam.guest()
        && let Some(c) = &app.jam.conn
    {
        ui.add_space(6.0);
        if pill(ui, crate::tr!("jam-play-here"), Some(icon::PLAY), true).clicked() {
            c.handover(&app.jam.you);
        }
    }
    // The people: the host alone on the first row, the rest two to a row. The current
    // listener's tile carries the sidebar's pill highlight; the host wears the crown.
    egui::ScrollArea::vertical()
        .id_salt("jam-members")
        .max_height(184.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let tile_w = (ui.available_width() - 8.0) / 2.0;
            let tile = |ui: &mut Ui, m: &crate::jam::Member, w: f32| {
                let you = m.id == app.jam.you;
                let (rect, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                // The sidebar nav's own pill look, for the current listener's tile.
                if you {
                    ui.painter().rect_filled(rect, 10.0, theme::glass(0.10));
                }
                let r = Rect::from_center_size(
                    pos2(rect.left() + 17.0, rect.center().y),
                    Vec2::splat(22.0),
                );
                ui.painter()
                    .circle_filled(r.center(), 11.0, theme::glass(0.10));
                let initial = m.name.chars().next().unwrap_or('?').to_string();
                // The initial sits under their picture: while (or if) it never comes,
                // the initial shows through.
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    theme::semibold(11.0),
                    theme::text(),
                );
                if let Some(avatar) = &m.avatar {
                    paint_remote(
                        ui,
                        avatar,
                        r,
                        11.0,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                let remote = if m.remote { " · remote" } else { "" };
                let you = if you { " (you)" } else { "" };
                ui.painter().text(
                    pos2(r.right() + 8.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{}{you}{remote}", m.name),
                    theme::semibold(13.0),
                    theme::text(),
                );
            };
            // The host's row: how many people at the left, the host (picture, crown,
            // name) at the right.
            if let Some(m) = app.jam.members.iter().find(|m| m.id == app.jam.host) {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                ui.painter().text(
                    pos2(rect.left() + 4.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    crate::tr!("jam-people-count", count = app.jam.member_count()),
                    theme::semibold(13.0),
                    theme::text_dim(),
                );
                let you = m.id == app.jam.you;
                let name = format!("{}{}", m.name, if you { " (you)" } else { "" });
                let galley =
                    ui.painter()
                        .layout_no_wrap(name, theme::semibold(13.0), theme::text());
                let crown_w = 16.0;
                let w = 22.0 + 6.0 + crown_w + galley.size().x;
                let x0 = (rect.right() - w).max(rect.left() + 160.0);
                let r = Rect::from_center_size(pos2(x0 + 11.0, rect.center().y), Vec2::splat(22.0));
                ui.painter().circle_filled(r.center(), 11.0, app.accent);
                let initial = m.name.chars().next().unwrap_or('?').to_string();
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    theme::semibold(11.0),
                    Color32::WHITE,
                );
                if let Some(avatar) = &m.avatar {
                    paint_remote(
                        ui,
                        avatar,
                        r,
                        11.0,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                icon_at(
                    ui,
                    pos2(r.right() + 6.0 + crown_w / 2.0, rect.center().y),
                    icon::CROWN,
                    12.0,
                    app.accent,
                );
                ui.painter().galley(
                    pos2(
                        r.right() + 6.0 + crown_w,
                        rect.center().y - galley.size().y / 2.0,
                    ),
                    galley,
                    theme::text(),
                );
            }
            let rest: Vec<_> = app
                .jam
                .members
                .iter()
                .filter(|m| m.id != app.jam.host)
                .collect();
            for pair in rest.chunks(2) {
                ui.horizontal(|ui| {
                    for m in pair {
                        tile(ui, m, tile_w);
                    }
                });
            }
        });
    // The host's switches, each with its label: what guests may do, and whether they
    // hear the music or only follow it.
    if host {
        ui.add_space(6.0);
        let (mut queue, mut on, mut audio) = (app.jam.queue, app.jam.control, app.jam.audio);
        ui.horizontal(|ui| {
            dim(ui, crate::tr!("jam-allow-add"));
            ui.add_space(ui.available_width() - 50.0);
            if toggle(ui, &mut queue, crate::tr!("jam-allow-add")).changed() {
                set_control(app, on, queue);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            dim(ui, crate::tr!("jam-allow-control"));
            ui.add_space(ui.available_width() - 50.0);
            if toggle(ui, &mut on, crate::tr!("jam-allow-control")).changed() {
                set_control(app, on, queue);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            dim(ui, crate::tr!("jam-allow-audio"));
            ui.add_space(ui.available_width() - 50.0);
            if toggle(ui, &mut audio, crate::tr!("jam-allow-audio")).changed() {
                set_audio(app, audio);
            }
        });
    }
    ui.add_space(10.0);
}

/// A room code from what was pasted: the bare code, the share link's `?c=CODE`, or the
/// scheme link's `jam/CODE`.
fn invite_code(s: &str) -> Option<String> {
    s.split(['=', '/', '?'])
        .find_map(crate::jam::normalize_code)
}

/// The invite's QR: plain modules on a white card, a quiet zone of about one percent.
fn qr_paint(ui: &mut Ui, rect: Rect, link: &str) {
    let Ok(qr) = QRBuilder::new(link).ecl(ECL::M).build() else {
        return;
    };
    let n = qr.size as f32;
    if n == 0.0 {
        return;
    }
    let margin = (rect.width().min(rect.height()) * 0.01).clamp(1.5, 6.0);
    let module = (rect.width().min(rect.height()) - margin * 2.0) / n;
    let at = pos2(
        rect.center().x - module * n / 2.0,
        rect.center().y - module * n / 2.0,
    );
    let p = ui.painter();
    p.rect_filled(rect, 8.0, Color32::WHITE);
    for y in 0..qr.size {
        let row = &qr[y];
        for (x, module_on) in row.iter().enumerate() {
            if module_on.value() {
                // Half a point over, so no hairline gaps between modules for a scanner.
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(at.x + x as f32 * module, at.y + y as f32 * module),
                        Vec2::splat(module + 0.5),
                    ),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}

/// The QR filling the window: it on the left, what it is and an Exit on the right.
pub fn qr_screen(app: &mut App, ui: &mut Ui, rect: Rect) {
    let Some(code) = app.jam.code().map(str::to_owned) else {
        app.qr_screen = false;
        return;
    };
    let split = rect.center().x;
    // The overlay owns its whole rect: a click on its empty space must not fall
    // through to the page beneath.
    ui.interact(rect, ui.scope_id().with("qr-screen-sink"), Sense::click());
    let side = (rect.height() - 80.0).min(split - 40.0).max(120.0);
    qr_paint(
        ui,
        Rect::from_center_size(pos2(split / 2.0, rect.center().y), Vec2::splat(side)),
        &crate::jam::share_link(&code),
    );
    let w = 360.0_f32.min(rect.width() - split - 40.0).max(200.0);
    let right = Rect::from_center_size(
        pos2(split + (rect.width() - split) / 2.0, rect.center().y),
        vec2(w, rect.height() * 0.8),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(rect.height() * 0.12);
            ui.label(
                RichText::new(crate::tr!("jam-scan-title"))
                    .font(theme::bold(26.0))
                    .color(theme::text()),
            );
            ui.add_space(8.0);
            let spaced: String = code
                .chars()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            ui.label(
                RichText::new(spaced)
                    .font(theme::semibold(20.0))
                    .color(theme::text_dim()),
            );
            ui.add_space(4.0);
            dim(
                ui,
                &crate::tr!("jam-listening-count", count = app.jam.member_count()),
            );
            ui.add_space(20.0);
            if pill(ui, crate::tr!("jam-scan-exit"), Some(icon::X), true).clicked() {
                app.qr_screen = false;
            }
        });
    });
}

#[cfg(test)]
mod leave_tests {
    use super::*;
    use serde_json::{Value, json};

    fn connected(
        created: bool,
        welcomed: bool,
        host: &str,
    ) -> (Session, impl FnMut() -> Vec<Value>) {
        let (conn, commands) = Jam::test_connection();
        (
            Session {
                conn: Some(conn),
                created,
                welcomed,
                you: "me".into(),
                host: host.into(),
                ..Default::default()
            },
            commands,
        )
    }

    #[test]
    fn a_host_ends_the_room_before_leaving_including_after_promotion() {
        for created in [false, true] {
            let (mut session, mut commands) = connected(created, true, "me");
            session.leave();
            let commands = commands();
            assert!(!session.active());
            assert_eq!(commands.first(), Some(&json!({ "t": "end" })));
            assert!(commands.len() > 1);
            assert!(commands[1..].iter().all(|m| m == &json!({ "t": "bye" })));
        }
    }

    #[test]
    fn a_guest_only_leaves_even_if_they_originally_created_the_room() {
        for created in [false, true] {
            let (mut session, mut commands) = connected(created, true, "other");
            session.leave();
            let commands = commands();
            assert!(!session.active());
            assert!(!commands.is_empty());
            assert!(commands.iter().all(|m| m == &json!({ "t": "bye" })));
        }
    }

    #[test]
    fn leaving_before_welcome_uses_the_created_role() {
        for created in [false, true] {
            let (mut session, mut commands) = connected(created, false, "");
            session.leave();
            let commands = commands();
            assert_eq!(commands.iter().any(|m| m["t"] == "end"), created);
            assert_eq!(commands.last(), Some(&json!({ "t": "bye" })));
        }
    }

    #[test]
    fn leaving_an_inactive_session_does_not_send_more_commands() {
        let (mut session, mut commands) = connected(true, true, "me");
        session.leave();
        assert!(!commands().is_empty());
        session.leave();
        assert!(commands().is_empty());
        Session::default().leave();
    }

    #[test]
    fn dropping_a_connection_does_not_end_the_room() {
        let (session, mut commands) = connected(true, true, "me");
        drop(session);
        assert_eq!(commands(), vec![json!({ "t": "bye" })]);
    }
}
