//! Root application state and frame orchestration (ported from TubeFast's
//! app module onto the fastube engine). The app owns the engine handles
//! (settings, nav, palette, audio, jobs, tray) and paints the shell; pages
//! are free functions taking `&mut FastubeApp`.
//!
//! Stock eframe 0.37 splits the frame the same way the TubeFast fork did:
//! [`eframe::App::logic`] runs state advancement (including while the
//! window is hidden in the tray), [`eframe::App::ui`] paints.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::Color32;
use fastube_core::session::SecretStore;

use crate::jobs::{self, Jobs, SharedSession};
use crate::palette::{FALLBACK_ACCENT, PaletteEngine};
use crate::session::{self, SigninResult};
use crate::state::nav::Nav;
use crate::state::player::PlayerState;
use crate::state::settings::SettingsStore;
use crate::theme;
use crate::tray::Tray;
use crate::{audio, cover};

/// How long typing must stay quiet before a search fires.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);

/// Frame pacing while audio plays: the seek bar and progress line tick.
const PLAYING_POLL: Duration = Duration::from_millis(120);
/// Idle pacing: slow enough to cost nothing, fast enough that the tray
/// menu and cover lands feel immediate.
const IDLE_POLL: Duration = Duration::from_millis(250);

pub struct FastubeApp {
    /// Shared HTTP client for artwork fetches.
    pub client: Arc<reqwest::blocking::Client>,
    /// The resolve engine; `None` in headless tests.
    pub resolve_engine: Option<Arc<fastube_core::engine::Engine>>,
    /// Background jobs (search/resolve/artwork/playlists); `None` in tests.
    pub jobs: Option<Jobs>,
    /// Cover textures by video id, fed by Artwork messages.
    pub covers: cover::CoverStore,
    /// Results of the latest search (the search page renders these).
    pub search_results: fastube_core::models::SearchResults,
    /// The query the pending/latest search was sent for.
    search_sent: String,
    /// The query whose results are in `search_results`.
    search_completed: String,
    /// When the search text last changed (the debounce clock).
    search_edited: Option<Instant>,
    /// The text the debounce compares against.
    prev_search: String,
    /// The audio output; `None` in headless tests.
    pub player: Option<audio::Player>,
    /// Queue, shuffle/repeat state and the resolve cache.
    pub playback: PlayerState,
    /// The video ids a resolve is in flight for (dedup).
    resolving: std::collections::HashSet<String>,
    /// The signed-in user's playlists (sidebar list).
    pub playlists: Vec<fastube_core::models::PlaylistSummary>,
    playlists_pending: bool,
    /// The playlist the sidebar highlights (M4: selection only; pages in
    /// M5).
    pub selected_playlist: Option<String>,
    /// The session cookie the workers resolve and browse with.
    pub session: SharedSession,
    /// Whether the vault held a usable session at startup / after sign-in.
    pub signed_in: bool,
    /// Channel the sign-in child thread reports on.
    signin: Option<Receiver<SigninResult>>,
    pub settings: SettingsStore,
    pub nav: Nav,
    pub engine: PaletteEngine,
    /// Last accent the theme was applied with, so idle frames skip re-apply.
    applied_accent: Option<Color32>,
    /// The tray icon; `None` in headless tests.
    pub tray: Option<Tray>,
    /// Set when the tray's Exit fired: the next logic pass tears down.
    exiting: bool,
}

impl Default for FastubeApp {
    fn default() -> Self {
        Self::new()
    }
}

impl FastubeApp {
    /// The real app: engine, jobs, audio, tray.
    pub fn new() -> Self {
        let path =
            SettingsStore::default_path().unwrap_or_else(|| PathBuf::from("fastube-settings.json"));
        Self::build(path, true)
    }

    /// Headless constructor for the snapshot tests: no OS integrations, no
    /// job workers, no audio. Tests inject fixture data straight into the
    /// public fields.
    pub fn for_tests() -> Self {
        Self::build(
            std::env::temp_dir().join(format!("fastube-test-settings-{}.json", std::process::id())),
            false,
        )
    }

    fn build(path: PathBuf, with_os: bool) -> Self {
        // The session cell exists before the workers, so sign-ins mid-run
        // reach them.
        let signed_in = with_os && session::signed_in();
        let session_cell: SharedSession = Arc::new(Mutex::new(
            signed_in.then(session::stored_session).flatten(),
        ));
        let (jobs, resolve_engine, player, tray) = if with_os {
            // The engine download/refresh runs async once here, on its own
            // runtime; the workers take the opened engine.
            let engine = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime")
                .block_on(async { fastube_core::engine::Engine::open().await.ok() })
                .map(Arc::new);
            let jobs = engine
                .clone()
                .map(|engine| Jobs::new(engine, cover::art_dir(), session_cell.clone()));
            let player = audio::Player::open().ok();
            let tray = Tray::new().ok();
            (jobs, engine, player, tray)
        } else {
            (None, None, None, None)
        };
        Self {
            client: Arc::new(
                reqwest::blocking::Client::builder()
                    .connect_timeout(Duration::from_secs(10))
                    .build()
                    .expect("http client"),
            ),
            resolve_engine,
            jobs,
            covers: cover::CoverStore::default(),
            search_results: fastube_core::models::SearchResults::default(),
            search_sent: String::new(),
            search_completed: String::new(),
            search_edited: None,
            prev_search: String::new(),
            player,
            playback: PlayerState::default(),
            resolving: std::collections::HashSet::new(),
            playlists: Vec::new(),
            playlists_pending: false,
            selected_playlist: None,
            session: session_cell,
            signed_in,
            signin: None,
            settings: SettingsStore::load(path),
            nav: Nav::new(),
            engine: PaletteEngine::new(FALLBACK_ACCENT),
            applied_accent: None,
            tray,
            exiting: false,
        }
    }

    /// Whether a search is in flight for the current query.
    pub fn search_pending(&self) -> bool {
        !self.nav.search_text.is_empty() && self.search_sent != self.search_completed
    }

    /// Marks a query as searched-and-answered (test fixture helper: the
    /// results page then renders the injected rows without a spinner).
    #[doc(hidden)]
    pub fn prime_search(&mut self, query: &str) {
        self.nav.search_text = query.to_owned();
        self.search_sent = query.to_owned();
        self.search_completed = query.to_owned();
    }

    /// Songs of the latest search.
    pub fn visible_songs(&self) -> Vec<fastube_core::models::Track> {
        self.search_results.songs.clone()
    }

    /// Plays a track right now: replaces the queue with it.
    pub fn play_track(&mut self, track: fastube_core::models::Track) {
        let needs_start = self.playback.queue.is_empty();
        if needs_start {
            self.playback.play_all(vec![track], 0);
        } else {
            // Same track: restart; different: replace queue (click = play).
            let same = self
                .playback
                .current_track()
                .is_some_and(|current| current.video_id == track.video_id);
            if same {
                self.start_current();
                return;
            }
            self.playback.play_all(vec![track], 0);
        }
        self.start_current();
    }

    /// Resolves and plays whatever `playback.current_track` is. A cached
    /// resolve plays instantly; otherwise the yt-dlp round trip runs and
    /// the next track is prefetched so advancing is instant.
    pub fn start_current(&mut self) {
        let Some(track) = self.playback.current_track().cloned() else {
            return;
        };

        // A cached resolve plays at once; otherwise the worker resolves.
        if let Some(resolved) = self.playback.resolved.get(&track.video_id).cloned()
            && let Some(player) = &mut self.player
        {
            player.set_volume(self.settings.get().volume);
            if player
                .play(self.client.clone(), &track.video_id, &resolved.stream_url)
                .is_ok()
            {
                self.playback.mark_played(&track.video_id);
                self.prefetch_next();
                return;
            }
        }
        self.request_resolve(&track.video_id);
        self.prefetch_next();
    }

    fn request_resolve(&mut self, video_id: &str) {
        if self.jobs.is_none() || !self.resolving.insert(video_id.to_owned()) {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::Resolve {
                video_id: video_id.to_owned(),
            });
        }
    }

    /// Starts resolves for the next two tracks in the queue, so skipping
    /// or auto-advance plays instantly instead of a wait.
    fn prefetch_next(&mut self) {
        for offset in 1..=2usize {
            let Some(next) = self.playback.current.map(|c| c + offset) else {
                break;
            };
            let Some(video_id) = self.playback.queue.get(next).map(|t| t.video_id.clone()) else {
                break;
            };
            if self.playback.resolved.contains_key(&video_id)
                || self.resolving.contains(&video_id)
                || self.jobs.is_none()
            {
                continue;
            }
            self.request_resolve(&video_id);
        }
    }

    /// Appends to the queue; starts playing when nothing is current.
    pub fn queue_track(&mut self, track: fastube_core::models::Track) {
        if self.playback.enqueue(track) {
            self.start_current();
        }
    }

    /// The id of the track the player should be sounding (resolve pending
    /// or not).
    pub fn current_video_id(&self) -> Option<String> {
        self.playback
            .current_track()
            .map(|track| track.video_id.clone())
    }

    /// Whether a resolve for `id` is in flight (the play disc shows a
    /// spinner while so).
    pub fn is_resolving(&self, id: &str) -> bool {
        self.resolving.contains(id)
    }

    /// Keeps the audio side honest: a drained sink advances under
    /// repeat/shuffle rules (no resolves in flight, so the sink that
    /// drained is the one for the current row).
    fn maintain_playback(&mut self) {
        if self.player.is_none() {
            return;
        }
        let drained = self.player.as_ref().is_some_and(|p| p.drained());
        let playing_id = self.player.as_ref().and_then(|p| p.status().video_id);
        if drained
            && self.resolving.is_empty()
            && let Some(id) = &playing_id
            && let Some(current) = self.playback.current
            && self
                .playback
                .queue
                .get(current)
                .is_some_and(|track| &track.video_id == id)
            && let Some(next) = self.playback.advance_from(Some(current))
        {
            self.playback.current = Some(next);
            self.start_current();
        }
    }

    /// Sends the search when the query changed and the typing went quiet.
    fn maybe_search(&mut self) {
        let text = self.nav.search_text.clone();
        if self.prev_search != text {
            self.prev_search = text.clone();
            self.search_edited = Some(Instant::now());
        }
        let Some(edited) = self.search_edited else {
            return;
        };
        if text == self.search_sent
            || text.len() < 2
            || self.jobs.is_none()
            || edited.elapsed() < SEARCH_DEBOUNCE
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::Search {
                query: text.clone(),
            });
            self.search_sent = text;
        }
    }

    /// The accent the UI paints with: artwork-derived when the dynamic
    /// switch is on, the user's default purple otherwise.
    pub fn accent(&self) -> Color32 {
        if self.settings.get().dynamic_accent {
            self.engine.accent()
        } else {
            FALLBACK_ACCENT
        }
    }

    /// The palette every view paints with this frame.
    pub fn palette(&self) -> theme::Palette {
        theme::Palette::dark().with_accent(self.accent())
    }

    /// Starts the sign-in child on its own thread; the result arrives on
    /// the channel `logic()` polls.
    pub fn begin_signin(&mut self) {
        if self.signin.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.signin = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(session::run_signin());
        });
    }

    /// Whether the sign-in window is out there.
    pub fn signin_running(&self) -> bool {
        self.signin.is_some()
    }

    /// Whether a playlist fetch is in flight.
    pub fn playlists_loading(&self) -> bool {
        self.playlists_pending
    }

    /// Applies a sign-in outcome: session stored, cancelled, or failed.
    fn poll_signin(&mut self) {
        let Some(rx) = &self.signin else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.signin = None;
        match result {
            SigninResult::Stored => {
                self.signed_in = true;
                if let Some(header) = session::stored_session() {
                    *self.session.lock().expect("session lock") = Some(header);
                }
                self.ensure_playlists();
            }
            SigninResult::Cancelled | SigninResult::Failed(_) => {}
        }
    }

    /// Asks the worker for the signed-in playlist list once.
    pub fn ensure_playlists(&mut self) {
        if self.signed_in
            && !self.playlists_pending
            && self.playlists.is_empty()
            && let Some(jobs) = &self.jobs
        {
            jobs.send(jobs::Job::FetchPlaylists);
            self.playlists_pending = true;
        }
    }

    /// Signs out: clears the vault, the session cell, and the list.
    pub fn sign_out(&mut self) {
        crate::vault::Vault::new().clear();
        self.signed_in = false;
        self.playlists.clear();
        self.playlists_pending = false;
        self.selected_playlist = None;
        *self.session.lock().expect("session lock") = None;
    }

    /// Drains the tray menu channel.
    fn drain_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() {
            return;
        }
        match Tray::poll_event() {
            Some(crate::tray::TrayCommand::Show) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Some(crate::tray::TrayCommand::Exit) => {
                self.exiting = true;
            }
            None => {}
        }
    }

    /// The tray Exit teardown: stop audio, flush settings, end the
    /// process. Drop-order hangs around the audio thread and the tokio
    /// runtime are a known hazard, so this skips destructors on purpose.
    fn exit_now(&mut self) {
        if let Some(player) = &mut self.player {
            player.stop();
        }
        self.settings.flush();
        std::process::exit(0);
    }

    /// Drains background results: search results land in state, artwork
    /// becomes a cover texture, and the playing cover drives the accent.
    fn drain_jobs(&mut self, ctx: &egui::Context) {
        use jobs::Msg;
        // Sends are collected and flushed after the loop: the queue lives
        // inside `self.jobs`, which must not stay borrowed across the
        // state mutations below.
        let mut sends: Vec<jobs::Job> = Vec::new();
        while let Some(msg) = self.jobs.as_ref().and_then(|jobs| jobs.try_recv()) {
            match msg {
                Msg::SearchDone { results } => {
                    let ids: Vec<(String, Option<String>)> = results
                        .songs
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &ids);
                    self.search_results = results;
                    self.search_completed = self.search_sent.clone();
                }
                Msg::Resolved {
                    video_id,
                    stream_url,
                } => {
                    self.resolving.remove(&video_id);
                    let queued = self
                        .playback
                        .queue
                        .iter()
                        .find(|t| t.video_id == video_id)
                        .cloned();
                    let thumb_url = queued.as_ref().and_then(|t| t.thumbnail_url.clone());
                    self.playback.resolved.insert(
                        video_id.clone(),
                        crate::state::player::ResolvedTrack {
                            stream_url: stream_url.clone(),
                            // The queue row carries the display strings;
                            // resolve only brings the stream.
                            title: queued.as_ref().map(|t| t.title.clone()).unwrap_or_default(),
                            author: queued
                                .as_ref()
                                .map(|t| t.author.clone())
                                .unwrap_or_default(),
                            duration_secs: queued.as_ref().map(|t| t.duration_secs).unwrap_or(0),
                        },
                    );
                    // The playing track's cover drives the dynamic accent:
                    // make sure its artwork is on its way.
                    if self.covers.mark_pending(&video_id)
                        && let Some(url) = thumb_url
                    {
                        sends.push(jobs::Job::FetchArt {
                            video_id: video_id.clone(),
                            url,
                        });
                    }
                    // Play it when it is still what the user asked for.
                    if self.current_video_id().as_deref() == Some(video_id.as_str())
                        && let Some(player) = &mut self.player
                    {
                        player.set_volume(self.settings.get().volume);
                        if let Err(e) = player.play(self.client.clone(), &video_id, &stream_url) {
                            tracing::warn!(%e, "playback failed");
                        } else {
                            self.playback.mark_played(&video_id);
                        }
                    }
                }
                Msg::Artwork {
                    video_id,
                    rgba,
                    accent,
                } => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([224, 224], &rgba);
                    self.covers.insert(ctx, video_id.clone(), image);
                    // The playing track's art drives the dynamic accent.
                    if self.current_video_id().as_deref() == Some(video_id.as_str()) {
                        self.engine
                            .set_target(Color32::from_rgb(accent[0], accent[1], accent[2]));
                    }
                }
                Msg::PlaylistsDone { playlists } => {
                    self.playlists = playlists;
                    self.playlists_pending = false;
                }
                Msg::Failed { what, video_id } => {
                    if let Some(id) = video_id {
                        self.covers.clear_pending(&id);
                    }
                    if what.starts_with("playlists:") {
                        // Signed-out browse fails by design; do not spin.
                        self.playlists_pending = false;
                    }
                    tracing::warn!(%what, "job failed");
                }
            }
        }
        if !sends.is_empty()
            && let Some(jobs) = &self.jobs
        {
            for job in sends {
                jobs.send(job);
            }
        }
    }

    /// Queues artwork fetches for (id, url) pairs not already covered.
    fn queue_covers(&mut self, sends: &mut Vec<jobs::Job>, ids: &[(String, Option<String>)]) {
        for (id, url) in ids {
            if let Some(url) = url
                && self.covers.mark_pending(id)
            {
                sends.push(jobs::Job::FetchArt {
                    video_id: id.clone(),
                    url: url.clone(),
                });
            }
        }
    }
}

impl Drop for FastubeApp {
    fn drop(&mut self) {
        if let Some(player) = &mut self.player {
            player.stop();
        }
        self.jobs.take();
        self.tray.take();
    }
}

impl eframe::App for FastubeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::Palette::dark().window.to_normalized_gamma_f32()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_started = Instant::now();
        if self.exiting {
            self.exit_now();
            return;
        }
        self.drain_tray(ctx);
        self.poll_signin();
        self.maybe_search();
        self.ensure_playlists();
        self.drain_jobs(ctx);
        self.maintain_playback();
        let changed = self.engine.tick(ctx);
        let palette = self.palette();
        let accent = palette.accent;
        if changed || self.applied_accent != Some(accent) {
            theme::apply(ctx, &palette);
            self.applied_accent = Some(accent);
        }
        self.settings.maybe_flush();
        // Keep the frame clock running: the seek display and the progress
        // line need repaints while audio plays (egui otherwise idles after
        // the last input event), and the tray menu is only polled from
        // here - including while the window is hidden to the tray.
        let playing = self
            .player
            .as_ref()
            .is_some_and(|player| player.status().playing);
        let interval = if playing { PLAYING_POLL } else { IDLE_POLL };
        ctx.request_repaint_after(interval);
        let frame_ms = frame_started.elapsed().as_millis() as u64;
        if frame_ms > 200 {
            tracing::warn!(frame_ms, "slow frame");
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // The window's X hides to the tray while the tray exists: playback
        // keeps going (the M4 exit item). The tray's Show brings it back.
        let close_requested = ui.ctx().input(|input| input.viewport().close_requested());
        if close_requested && self.tray.is_some() && !self.exiting {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        crate::ui::shell::draw(self, ui);
    }
}
