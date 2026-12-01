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
use crate::state::nav::{Nav, Route};
use crate::state::player::{PlayOrigin, PlayerState};
use crate::state::settings::SettingsStore;
use crate::theme;
use crate::tray::Tray;
use crate::{audio, cover};

/// How long typing must stay quiet before a search fires.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);

/// A fetched catalog page's content, keyed by browse id in
/// [`FastubeApp::pages`]. The UI matches the variant for the route it is
/// drawing; a page still in flight simply is not in the map yet.
#[derive(Clone, Debug)]
pub enum LoadedPage {
    Album(fastube_core::models::AlbumPage),
    Artist(fastube_core::models::ArtistPage),
    Playlist(fastube_core::models::PlaylistPage),
}

impl LoadedPage {
    /// The id the page was fetched under (the route's browse id).
    pub fn id(&self) -> &str {
        match self {
            Self::Album(page) => &page.id,
            Self::Artist(page) => &page.channel_id,
            Self::Playlist(page) => &page.id,
        }
    }
}

/// Which kind of catalog page a route names (drives the fetch job).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    Album,
    Artist,
    Playlist,
}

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
    /// The whole-window blurred backdrop of the playing track.
    pub backdrop: crate::ui::backdrop::Backdrop,
    /// The latest search's answer, typed per the active chip (the All
    /// layout rides the `Sections` variant).
    pub search_results: fastube_core::models::FilteredResults,
    /// The active search chip.
    pub search_filter: fastube_core::models::SearchFilter,
    /// The (query, chip) the pending/latest search was sent for.
    search_sent: (String, fastube_core::models::SearchFilter),
    /// The (query, chip) whose results are in `search_results`.
    search_completed: (String, fastube_core::models::SearchFilter),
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
    /// The artist/album fetches in flight (the search cards' spinners;
    /// keyed by browse id, dedup).
    collection_fetching: std::collections::HashSet<String>,
    /// The signed-in user's playlists (sidebar list).
    pub playlists: Vec<fastube_core::models::PlaylistSummary>,
    playlists_pending: bool,
    /// A playlists fetch landed at least once this sign-in: only then
    /// may the sidebar word "No playlists" for an empty list (never
    /// while a fetch is pending or after a failure - the flicker rule).
    pub playlists_loaded: bool,
    /// The last playlists fetch failed: the automatic refetch stops (no
    /// frame-rate hammering), the refresh button and a retry sign-in
    /// clear it.
    playlists_failed: bool,
    /// Fetched catalog pages by browse id (album / artist / playlist).
    pub pages: std::collections::HashMap<String, LoadedPage>,
    /// The page fetches in flight (dedup by browse id).
    pages_fetching: std::collections::HashSet<String>,
    /// The home feed (Route::Home's shelves, personalized signed-in).
    pub home: Option<fastube_core::models::HomeFeed>,
    pub(crate) home_pending: bool,
    /// The explore page's moods and genres.
    pub moods: Option<Vec<fastube_core::models::Mood>>,
    pub(crate) moods_pending: bool,
    /// The new-releases row (explore page and signed-out home).
    pub new_releases: Option<Vec<fastube_core::models::AlbumCard>>,
    pub(crate) new_releases_pending: bool,
    /// One mood's playlist list by its browse params.
    pub mood_playlists: std::collections::HashMap<String, Vec<fastube_core::models::PlaylistCard>>,
    /// The mood fetches in flight (dedup by params).
    mood_fetching: std::collections::HashSet<String>,
    /// Whether a playlist mutation is out there (create / add / rename /
    /// delete): one at a time, the picker's buttons wait for it.
    playlist_mutating: bool,
    /// The (playlist, video) add in flight (the picker's row spinner).
    playlist_adding: Option<(String, String)>,
    /// The last completed add, so the picker can word its done state.
    pub last_added: Option<(String, String)>,
    /// The playlist being renamed on its page (the hero's edit field).
    pub renaming: Option<String>,
    /// The rename edit field's buffer, kept so typing survives frames.
    pub renaming_buffer: Option<String>,
    /// The playlist whose delete button is armed (two-step delete) and
    /// when it was armed, so the arm expires.
    pub delete_armed: Option<(String, Instant)>,
    /// The playlist page fetch a card's play disc sent: when its page
    /// lands, the playlist queues instead of only opening (the mood /
    /// feed playlist cards' play path).
    playlist_play_pending: Option<String>,
    /// The artist pages' banner textures by channel id: the
    /// high-res, lightly blurred art the artist hero crops to fill.
    pub banners: std::collections::HashMap<String, egui::TextureHandle>,
    /// The delete in flight, so the answer knows to leave the page.
    pending_delete: Option<String>,
    /// The picker's "New playlist" field text, cleared on success.
    pub new_playlist_title: String,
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
    /// Set by the custom title bar's close button: the next ui pass hides
    /// the window to the tray (playback keeps going).
    pub hide_to_tray: bool,
    /// The song-recognition run (one 15 s window per chip click).
    pub recognize: crate::state::recognize::Recognizer,
    /// True while a loopback window has the player paused; the resume
    /// fires when the window ends (or the run is cancelled).
    paused_for_recognition: bool,
    /// WASAPI device names for the settings pickers, cached.
    pub audio_devices: Option<crate::recognize::Devices>,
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
            backdrop: crate::ui::backdrop::Backdrop::default(),
            search_results: fastube_core::models::FilteredResults::Sections(Box::default()),
            search_filter: fastube_core::models::SearchFilter::default(),
            search_sent: (String::new(), Default::default()),
            search_completed: (String::new(), Default::default()),
            search_edited: None,
            prev_search: String::new(),
            player,
            playback: PlayerState::default(),
            resolving: std::collections::HashSet::new(),
            collection_fetching: std::collections::HashSet::new(),
            playlists: Vec::new(),
            playlists_pending: false,
            playlists_loaded: false,
            playlists_failed: false,
            pages: std::collections::HashMap::new(),
            pages_fetching: std::collections::HashSet::new(),
            home: None,
            home_pending: false,
            moods: None,
            moods_pending: false,
            new_releases: None,
            new_releases_pending: false,
            mood_playlists: std::collections::HashMap::new(),
            mood_fetching: std::collections::HashSet::new(),
            playlist_mutating: false,
            playlist_adding: None,
            last_added: None,
            renaming: None,
            renaming_buffer: None,
            delete_armed: None,
            playlist_play_pending: None,
            banners: std::collections::HashMap::new(),
            pending_delete: None,
            new_playlist_title: String::new(),
            session: session_cell,
            signed_in,
            signin: None,
            settings: SettingsStore::load(path),
            nav: Nav::new(),
            engine: PaletteEngine::new(FALLBACK_ACCENT),
            applied_accent: None,
            tray,
            exiting: false,
            hide_to_tray: false,
            recognize: crate::state::recognize::Recognizer::default(),
            paused_for_recognition: false,
            audio_devices: None,
        }
    }

    /// Whether a search is in flight for the current query and chip.
    pub fn search_pending(&self) -> bool {
        !self.nav.search_text.is_empty() && self.search_sent != self.search_completed
    }

    /// Marks a query as searched-and-answered (test fixture helper: the
    /// results page then renders the injected rows without a spinner).
    #[doc(hidden)]
    pub fn prime_search(&mut self, query: &str) {
        self.nav.search_text = query.to_owned();
        self.search_sent = (query.to_owned(), self.search_filter);
        self.search_completed = (query.to_owned(), self.search_filter);
    }

    /// The All-layout page of the latest search, when the `All` chip is
    /// showing one.
    pub fn search_page(&self) -> Option<&fastube_core::models::SearchPage> {
        match &self.search_results {
            fastube_core::models::FilteredResults::Sections(page) => Some(page),
            _ => None,
        }
    }

    /// The playable rows of the latest answer (the play fallback uses the
    /// first).
    pub fn visible_songs(&self) -> Vec<fastube_core::models::Track> {
        match &self.search_results {
            fastube_core::models::FilteredResults::Sections(page) => page.songs.clone(),
            fastube_core::models::FilteredResults::Tracks(tracks) => tracks.clone(),
            _ => Vec::new(),
        }
    }

    /// Switches the active chip and refetches under it (no debounce: a
    /// chip click is a deliberate navigation).
    pub fn set_search_filter(&mut self, filter: fastube_core::models::SearchFilter) {
        if self.search_filter == filter {
            return;
        }
        self.search_filter = filter;
        self.resend_search();
    }

    /// Sends the search again for the current query and chip (the refresh
    /// button, and the chip switches).
    pub fn resend_search(&mut self) {
        let query = self.nav.search_text.clone();
        if query.trim().len() < 2 || self.jobs.is_none() {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::Search {
                query: query.clone(),
                filter: self.search_filter,
            });
            self.search_sent = (query, self.search_filter);
        }
    }

    /// The refresh button: the search page refetches; a catalog page or
    /// feed refetches its own content; the rest of the shell's only
    /// fetch is the signed-in playlist list.
    pub fn refresh_current_page(&mut self) {
        match self.nav.route.clone() {
            Route::Search => self.resend_search(),
            Route::Home => {
                self.home = None;
                self.home_pending = false;
                self.ensure_home();
                if !self.signed_in {
                    self.refresh_explore_content();
                }
            }
            Route::Explore => self.refresh_explore_content(),
            Route::Mood(params, _) => {
                self.mood_playlists.remove(&params);
                self.ensure_mood_playlists(&params);
            }
            Route::Collection(id) | Route::Album(id) | Route::Artist(id) => {
                self.invalidate_page(&id);
            }
            Route::Settings => {}
        }
        if self.signed_in && self.jobs.is_some() {
            self.playlists.clear();
            self.playlists_pending = false;
            self.playlists_loaded = false;
            self.playlists_failed = false;
            self.ensure_playlists();
        }
    }

    /// The explore content (moods + new releases) from scratch: also the
    /// signed-out home page's content, so its refresh rides along.
    fn refresh_explore_content(&mut self) {
        self.moods = None;
        self.moods_pending = false;
        self.new_releases = None;
        self.new_releases_pending = false;
        self.ensure_moods();
        self.ensure_new_releases();
    }

    /// Plays a track right now: replaces the queue with it. Whatever is
    /// sounding keeps sounding until the new track's stream resolves (the
    /// keep-playing swap); the clicked row shows the inline spinner
    /// meanwhile. The queue's origin tag names the video, so the song
    /// cards' live buttons follow it.
    pub fn play_track(&mut self, track: fastube_core::models::Track) {
        self.playback.origin = PlayOrigin::Song(track.video_id.clone());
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

    /// Feeds the palette engine from the stored extraction of the current
    /// track's cover, whenever it landed (search artwork usually arrives
    /// before the click, so this - not just the artwork message - is what
    /// keeps the accent off the fallback purple).
    fn sync_accent(&mut self) {
        if !self.settings.get().dynamic_accent {
            return;
        }
        if let Some(id) = self.current_video_id()
            && let Some(rgb) = self.covers.accent_of(&id)
        {
            // The round-4 verdict: the live accent keeps the art's hue but
            // lifts into a brighter band, so a dark cover does not dim
            // everything it tints. Hue-less colours keep the neutral path.
            let lifted = crate::palette::wcag::bright_accent(rgb)
                .unwrap_or_else(|| Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            self.engine.set_target(lifted);
        }
    }

    /// Starts the backdrop cross-fade to the current track's art when its
    /// blurred texture is already cached (the artwork landed before the
    /// click). `Backdrop::set` covers the reverse order (art arrives
    /// while the track plays, feeding the fade then). Both paths run
    /// wherever `sync_accent` runs, so the accent ease and the fade
    /// share one start event and one clock: no more accent arriving
    /// while the background still fades.
    fn sync_backdrop(&mut self) {
        if let Some(id) = self.current_video_id() {
            self.backdrop.show(&id);
        }
    }

    /// Resolves and plays whatever `playback.current_track` is. A cached
    /// resolve plays instantly; otherwise the resolve round trip runs and
    /// the window past the cursor is re-prefetched so advancing is
    /// instant. The old sink is never torn down here: only a resolved
    /// stream replaces it.
    pub fn start_current(&mut self) {
        let Some(track) = self.playback.current_track().cloned() else {
            return;
        };
        // The new current track's own cover may already sit in the store
        // from the search-page prefetch: feed the accent at once, and
        // start the backdrop fade on the SAME event. One track change,
        // one transition (the round-5 verdict).
        self.sync_accent();
        self.sync_backdrop();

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
                self.prefetch_ahead();
                return;
            }
        }
        self.request_resolve(&track.video_id);
        self.prefetch_ahead();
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

    /// Re-anchors the prefetch window just past the queue cursor: the
    /// next five tracks in PLAYBACK order (straight or shuffled, via the
    /// order the advance rules follow) start resolving, so skipping or
    /// auto-advance plays instantly instead of a wait. Depth five per the
    /// native-resolver spec: the native path is one cheap request per
    /// track and the resolve cache is shared, so deeper prefetch costs
    /// little and keeps every next press instant. Every queue advance
    /// calls this (next/previous, a track's natural end, the queue-start
    /// swaps through [`Self::start_current`], and append-to-queue), and
    /// already-resolved plus in-flight entries are skipped, so a repeated
    /// call is a cheap no-op pass. A failed resolve releases its marker
    /// (the Failed message handler), so the guard never wedges shut.
    fn prefetch_ahead(&mut self) {
        let Some(current) = self.playback.current else {
            return;
        };
        // The ids are cloned out first: the order borrow must end before
        // the request mutates the in-flight set.
        let order = self.playback.order().to_vec();
        let Some(start) = order.iter().position(|&index| index == current) else {
            return;
        };
        let upcoming: Vec<String> = order[start + 1..]
            .iter()
            .take(5)
            .filter_map(|&index| self.playback.queue.get(index).map(|t| t.video_id.clone()))
            .collect();
        for video_id in upcoming {
            if self.playback.resolved.contains_key(&video_id)
                || self.resolving.contains(&video_id)
                || self.jobs.is_none()
            {
                continue;
            }
            self.request_resolve(&video_id);
        }
    }

    /// Appends to the queue; starts playing when nothing is current. An
    /// append while something plays does not move the cursor, but it
    /// lengthens the order the prefetch window reads, so the window is
    /// re-run to reach the appended tail (the guards dedupe).
    pub fn queue_track(&mut self, track: fastube_core::models::Track) {
        if self.playback.enqueue(track) {
            self.start_current();
        } else {
            self.prefetch_ahead();
        }
    }

    /// Toggles pause/resume of the current playback; a drained sink
    /// restarts the current track from zero. The player bar's toggle
    /// semantics, shared with the search cards' live play/pause buttons.
    pub fn toggle_current_playback(&mut self) {
        let restart = self
            .player
            .as_ref()
            .is_some_and(|p| p.drained() && !p.status().playing);
        if restart {
            self.start_current();
        } else if let Some(player) = &mut self.player {
            player.toggle();
        }
    }

    /// Starts an artist's top songs: one catalog request, the answer
    /// replaces the queue with the [`PlayOrigin::Artist`] tag and plays
    /// the first track through the keep-playing swap. The card's button
    /// spins while the fetch runs.
    pub fn play_artist_top_songs(&mut self, browse_id: &str) {
        self.fetch_collection(PlayOrigin::Artist(browse_id.to_owned()));
    }

    /// Starts an album: its track listing, the same pattern as the
    /// artist's top songs, with the [`PlayOrigin::Album`] tag.
    pub fn play_album_tracks(&mut self, browse_id: &str) {
        self.fetch_collection(PlayOrigin::Album(browse_id.to_owned()));
    }

    /// Sends the collection fetch for `origin` (dedup by its id).
    fn fetch_collection(&mut self, origin: PlayOrigin) {
        let Some(id) = origin.id().map(str::to_owned) else {
            return;
        };
        if self.jobs.is_none() || self.collection_fetching.contains(&id) {
            return;
        }
        let job = match &origin {
            PlayOrigin::Artist(_) => crate::jobs::Job::FetchArtistSongs {
                browse_id: id.clone(),
            },
            PlayOrigin::Album(_) => crate::jobs::Job::FetchAlbumTracks {
                browse_id: id.clone(),
            },
            PlayOrigin::Playlist(_) => crate::jobs::Job::FetchPlaylistPage {
                playlist_id: id.clone(),
            },
            PlayOrigin::Song(_) | PlayOrigin::None => return,
        };
        if let Some(jobs) = &self.jobs {
            jobs.send(job);
        }
        self.collection_fetching.insert(id);
    }

    /// Whether an artist/album fetch for `id` is in flight (the card's
    /// button spins).
    pub fn is_fetching_collection(&self, id: &str) -> bool {
        self.collection_fetching.contains(id)
    }

    /// Replaces the queue with a fetched collection and starts its first
    /// track (the old sink keeps sounding until the swap). The origin tag
    /// rides along: the source card's button reads live from it. Public:
    /// the catalog pages queue straight from their fetched listing.
    pub fn play_collection(
        &mut self,
        origin: PlayOrigin,
        tracks: Vec<fastube_core::models::Track>,
    ) {
        if tracks.is_empty() {
            return;
        }
        self.playback.play_all(tracks, 0);
        self.playback.origin = origin;
        self.start_current();
    }

    // ------------------------------------------------------------------
    // Pages and library (M5): fetch-once page feeds, the playlist hero's
    // play disc, and the account-playlist mutations.
    // ------------------------------------------------------------------

    /// The home feed once (signed in it personalizes, signed out the
    /// public feed answers and the page shows the explore content
    /// instead); the refresh button refetches.
    pub fn ensure_home(&mut self) {
        if self.jobs.is_none() || self.home_pending || self.home.is_some() {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::FetchHome);
            self.home_pending = true;
        }
    }

    /// The explore moods and genres once.
    pub fn ensure_moods(&mut self) {
        if self.jobs.is_none() || self.moods_pending || self.moods.is_some() {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::FetchMoods);
            self.moods_pending = true;
        }
    }

    /// The new-releases row once.
    pub fn ensure_new_releases(&mut self) {
        if self.jobs.is_none() || self.new_releases_pending || self.new_releases.is_some() {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::FetchNewReleases);
            self.new_releases_pending = true;
        }
    }

    /// Whether the moods or new-releases fetch is still running.
    pub fn explore_loading(&self) -> bool {
        self.moods_pending || self.new_releases_pending
    }

    /// One mood's playlist list once (cached by params).
    pub fn ensure_mood_playlists(&mut self, params: &str) {
        if self.jobs.is_none()
            || self.mood_fetching.contains(params)
            || self.mood_playlists.contains_key(params)
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::FetchMoodPlaylists {
                params: params.to_owned(),
            });
            self.mood_fetching.insert(params.to_owned());
        }
    }

    /// Whether the mood's list is still coming in.
    pub fn is_mood_loading(&self, params: &str) -> bool {
        self.mood_fetching.contains(params)
    }

    /// A catalog page once (cached by browse id; the refresh button
    /// invalidates).
    pub fn ensure_page(&mut self, id: &str, kind: PageKind) {
        if self.jobs.is_none()
            || self.pages.contains_key(id)
            || self.pages_fetching.contains(id)
            || id.is_empty()
        {
            return;
        }
        let job = match kind {
            PageKind::Album => jobs::Job::FetchAlbumPage {
                browse_id: id.to_owned(),
            },
            PageKind::Artist => jobs::Job::FetchArtistPage {
                browse_id: id.to_owned(),
            },
            PageKind::Playlist => jobs::Job::FetchPlaylistPage {
                playlist_id: id.to_owned(),
            },
        };
        if let Some(jobs) = &self.jobs {
            jobs.send(job);
            self.pages_fetching.insert(id.to_owned());
        }
    }

    /// Whether the page's fetch is in flight (the page's spinner).
    pub fn is_page_loading(&self, id: &str) -> bool {
        self.pages_fetching.contains(id)
    }

    /// Drops a cached page (the refresh button) so the next visit
    /// refetches it.
    pub fn invalidate_page(&mut self, id: &str) {
        self.pages.remove(id);
    }

    /// Plays a fetched page's listing as one queue (the hero's play
    /// disc), tagged with the playlist origin so the disc reads live.
    pub fn play_playlist(&mut self, playlist_id: &str, tracks: Vec<fastube_core::models::Track>) {
        self.play_collection(PlayOrigin::Playlist(playlist_id.to_owned()), tracks);
    }

    /// Queues a playlist straight from a card's play disc (the mood and
    /// feed playlist cards): a page already in the cache queues at once,
    /// otherwise the page fetches and the listing queues on arrival
    /// under the playlist origin tag (the disc reads busy from the
    /// shared collection-fetch state meanwhile).
    pub fn play_playlist_from_card(&mut self, playlist_id: &str) {
        if let Some(LoadedPage::Playlist(page)) = self.pages.get(playlist_id) {
            let tracks = page.tracks.clone();
            self.play_playlist(playlist_id, tracks);
            return;
        }
        if self.playlist_play_pending.is_some() {
            return;
        }
        self.playlist_play_pending = Some(playlist_id.to_owned());
        self.fetch_collection(PlayOrigin::Playlist(playlist_id.to_owned()));
    }

    /// Plays a collection shuffled: shuffle flips on for the queue and
    /// the play order shuffles around the first track (the hero pills'
    /// Shuffle). The origin tag rides along like the straight play.
    pub fn play_collection_shuffled(
        &mut self,
        origin: PlayOrigin,
        tracks: Vec<fastube_core::models::Track>,
    ) {
        if tracks.is_empty() {
            return;
        }
        self.playback.shuffle = true;
        self.play_collection(origin, tracks);
    }

    /// Creates an account playlist, optionally seeding it with the track
    /// the picker was opened from. One mutation at a time.
    pub fn create_playlist(&mut self, title: String, video_id: Option<String>) {
        if !self.signed_in
            || self.jobs.is_none()
            || self.playlist_mutating
            || title.trim().is_empty()
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::CreatePlaylist { title, video_id });
            self.playlist_mutating = true;
        }
    }

    /// Adds a track to an account playlist (the picker's row click).
    pub fn add_to_playlist(&mut self, playlist_id: String, video_id: String) {
        if !self.signed_in
            || self.jobs.is_none()
            || self.playlist_mutating
            || self.playlist_adding.is_some()
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::AddToPlaylist {
                playlist_id: playlist_id.clone(),
                video_id: video_id.clone(),
            });
            self.playlist_mutating = true;
            self.playlist_adding = Some((playlist_id, video_id));
        }
    }

    /// Whether this (playlist, video) add is still in flight (the
    /// picker's row spinner).
    pub fn is_adding_to(&self, playlist_id: &str, video_id: &str) -> bool {
        self.playlist_adding.as_ref() == Some(&(playlist_id.to_owned(), video_id.to_owned()))
    }

    /// Whether a mutation is in flight (the picker's create button and
    /// the page's rename/delete wait for it).
    pub fn is_playlist_mutating(&self) -> bool {
        self.playlist_mutating
    }

    /// Renames an account playlist (best-effort; the list refetches on
    /// the answer and the page's hero drops the edit field).
    pub fn rename_playlist(&mut self, playlist_id: String, title: String) {
        if !self.signed_in
            || self.jobs.is_none()
            || self.playlist_mutating
            || title.trim().is_empty()
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::RenamePlaylist {
                playlist_id: playlist_id.clone(),
                title: title.clone(),
            });
            self.playlist_mutating = true;
            // Optimistic title on the sidebar row; the list refetch
            // confirms it.
            if let Some(row) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                row.title = title;
            }
        }
    }

    /// Arms the two-step delete; a second call within the arm window
    /// really deletes (best-effort).
    pub fn delete_playlist(&mut self, playlist_id: String) {
        if !self.signed_in || self.jobs.is_none() || self.playlist_mutating {
            return;
        }
        if self
            .delete_armed
            .as_ref()
            .is_some_and(|(id, at)| *id == playlist_id && at.elapsed() < Duration::from_secs(4))
        {
            self.delete_armed = None;
            if let Some(jobs) = &self.jobs {
                jobs.send(jobs::Job::DeletePlaylist {
                    playlist_id: playlist_id.clone(),
                });
                self.playlist_mutating = true;
                self.pending_delete = Some(playlist_id);
            }
        } else {
            self.delete_armed = Some((playlist_id, Instant::now()));
        }
    }

    /// Whether the delete button is armed for this playlist (the label
    /// words the confirm).
    pub fn is_delete_armed(&self, playlist_id: &str) -> bool {
        self.delete_armed
            .as_ref()
            .is_some_and(|(id, at)| *id == playlist_id && at.elapsed() < Duration::from_secs(4))
    }

    /// Drops the rename/delete edit states (the page's cancel buttons
    /// and the route change).
    pub fn cancel_playlist_edits(&mut self) {
        self.renaming = None;
        self.renaming_buffer = None;
        self.delete_armed = None;
    }

    /// The transport's previous path (its button and Ctrl+Left): the
    /// track before this one under the shuffle rules, started in place.
    /// The window re-anchors here as well, so skipping backwards keeps
    /// the tracks after the new cursor warm.
    pub fn previous_track(&mut self) {
        if let Some(previous) = self.playback.previous_index() {
            self.playback.current = Some(previous);
            self.start_current();
            self.prefetch_ahead();
        }
    }

    /// The transport's next path (its button and Ctrl+Right). The cursor
    /// has moved, so the window is re-anchored here too: `start_current`
    /// covers the usual case, this call guarantees the new cursor's
    /// window even when that early-exits.
    pub fn next_track(&mut self) {
        if let Some(current) = self.playback.current
            && let Some(next) = self.playback.advance_from(Some(current))
        {
            self.playback.current = Some(next);
            self.start_current();
            self.prefetch_ahead();
        }
    }

    /// The queue drawer's jump: play the entry at `index` now (the rows
    /// after it become the upcoming window).
    pub fn jump_to_queue(&mut self, index: usize) {
        if self.playback.queue.get(index).is_none() {
            return;
        }
        self.playback.current = Some(index);
        self.start_current();
        self.prefetch_ahead();
    }

    /// Keyboard shortcuts, drained on the logic pass so they land even
    /// when the frame was idle: Space toggles play/pause, Ctrl+Up /
    /// Ctrl+Down step the volume by 5 percent, Ctrl+Left / Ctrl+Right go
    /// previous / next track. They yield whenever egui owns the
    /// keyboard: a focused text field types spaces and moves the caret,
    /// and the focused sliders step on the horizontal arrows without
    /// checking modifiers.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let ctrl = ctx.input(|input| input.modifiers.ctrl);
        let space = ctx.input(|input| input.key_pressed(egui::Key::Space) && !input.modifiers.ctrl);
        if space {
            self.toggle_current_playback();
        }
        if !ctrl {
            return;
        }
        let (up, down, left, right) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
            )
        });
        if up {
            self.nudge_volume(0.05);
        }
        if down {
            self.nudge_volume(-0.05);
        }
        if left {
            self.previous_track();
        }
        if right {
            self.next_track();
        }
    }

    /// Steps the volume by `delta` (clamped 0..1) onto the sink and the
    /// persisted setting. The player bar's percent label reads the
    /// setting, so it doubles as the step's feedback.
    fn nudge_volume(&mut self, delta: f32) {
        let current = self.settings.get().volume;
        let next = (current + delta).clamp(0.0, 1.0);
        if next == current {
            return;
        }
        if let Some(player) = &mut self.player {
            player.set_volume(next);
        }
        self.settings.set(|settings| settings.volume = next);
    }

    /// Hides the window to the tray (playback keeps going). Only the
    /// "Close to tray" setting routes closes here.
    pub fn hide_to_tray(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    /// The tray Exit path (and the close button without a tray): tear
    /// down on the next logic pass.
    pub fn request_exit(&mut self) {
        self.exiting = true;
    }

    /// The id of the track the player should be sounding (resolve pending
    /// or not).
    pub fn current_video_id(&self) -> Option<String> {
        self.playback
            .current_track()
            .map(|track| track.video_id.clone())
    }

    /// Clears the disk artwork cache (the settings page's button).
    /// In-memory textures keep showing for the session; new fetches
    /// refill the directory on demand.
    pub fn clear_artwork_cache(&self) {
        crate::cover::clear_art_dir();
    }

    /// Clears the resolve cache (the settings page's button). Headless
    /// test builds have no engine: nothing to clear there. Playback
    /// state in memory keeps for the session; later resolves start
    /// from the network and refill.
    pub fn clear_resolve_cache(&self) {
        if let Some(engine) = &self.resolve_engine
            && let Err(e) = engine.clear_resolve_cache()
        {
            tracing::warn!("resolve cache clear failed: {e}");
        }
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
            // A natural end is an advance like a skip: re-anchor the
            // window on the new cursor (the guards dedupe).
            self.prefetch_ahead();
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
        if (text.clone(), self.search_filter) == self.search_sent
            || text.len() < 2
            || self.jobs.is_none()
            || edited.elapsed() < SEARCH_DEBOUNCE
        {
            return;
        }
        if let Some(jobs) = &self.jobs {
            jobs.send(jobs::Job::Search {
                query: text.clone(),
                filter: self.search_filter,
            });
            self.search_sent = (text, self.search_filter);
        }
    }

    /// Drains the recognition run: live bars, phase moves, and the
    /// verdict. A match fills the search field and runs the search
    /// exactly the way pressing Enter does (the debounce clock is
    /// backdated, so maybe_search sends it this same pass).
    fn poll_recognize(&mut self, ctx: &egui::Context) {
        match self.recognize.poll() {
            Some(crate::state::recognize::Signal::Found(query)) => {
                self.nav.search_text = query.clone();
                self.prev_search = query;
                self.search_edited = Some(Instant::now() - SEARCH_DEBOUNCE);
                if !matches!(self.nav.route, Route::Search) {
                    self.nav.go(Route::Search);
                }
                self.resume_after_recognition();
            }
            Some(crate::state::recognize::Signal::WindowEnded) => {
                self.resume_after_recognition();
            }
            None => {}
        }
        // The strip animates: keep the frames coming faster than the
        // idle poll would.
        if self.recognize.busy() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// Playback resumes once the loopback window is over.
    fn resume_after_recognition(&mut self) {
        if self.paused_for_recognition {
            self.paused_for_recognition = false;
            if let Some(player) = &mut self.player {
                player.resume();
            }
        }
    }

    /// A listen chip: one capture window off the selected device. A
    /// loopback run pauses our own playback first, so the fingerprint
    /// hears only what plays elsewhere.
    pub fn start_recognition(&mut self, source: crate::recognize::Source) {
        if self.recognize.busy() || self.jobs.is_none() {
            return;
        }
        if source.is_loopback()
            && let Some(player) = &mut self.player
            && player.status().playing
        {
            player.pause();
            self.paused_for_recognition = true;
        }
        let http = self.client.clone();
        let key = self.settings.get().audd_api_key.trim().to_owned();
        self.recognize
            .start(source, http, (!key.is_empty()).then_some(key));
    }

    /// The chip click while listening: end the run, resume what the
    /// window paused.
    pub fn cancel_recognition(&mut self) {
        if self.recognize.cancel() {
            self.resume_after_recognition();
        }
    }

    /// The chip click on "Nothing found": put the pill back.
    pub fn dismiss_recognition(&mut self) {
        self.recognize.dismiss();
    }

    /// The settings pickers' device list (a few ms of WASAPI walking).
    pub fn refresh_audio_devices(&mut self) {
        self.audio_devices = Some(crate::recognize::list_devices());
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

    /// The palette every view paints with this frame: the dark theme
    /// instance resolved with the frame's accent.
    pub fn palette(&self) -> theme::Palette {
        theme::Palette::from_theme(&theme::Theme::dark(), self.accent())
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

    /// Whether a playlists fetch has landed this sign-in (the sidebar's
    /// empty message is only honest after one did).
    pub fn playlists_ready(&self) -> bool {
        self.playlists_loaded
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
                // The anonymous home (if it was fetched) gives way to the
                // personalized one; the playlist list arrives. A previous
                // sign-in's answer (or failure) must not leak into this
                // account's list state.
                self.home = None;
                self.home_pending = false;
                self.playlists.clear();
                self.playlists_pending = false;
                self.playlists_loaded = false;
                self.playlists_failed = false;
                self.ensure_playlists();
            }
            SigninResult::Cancelled | SigninResult::Failed(_) => {}
        }
    }

    /// Asks the worker for the signed-in playlist list once: sent only
    /// while no answer has landed and no fetch is out, so a failure or
    /// an empty answer never re-triggers at frame rate (the old guard
    /// refetched on every empty pass - half the sidebar's flicker).
    pub fn ensure_playlists(&mut self) {
        if self.signed_in
            && !self.playlists_pending
            && !self.playlists_loaded
            && !self.playlists_failed
            && let Some(jobs) = &self.jobs
        {
            jobs.send(jobs::Job::FetchPlaylists);
            self.playlists_pending = true;
        }
    }

    /// Refetches the signed-in playlist list (after any mutation).
    fn refresh_playlists_list(&mut self) {
        if self.signed_in && self.jobs.is_some() {
            self.playlists.clear();
            self.playlists_pending = false;
            self.playlists_loaded = false;
            self.playlists_failed = false;
            self.ensure_playlists();
        }
    }

    /// Signs out: clears the vault, the session cell, and the list.
    pub fn sign_out(&mut self) {
        crate::vault::Vault::new().clear();
        self.signed_in = false;
        self.playlists.clear();
        self.playlists_pending = false;
        self.playlists_loaded = false;
        self.playlists_failed = false;
        *self.session.lock().expect("session lock") = None;
        // Personalized feeds and private pages do not survive the
        // session; drop them so the pages re-render public content.
        self.home = None;
        self.home_pending = false;
        self.pages.clear();
        self.pages_fetching.clear();
        self.playlist_mutating = false;
        self.playlist_adding = None;
        self.last_added = None;
        self.playlist_play_pending = None;
        self.pending_delete = None;
        self.new_playlist_title.clear();
        self.cancel_playlist_edits();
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
    /// becomes a cover texture plus the blurred backdrop, and the playing
    /// cover drives the accent.
    fn drain_jobs(&mut self, ctx: &egui::Context) {
        use jobs::Msg;
        // Sends are collected and flushed after the loop: the queue lives
        // inside `self.jobs`, which must not stay borrowed across the
        // state mutations below.
        let mut sends: Vec<jobs::Job> = Vec::new();
        while let Some(msg) = self.jobs.as_ref().and_then(|jobs| jobs.try_recv()) {
            match msg {
                Msg::SearchDone {
                    query,
                    filter,
                    results,
                } => {
                    // A late answer for a superseded query is dropped: the
                    // spinner keeps spinning for the one the user asked
                    // for last.
                    if (query.clone(), filter) == self.search_sent {
                        let ids = results_cover_ids(&results);
                        self.queue_covers(&mut sends, &ids);
                        self.search_results = results;
                        self.search_completed = (query, filter);
                    }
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
                    // make sure its artwork is on its way. A track whose
                    // art the store already holds is skipped: the old path
                    // re-downloaded it, and the duplicate's late arrival
                    // started the backdrop fade long after the accent's
                    // (the desync the round-5 verdict names).
                    if !self.covers.has(&video_id)
                        && self.covers.mark_pending(&video_id)
                        && let Some(url) = thumb_url
                    {
                        sends.push(jobs::Job::FetchArt {
                            video_id: video_id.clone(),
                            url,
                        });
                    }
                    // Play it when it is still what the user asked for.
                    // Only here does the old sink get replaced: until the
                    // new stream exists, the current track keeps sounding.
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
                    // The store keeps the extraction; the accent feeds from
                    // it whenever this track turns current, whichever came
                    // first (art or click).
                    self.covers.insert(
                        ctx,
                        video_id.clone(),
                        image,
                        [accent[0], accent[1], accent[2]],
                    );
                    // EVERY arrival warms the backdrop's blur cache: the
                    // search prefetch lands long before the click, and
                    // with the refetch gate skipping stored covers no
                    // later artwork message would ever build the texture
                    // (the round-6 pitch-black regression).
                    self.backdrop.precache(ctx, &video_id, &rgba);
                    if self.current_video_id().as_deref() == Some(video_id.as_str()) {
                        self.backdrop.show(&video_id);
                        self.sync_accent();
                    }
                }
                Msg::PlaylistsDone { playlists } => {
                    let ids: Vec<(String, Option<String>)> = playlists
                        .iter()
                        .map(|p| (p.id.clone(), p.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &ids);
                    self.playlists = playlists;
                    self.playlists_pending = false;
                    // One landed fetch is what makes an empty list honest
                    // (the sidebar's message waits for this flag).
                    self.playlists_loaded = true;
                }
                Msg::ArtistSongs { browse_id, tracks } => {
                    self.collection_fetching.remove(&browse_id);
                    let covers: Vec<(String, Option<String>)> = tracks
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &covers);
                    self.play_collection(PlayOrigin::Artist(browse_id), tracks);
                }
                Msg::AlbumTracks { browse_id, tracks } => {
                    self.collection_fetching.remove(&browse_id);
                    let covers: Vec<(String, Option<String>)> = tracks
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &covers);
                    self.play_collection(PlayOrigin::Album(browse_id), tracks);
                }
                Msg::HomeDone { feed } => {
                    let ids: Vec<(String, Option<String>)> = feed
                        .shelves
                        .iter()
                        .flat_map(|shelf| {
                            shelf
                                .items
                                .iter()
                                .map(|card| (card.id.clone(), card.thumbnail_url.clone()))
                        })
                        .collect();
                    self.queue_covers(&mut sends, &ids);
                    self.home = Some(feed);
                    self.home_pending = false;
                }
                Msg::MoodsDone { moods } => {
                    self.moods = Some(moods);
                    self.moods_pending = false;
                }
                Msg::MoodPlaylistsDone { params, playlists } => {
                    let ids: Vec<(String, Option<String>)> = playlists
                        .iter()
                        .map(|p| (p.id.clone(), p.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &ids);
                    self.mood_fetching.remove(&params);
                    self.mood_playlists.insert(params, playlists);
                }
                Msg::NewReleasesDone { albums } => {
                    let ids: Vec<(String, Option<String>)> = albums
                        .iter()
                        .map(|a| (a.browse_id.clone(), a.thumbnail_url.clone()))
                        .collect();
                    self.queue_covers(&mut sends, &ids);
                    self.new_releases = Some(albums);
                    self.new_releases_pending = false;
                }
                Msg::AlbumPageDone { page } => {
                    let mut page = page;
                    let mut covers: Vec<(String, Option<String>)> = page
                        .tracks
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    if let Some(url) = &page.thumbnail_url {
                        covers.push((page.id.clone(), Some(url.clone())));
                    }
                    self.queue_covers(&mut sends, &covers);
                    // The album's own rows word no album navigation (you
                    // are on it): the title click opens this page, so the
                    // rows name it explicitly.
                    for track in &mut page.tracks {
                        if track.album_id.is_none() {
                            track.album_id = Some(page.id.clone());
                        }
                    }
                    let id = page.id.clone();
                    self.pages.insert(id.clone(), LoadedPage::Album(page));
                    self.pages_fetching.remove(&id);
                }
                Msg::ArtistPageDone { page } => {
                    let mut covers: Vec<(String, Option<String>)> = page
                        .top_tracks
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    covers.push((page.channel_id.clone(), page.thumbnail_url.clone()));
                    for shelf in &page.shelves {
                        for card in &shelf.items {
                            covers.push((card.id.clone(), card.thumbnail_url.clone()));
                        }
                    }
                    self.queue_covers(&mut sends, &covers);
                    let id = page.channel_id.clone();
                    // The banner art rides a separate high-res fetch (the
                    // thumb URL rewritten large); the page renders from the
                    // 224 cover until it lands.
                    if let Some(url) = &page.thumbnail_url
                        && !self.banners.contains_key(&id)
                    {
                        sends.push(jobs::Job::FetchBannerArt {
                            browse_id: id.clone(),
                            url: url.clone(),
                        });
                    }
                    self.pages.insert(id.clone(), LoadedPage::Artist(page));
                    self.pages_fetching.remove(&id);
                }
                Msg::BannerArt { browse_id, rgba } => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [jobs::BANNER_SIDE as usize, jobs::BANNER_SIDE as usize],
                        &rgba,
                    );
                    let texture = ctx.load_texture(
                        format!("banner-{browse_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.banners.insert(browse_id, texture);
                }
                Msg::PlaylistPageDone { page } => {
                    let mut covers: Vec<(String, Option<String>)> = page
                        .tracks
                        .iter()
                        .map(|t| (t.video_id.clone(), t.thumbnail_url.clone()))
                        .collect();
                    if let Some(url) = &page.thumbnail_url {
                        covers.push((page.id.clone(), Some(url.clone())));
                    }
                    self.queue_covers(&mut sends, &covers);
                    let id = page.id.clone();
                    // A card's play disc asked for this page: queue it now
                    // instead of only opening (the mood cards' play path).
                    let play_requested = self.playlist_play_pending.as_deref() == Some(id.as_str());
                    if play_requested {
                        self.playlist_play_pending = None;
                    }
                    // The listing clones out before the page moves into the
                    // cache: the play-on-arrival needs its own copy.
                    let tracks = page.tracks.clone();
                    self.pages.insert(id.clone(), LoadedPage::Playlist(page));
                    self.pages_fetching.remove(&id);
                    if play_requested {
                        self.play_playlist(&id, tracks);
                    }
                }
                Msg::PlaylistCreated { id, seeded } => {
                    self.playlist_mutating = false;
                    self.playlist_adding = None;
                    self.new_playlist_title.clear();
                    if let Some(video_id) = seeded {
                        self.last_added = Some((id.clone(), video_id));
                    }
                    tracing::info!(playlist_id = id, "playlist created");
                    self.refresh_playlists_list();
                }
                Msg::PlaylistMutated { playlist_id, added } => {
                    self.playlist_mutating = false;
                    self.playlist_adding = None;
                    if let Some(video_id) = added {
                        self.last_added = Some((playlist_id.clone(), video_id));
                    }
                    self.invalidate_page(&playlist_id);
                    self.cancel_playlist_edits();
                    if self.pending_delete.as_deref() == Some(playlist_id.as_str()) {
                        self.pending_delete = None;
                        // The deleted page cannot stay open.
                        if self.nav.route == Route::Collection(playlist_id.clone()) {
                            self.nav.go(Route::Home);
                        }
                    }
                    self.refresh_playlists_list();
                }
                Msg::CollectionFailed { browse_id } => {
                    // The fetch died: stop the card's spinner, start
                    // nothing (the click can retry).
                    self.collection_fetching.remove(&browse_id);
                    // A page or mood fetch died too: release its slot so
                    // the visit can retry.
                    self.pages_fetching.remove(&browse_id);
                    self.mood_fetching.remove(&browse_id);
                    // A play-on-arrival wish dies with its fetch: the
                    // disc's click can resend it.
                    if self.playlist_play_pending.as_deref() == Some(browse_id.as_str()) {
                        self.playlist_play_pending = None;
                    }
                }
                Msg::Failed { what, video_id } => {
                    if let Some(id) = video_id {
                        // A resolve that died releases its in-flight
                        // marker: the guard would otherwise wedge shut
                        // forever, keeping the row's spinner up, blocking
                        // the drained-sink advance, and making every
                        // later prefetch pass skip the slot.
                        if what.starts_with("resolve:") {
                            self.resolving.remove(&id);
                        } else if !what.starts_with("banner:") {
                            // A banner miss releases nothing: the artist
                            // page falls back to its 224 cover, and the
                            // channel id's cover marker is unrelated.
                            self.covers.clear_pending(&id);
                        }
                    }
                    if what.starts_with("playlists:") {
                        // Signed-out browse fails by design; do not spin,
                        // and stop the automatic retry: the list's message
                        // waits for a landed fetch (or a refresh press).
                        self.playlists_pending = false;
                        self.playlists_failed = true;
                    }
                    if what.starts_with("home:") {
                        self.home_pending = false;
                    }
                    if what.starts_with("moods:") {
                        self.moods_pending = false;
                    }
                    if what.starts_with("new releases:") {
                        self.new_releases_pending = false;
                    }
                    if what.starts_with("create playlist:")
                        || what.starts_with("add to playlist:")
                        || what.starts_with("rename playlist:")
                        || what.starts_with("delete playlist:")
                    {
                        self.playlist_mutating = false;
                        self.playlist_adding = None;
                        self.pending_delete = None;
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

/// Every (id, cover url) pair a search answer carries, for artwork
/// prefetching: the parsers fill thumbnail urls on all row types, and
/// the card views key the cover store by the same ids they paint with
/// (video id for songs, browse id for artists/albums, playlist id for
/// playlists). Duplicate rows across sections are fine: the store's
/// pending marker fetches each once.
fn results_cover_ids(
    results: &fastube_core::models::FilteredResults,
) -> Vec<(String, Option<String>)> {
    let mut ids: Vec<(String, Option<String>)> = Vec::new();
    let mut push = |id: &str, url: &Option<String>| {
        ids.push((id.to_owned(), url.clone()));
    };
    match results {
        fastube_core::models::FilteredResults::Sections(page) => {
            if let Some(best) = &page.best_result {
                push(&best.id, &best.thumbnail_url);
            }
            for track in &page.songs {
                push(&track.video_id, &track.thumbnail_url);
            }
            for artist in &page.artists {
                push(&artist.browse_id, &artist.thumbnail_url);
            }
            for album in &page.albums {
                push(&album.browse_id, &album.thumbnail_url);
            }
            for playlist in &page.playlists {
                push(&playlist.id, &playlist.thumbnail_url);
            }
            for track in &page.videos {
                push(&track.video_id, &track.thumbnail_url);
            }
        }
        fastube_core::models::FilteredResults::Tracks(tracks) => {
            for track in tracks {
                push(&track.video_id, &track.thumbnail_url);
            }
        }
        fastube_core::models::FilteredResults::Artists(cards) => {
            for card in cards {
                push(&card.browse_id, &card.thumbnail_url);
            }
        }
        fastube_core::models::FilteredResults::Albums(cards) => {
            for card in cards {
                push(&card.browse_id, &card.thumbnail_url);
            }
        }
        fastube_core::models::FilteredResults::Playlists(cards) => {
            for card in cards {
                push(&card.id, &card.thumbnail_url);
            }
        }
    }
    ids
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
        theme::Theme::dark().base.to_normalized_gamma_f32()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_started = Instant::now();
        if self.exiting {
            self.exit_now();
            return;
        }
        self.drain_tray(ctx);
        self.poll_signin();
        self.poll_recognize(ctx);
        self.maybe_search();
        self.ensure_playlists();
        self.drain_jobs(ctx);
        self.maintain_playback();
        self.handle_shortcuts(ctx);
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
        // The close paths (the drawn X and Alt+F4 both land here): with
        // the "Close to tray" setting on and a tray alive, the window
        // hides and playback keeps going (the tray's Show brings it
        // back); otherwise the close REALLY exits, through the same
        // explicit teardown the tray Exit uses.
        let close_requested = ui.ctx().input(|input| input.viewport().close_requested());
        let wants_tray_hide = (self.hide_to_tray || close_requested)
            && self.tray.is_some()
            && self.settings.get().close_to_tray
            && !self.exiting;
        self.hide_to_tray = false;
        if wants_tray_hide {
            if close_requested {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else if close_requested && !self.exiting {
            // A real close: cancel the native teardown (dropping the
            // audio and job threads here is the known hang) and take the
            // explicit exit path on the next logic pass.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_exit();
        }
        crate::ui::shell::draw(self, ui);
    }
}
