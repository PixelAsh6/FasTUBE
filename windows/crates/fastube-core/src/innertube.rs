//! Minimal InnerTube client for the anonymous YouTube Music catalog:
//! search, the home feed, the explore page, playlist/album pages, and
//! artist pages.
//!
//! Uses the public WEB_REMIX client context (the same identifiers the
//! music.youtube.com web player sends; keys are client identifiers, not
//! secrets). Parsing is defensive: unknown shapes degrade to fewer results,
//! never to an error, so catalog hiccups can't take pages down.
//!
//! Client bootstrap: on creation (and then at most every few hours) the
//! client fetches `https://music.youtube.com/` once and lifts the visitor
//! data string and InnerTube client version out of the page's `ytcfg`
//! blob, using them for every later request instead of the hard-coded
//! defaults. When that fetch fails the hard-coded values keep working.

use crate::Result;
use crate::models::{
    AlbumCard, AlbumPage, ArtistCard, ArtistPage, BestResult, BestResultKind, CardKind,
    CollectionPage, FilteredResults, HomeFeed, MediaCard, Mood, PlaylistCard, PlaylistPage,
    PlaylistSummary, SearchFilter, SearchPage, SearchResults, Shelf, Track,
};
use crate::session::{MUSIC_ORIGIN, Session};
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BASE: &str = "https://music.youtube.com/youtubei/v1";
const HOME_PAGE: &str = "https://music.youtube.com/";
/// The player page serves its full `ytcfg` blob only to browser-like
/// user agents; anything else gets a bot-gated shell page.
const PAGE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// A successful page config refresh retires the values for this long.
const CONFIG_REFRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// A failed (or skipped) bootstrap retries no sooner than this, so a dead
/// network cannot turn every request into a page fetch.
const CONFIG_RETRY: Duration = Duration::from_secs(10 * 60);
/// Used until a page fetch lifts the live values.
const DEFAULT_CLIENT_VERSION: &str = "1.20260101.01.00";

/// The player endpoint is called with the TV client context: that
/// surface still answers with plain stream `url` fields on its
/// formats, which the WEB clients ship as `signatureCipher` blobs
/// needing the page's decipher instead. Client identifiers, not
/// secrets; a stale version costs a fallback to yt-dlp, never a
/// failure.
const PLAYER_CLIENT_NAME: &str = "TVHTML5";
const PLAYER_CLIENT_VERSION: &str = "7.20260101.01.00";
/// The user agent the TV clients present with that context, so the
/// endpoint serves a TV-shaped answer.
const PLAYER_USER_AGENT: &str = "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version";

/// Visitor data + client version lifted from the music.youtube.com page.
#[derive(Debug, Clone)]
struct PageConfig {
    /// `X-Goog-Visitor-Id` / context `visitorData`; absent until a page
    /// fetch succeeds (requests work anonymously without it).
    visitor_data: Option<String>,
    client_version: String,
    /// Whether this config came from a live page fetch (vs the fallback).
    from_page: bool,
    fetched_at: Instant,
}

impl PageConfig {
    fn fallback() -> Self {
        Self {
            visitor_data: None,
            client_version: DEFAULT_CLIENT_VERSION.to_owned(),
            from_page: false,
            fetched_at: Instant::now(),
        }
    }
}

/// The YouTube Music catalog client. Anonymous by default; when a session
/// is attached (see [`Innertube::with_session`]) every request carries the
/// cookie header and POSTs also carry the SAPISIDHASH authorization.
/// Cheap to clone is not a goal; share one instance across the app.
pub struct Innertube {
    http: reqwest::Client,
    config: tokio::sync::Mutex<PageConfig>,
    session: Option<Session>,
}

impl Innertube {
    /// Creates an anonymous client and bootstraps the page config once;
    /// falls back to hard-coded values when the page fetch fails.
    pub async fn new(http: reqwest::Client) -> Self {
        let this = Self {
            http,
            config: tokio::sync::Mutex::new(PageConfig::fallback()),
            session: None,
        };
        this.refresh_config().await;
        this
    }

    /// Attaches a signed-in session: the header rides every request as
    /// `Cookie`, and POSTs get `Authorization: SAPISIDHASH ...` when the
    /// header carries a SAPISID.
    pub fn with_session(mut self, cookie_header: impl Into<String>) -> Self {
        self.session = Some(Session::new(cookie_header));
        self
    }

    /// The current page config, refreshed in the background when stale.
    /// Successes are trusted for [`CONFIG_REFRESH`]; failures retry after
    /// [`CONFIG_RETRY`].
    async fn config(&self) -> PageConfig {
        let snapshot = self.config.lock().await.clone();
        let window = if snapshot.from_page {
            CONFIG_REFRESH
        } else {
            CONFIG_RETRY
        };
        if snapshot.fetched_at.elapsed() < window {
            return snapshot;
        }
        self.refresh_config().await;
        self.config.lock().await.clone()
    }

    /// Fetches the music.youtube.com page and stores the lifted config,
    /// keeping the previous values when the fetch or extraction fails.
    async fn refresh_config(&self) {
        let fresh = match self.fetch_page_config().await {
            Ok(cfg) => cfg,
            Err(e) => {
                tracing::warn!("innertube: page-config bootstrap failed ({e}); using defaults");
                PageConfig::fallback()
            }
        };
        *self.config.lock().await = fresh;
    }

    /// One bootstrap attempt: GET the player page, scrape the two `ytcfg`
    /// strings out of it.
    async fn fetch_page_config(&self) -> Result<PageConfig> {
        let resp = self
            .http
            .get(HOME_PAGE)
            .header(reqwest::header::USER_AGENT, PAGE_USER_AGENT)
            .send()
            .await
            .map_err(|e| crate::Error::Innertube(format!("bootstrap: {e}")))?;
        if !resp.status().is_success() {
            return Err(crate::Error::Innertube(format!(
                "bootstrap: status {}",
                resp.status()
            )));
        }
        let page = resp
            .text()
            .await
            .map_err(|e| crate::Error::Innertube(format!("bootstrap body: {e}")))?;
        // The music.youtube.com page carries the visitor id as a camelCase
        // `visitorData` client field; other YouTube surfaces spell it
        // `VISITOR_DATA`. Never match the `EOM_VISITOR_DATA` variant.
        let visitor_data = extract_ytcfg_string(&page, "visitorData")
            .or_else(|| extract_ytcfg_string(&page, "VISITOR_DATA"));
        let client_version = extract_ytcfg_string(&page, "INNERTUBE_CONTEXT_CLIENT_VERSION")
            .or_else(|| extract_ytcfg_string(&page, "INNERTUBE_CLIENT_VERSION"));
        if visitor_data.is_none() && client_version.is_none() {
            return Err(crate::Error::Innertube(
                "bootstrap: no ytcfg markers on the page".to_owned(),
            ));
        }
        let cfg = PageConfig {
            visitor_data,
            client_version: client_version.unwrap_or_else(|| DEFAULT_CLIENT_VERSION.to_owned()),
            from_page: true,
            fetched_at: Instant::now(),
        };
        tracing::debug!(
            visitor_data_present = cfg.visitor_data.is_some(),
            version = %cfg.client_version,
            "innertube: page config lifted from music.youtube.com"
        );
        Ok(cfg)
    }

    /// Posts one InnerTube endpoint with the config-derived context. When
    /// a session is attached, the cookie header rides along, the
    /// SAPISIDHASH authorization is derived for the current time, and the
    /// lifted visitor data is left off (it belongs to an anonymous page
    /// session; ytmusicapi's authenticated pattern omits it too and lets
    /// Google mint a visitor for the account session).
    async fn post(&self, cfg: &PageConfig, endpoint: &str, mut body: Value) -> Result<Value> {
        let authenticated = self.session.is_some();
        if authenticated {
            strip_visitor_data(&mut body);
        }
        let visitor = if authenticated {
            None
        } else {
            cfg.visitor_data.as_deref()
        };
        self.execute_post(endpoint, body, visitor, None, self.session.as_ref())
            .await
    }

    /// The one POST every InnerTube endpoint funnels through: the url,
    /// the visitor header when the caller rides one, a user-agent
    /// override when the endpoint needs a client-consistent answer, and
    /// the session headers when a session is handed in (SAPISIDHASH
    /// derived for the current time). Nothing from the session is ever
    /// logged; the failed-call debug aid reads Google's error body only.
    async fn execute_post(
        &self,
        endpoint: &str,
        body: Value,
        visitor: Option<&str>,
        user_agent: Option<&str>,
        session: Option<&Session>,
    ) -> Result<Value> {
        let url = format!("{BASE}/{endpoint}?prettyPrint=false");
        let mut req = self.http.post(url).json(&body);
        if let Some(visitor) = visitor {
            req = req.header("X-Goog-Visitor-Id", visitor);
        }
        if let Some(user_agent) = user_agent {
            req = req.header(reqwest::header::USER_AGENT, user_agent);
        }
        let unix_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|age| age.as_secs())
            .unwrap_or_default();
        req = apply_session_headers(req, session, unix_time);
        let resp = req
            .send()
            .await
            .map_err(|e| crate::Error::Innertube(format!("innertube: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            log_failed_call(endpoint, status, resp).await;
            return Err(crate::Error::Innertube(format!(
                "innertube: status {status}"
            )));
        }
        resp.json()
            .await
            .map_err(|e| crate::Error::Innertube(format!("innertube parse: {e}")))
    }

    /// Search the YouTube Music catalog: the All layout, fully sectioned
    /// (top-result card plus the songs/artists/albums/playlists/videos
    /// shelves). The UI lays [`SearchPage`] out in its own order.
    pub async fn search_sections(&self, query: &str) -> Result<SearchPage> {
        let json = self.search_response(query, SearchFilter::All).await?;
        Ok(parse_search_page(query, &json))
    }

    /// Search under one filter chip: the same `search` endpoint with the
    /// filter's `params`, returning the matching typed list (`All`
    /// returns the whole sectioned page).
    pub async fn search_filtered(
        &self,
        query: &str,
        filter: SearchFilter,
    ) -> Result<FilteredResults> {
        let json = self.search_response(query, filter).await?;
        let page = parse_search_page(query, &json);
        Ok(match filter {
            SearchFilter::All => FilteredResults::Sections(Box::new(page)),
            SearchFilter::Songs => FilteredResults::Tracks(page.songs),
            SearchFilter::Videos => FilteredResults::Tracks(page.videos),
            SearchFilter::Artists => FilteredResults::Artists(page.artists),
            SearchFilter::Albums => FilteredResults::Albums(page.albums),
            SearchFilter::Playlists => FilteredResults::Playlists(page.playlists),
        })
    }

    /// The categorized answer of a plain search (pre-M4.5 shape), kept
    /// until the UI migrates to [`SearchPage`]/[`FilteredResults`]: a thin
    /// projection of [`Self::search_sections`].
    pub async fn search(&self, query: &str, limit: u32) -> Result<SearchResults> {
        let page = self.search_sections(query).await?;
        let mut results = SearchResults {
            query: query.to_owned(),
            top: page.best_result.as_ref().map(MediaCard::from),
            songs: page.songs.clone(),
            artists: page.artists.iter().map(MediaCard::from).collect(),
            albums: page.albums.iter().map(MediaCard::from).collect(),
            playlists: page.playlists.iter().map(MediaCard::from).collect(),
        };
        results.songs.truncate(limit as usize);
        results.artists.truncate(8);
        results.albums.truncate(8);
        results.playlists.truncate(8);
        Ok(results)
    }

    /// The raw InnerTube search response for `query` under `filter`
    /// (public catalog data; public so the CLI example's fixture recorder
    /// can store real responses for the parser tests).
    pub async fn search_response(&self, query: &str, filter: SearchFilter) -> Result<Value> {
        let cfg = self.config().await;
        let mut body = serde_json::json!({ "context": context(&cfg), "query": query });
        if let Some(params) = filter.params() {
            body["params"] = Value::String(params.to_owned());
        }
        self.post(&cfg, "search", body).await
    }

    /// The home feed: titled shelves of cards. Anonymous it answers with
    /// the public feed; with a session attached it personalizes to the
    /// signed-in account's mixes and recommendations.
    pub async fn browse_home(&self) -> Result<HomeFeed> {
        self.browse_shelves("FEmusic_home").await
    }

    /// The explore page: charts and moods/genres, as the same shelf/card
    /// model as the home feed.
    pub async fn browse_explore(&self) -> Result<HomeFeed> {
        self.browse_shelves("FEmusic_explore").await
    }

    /// A shelf feed by its browse id (`FEmusic_home`, `FEmusic_explore`).
    async fn browse_shelves(&self, browse_id: &str) -> Result<HomeFeed> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": browse_id }),
            )
            .await?;
        Ok(HomeFeed {
            shelves: parse_shelves(&json),
        })
    }

    /// A playlist (`VL…`, `PL…`, `RD…`) or album (`MPREb_…`, `OLAK5uy_…`) page.
    pub async fn browse_collection(&self, browse_id: &str) -> Result<CollectionPage> {
        // Playlist ids ride the VL prefix; album releases do not.
        let id = if browse_id.starts_with("PL") || browse_id.starts_with("RD") {
            format!("VL{browse_id}")
        } else {
            browse_id.to_owned()
        };
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": id }),
            )
            .await?;
        Ok(parse_collection(browse_id, &json))
    }

    /// An album release page (`MPREb_…`, `OLAK5uy_…`): the hero fields
    /// the page words plus the numbered track listing.
    pub async fn browse_album(&self, browse_id: &str) -> Result<AlbumPage> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": browse_id }),
            )
            .await?;
        Ok(parse_album_page(browse_id, &json))
    }

    /// A playlist page (`PL…`/`RD…`, the `VL` prefix rides on the wire):
    /// the same hero shape as the album page. Signed-in it also opens
    /// the account's private playlists.
    pub async fn browse_playlist(&self, playlist_id: &str) -> Result<PlaylistPage> {
        let id = format!("VL{playlist_id}");
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": id }),
            )
            .await?;
        Ok(parse_playlist_page(playlist_id, &json))
    }

    /// An artist page (channel id `UC…`).
    pub async fn browse_artist(&self, channel_id: &str) -> Result<ArtistPage> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": channel_id }),
            )
            .await?;
        Ok(parse_artist(channel_id, &json))
    }

    /// The signed-in user's playlist library (browse id
    /// `FEmusic_liked_playlists`; the older `FEmusic_playlists` browse id
    /// is rejected with 400 by current backends). Signed out, the response
    /// carries no playlist cards and the empty vec comes back - listing
    /// is tolerant by design, never an error.
    pub async fn library_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": "FEmusic_liked_playlists" }),
            )
            .await?;
        Ok(parse_library_playlists(&json))
    }

    /// The explore page's moods and genres: the navigation buttons' titles
    /// with the browse `params` each one carries (the key
    /// [`Self::browse_mood_playlists`] fetches a mood's playlist list
    /// with). Anonymous works: the buttons ride the public explore page.
    pub async fn browse_moods(&self) -> Result<Vec<Mood>> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": "FEmusic_explore" }),
            )
            .await?;
        Ok(parse_moods(&json))
    }

    /// One mood's playlist list: the moods-and-genres page browsed with
    /// the mood's `params`, its grids of playlist cards flattened.
    pub async fn browse_mood_playlists(&self, params: &str) -> Result<Vec<PlaylistCard>> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({
                    "context": context(&cfg),
                    "browseId": "FEmusic_moods_and_genres",
                    "params": params,
                }),
            )
            .await?;
        Ok(parse_mood_playlists(&json))
    }

    /// The new-releases page: the grid of album cards (`FEmusic_new_releases`).
    pub async fn browse_new_releases(&self) -> Result<Vec<AlbumCard>> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "browse",
                serde_json::json!({ "context": context(&cfg), "browseId": "FEmusic_new_releases" }),
            )
            .await?;
        Ok(parse_new_releases(&json))
    }

    /// Creates an account playlist (signed-in `playlist/create`), PRIVATE
    /// like every fresh YouTube Music playlist, and answers its id. The
    /// session must carry a SAPISID; otherwise Google answers an error
    /// which surfaces as [`crate::Error::Innertube`].
    pub async fn create_playlist(&self, title: &str) -> Result<String> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "playlist/create",
                serde_json::json!({
                    "context": context(&cfg),
                    "title": title,
                    "privacyStatus": "PRIVATE",
                }),
            )
            .await?;
        json.get("playlistId")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                crate::Error::Innertube("playlist/create returned no playlistId".to_owned())
            })
    }

    /// Adds one video to a playlist (signed-in `playlist/edit`,
    /// `ACTION_ADD_VIDEO`). Google dedupes: an item the playlist already
    /// holds answers success without changing the playlist, which the
    /// caller wants anyway.
    pub async fn add_playlist_item(&self, playlist_id: &str, video_id: &str) -> Result<()> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "playlist/edit",
                serde_json::json!({
                    "context": context(&cfg),
                    "playlistId": playlist_id,
                    "actions": [{ "action": "ACTION_ADD_VIDEO", "addedVideoId": video_id }],
                }),
            )
            .await?;
        mutate_status_ok(&json)
    }

    /// Renames an account playlist (signed-in `playlist/edit`,
    /// `ACTION_SET_PLAYLIST_NAME`).
    pub async fn rename_playlist(&self, playlist_id: &str, title: &str) -> Result<()> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "playlist/edit",
                serde_json::json!({
                    "context": context(&cfg),
                    "playlistId": playlist_id,
                    "actions": [{ "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": title }],
                }),
            )
            .await?;
        mutate_status_ok(&json)
    }

    /// Deletes an account playlist (signed-in `playlist/delete`).
    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "playlist/delete",
                serde_json::json!({
                    "context": context(&cfg),
                    "playlistId": playlist_id,
                }),
            )
            .await?;
        mutate_status_ok(&json)
    }

    /// One `player` endpoint round trip for `video_id`, returning the raw
    /// InnerTube response (`playabilityStatus`, `videoDetails`,
    /// `streamingData`). Parsing and the usable-stream pick live in
    /// [`crate::resolver`]; this method is the wire call only.
    ///
    /// The attempt always runs anonymously (no Cookie, no SAPISIDHASH,
    /// no visitor id): the TV context is answered with direct URLs
    /// without an account, and session-tagged player requests are the
    /// shape some accounts answer SABR-only (metadata but no per-rung
    /// URLs at all). A signed-in resolve therefore also tries this first
    /// and falls back to the cookie'd yt-dlp path when the answer is
    /// unusable.
    pub async fn player(&self, video_id: &str) -> Result<Value> {
        let body = serde_json::json!({
            "context": { "client": {
                "clientName": PLAYER_CLIENT_NAME,
                "clientVersion": PLAYER_CLIENT_VERSION,
                "hl": "en",
                "gl": "US",
            }},
            "videoId": video_id,
            // The content/age confirm opt-outs the TV clients send; they
            // keep otherwise-gated videos answering with playback data.
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        self.execute_post("player", body, None, Some(PLAYER_USER_AGENT), None)
            .await
    }
}

/// Removes `context.client.visitorData` from a request body: the lifted
/// visitor id belongs to an anonymous page fetch and must not ride an
/// authenticated request. Pure, so tests pin the behavior.
fn strip_visitor_data(body: &mut Value) {
    if let Some(client) = body
        .pointer_mut("/context/client")
        .and_then(Value::as_object_mut)
    {
        client.remove("visitorData");
    }
}

/// The InnerTube request context under the current page config. The
/// visitorData lands here for anonymous requests; [`Innertube::post`]
/// strips it for authenticated ones.
fn context(cfg: &PageConfig) -> Value {
    let mut client = serde_json::json!({
        "clientName": "WEB_REMIX",
        "clientVersion": cfg.client_version,
        "hl": "en",
        "gl": "US",
    });
    if let Some(visitor) = &cfg.visitor_data {
        client["visitorData"] = Value::String(visitor.clone());
    }
    serde_json::json!({ "client": client })
}

/// Puts the session headers on an API request: the raw cookie header as
/// `Cookie`, `X-Goog-AuthUser: 0` (ytmusicapi's authenticated pattern),
/// the origin headers the SAPISIDHASH binds against, a browser-like user
/// agent, and `Authorization: SAPISIDHASH ...` when the header carries a
/// SAPISID. Pure over (builder, session, time), so tests pin the headers
/// exactly; nothing is ever logged from the session here.
fn apply_session_headers(
    req: reqwest::RequestBuilder,
    session: Option<&Session>,
    unix_time: u64,
) -> reqwest::RequestBuilder {
    let Some(session) = session else {
        return req;
    };
    let req = req
        .header(reqwest::header::COOKIE, session.cookie_header())
        .header("X-Goog-AuthUser", "0")
        .header("x-origin", MUSIC_ORIGIN)
        .header(reqwest::header::ORIGIN, MUSIC_ORIGIN)
        .header(reqwest::header::USER_AGENT, PAGE_USER_AGENT);
    match session.sapisidhash(MUSIC_ORIGIN, unix_time) {
        Some(auth) => req.header(reqwest::header::AUTHORIZATION, auth),
        None => req,
    }
}

/// Debug aid (FASTUBE_DEBUG=1): on a failed InnerTube call, log the
/// status and the first ~500 chars of Google's response body to stderr.
/// The body is Google's error JSON (no credentials); request headers,
/// including the session cookie, are never logged.
async fn log_failed_call(endpoint: &str, status: reqwest::StatusCode, resp: reqwest::Response) {
    if std::env::var("FASTUBE_DEBUG").as_deref() != Ok("1") {
        return;
    }
    let body = resp.text().await.unwrap_or_default();
    let head: String = body.chars().take(500).collect();
    eprintln!("innertube {endpoint} failed: status {status} body: {head}");
}

/// Pulls the JSON string value of a `"KEY":"…"` pair out of a page's
/// `ytcfg` blob, keeping escape sequences intact.
fn extract_ytcfg_string(page: &str, key: &str) -> Option<String> {
    let marker = format!("\"{key}\":\"");
    let start = page.find(&marker)? + marker.len();
    let mut out = String::new();
    let mut chars = page[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push('\\');
                    out.push(next);
                }
            }
            '"' => break,
            _ => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

// ---------------------------------------------------------------------------
// Parsers (defensive: missing shapes yield empty, never errors)
// ---------------------------------------------------------------------------

/// The All layout / filtered search response: the top-result card plus
/// every row routed to its section. Three containers hold rows and all
/// parse: titled shelves (`musicShelfRenderer`, the filtered responses
/// and older layouts) route by their header title, the best-result card
/// shelf (`musicCardShelfRenderer`) carries the top songs beside the
/// card in its own contents, and the flat All layout (one row per item
/// section, no headers) routes by each row's own navigation and
/// wording. Rows the app doesn't show (profiles, podcast shows) and
/// unknown shapes degrade to fewer results, never to errors.
fn parse_search_page(query: &str, node: &Value) -> SearchPage {
    let mut page = SearchPage {
        query: query.to_owned(),
        ..Default::default()
    };
    page.best_result = first(node, "musicCardShelfRenderer").and_then(parse_best_result);
    let mut seen = SectionSets::default();
    // The best-result card's attached rows come FIRST (the card's own top
    // songs, before the flat sections repeat them; the per-section dedup
    // keeps the card's copy).
    for card in find_all(node, "musicCardShelfRenderer") {
        let Some(contents) = card.get("contents").and_then(Value::as_array) else {
            continue;
        };
        for item in contents {
            if item.get("musicResponsiveListItemRenderer").is_none() {
                continue;
            }
            if let Some(row) = infer_row(item) {
                push_row(&mut page, &mut seen, row);
            }
        }
    }
    for shelf in find_all(node, "musicShelfRenderer") {
        let section = section_of(&runs_text(shelf.get("title")));
        let Some(contents) = shelf.get("contents").and_then(Value::as_array) else {
            continue;
        };
        for item in contents {
            if item.get("musicResponsiveListItemRenderer").is_none() {
                continue;
            }
            let row = match section {
                Some(Section::Songs) => parse_responsive_track(item).map(SectionRow::Song),
                Some(Section::Videos) => parse_responsive_track(item).map(SectionRow::Video),
                Some(Section::Artists) => parse_artist_row(item).map(SectionRow::Artist),
                Some(Section::Albums) => parse_album_row(item).map(SectionRow::Album),
                Some(Section::Playlists) => parse_playlist_row(item).map(SectionRow::Playlist),
                None => infer_row(item),
            };
            if let Some(row) = row {
                push_row(&mut page, &mut seen, row);
            }
        }
    }
    // The flat All layout: rows wrapped in one itemSectionRenderer each.
    for section in find_all(node, "itemSectionRenderer") {
        let Some(contents) = section.get("contents").and_then(Value::as_array) else {
            continue;
        };
        for item in contents {
            if item.get("musicResponsiveListItemRenderer").is_none() {
                continue;
            }
            if let Some(row) = infer_row(item) {
                push_row(&mut page, &mut seen, row);
            }
        }
    }
    page
}

/// Files one parsed row into its [`SearchPage`] slot, deduped per section.
fn push_row(page: &mut SearchPage, seen: &mut SectionSets, row: SectionRow) {
    match row {
        SectionRow::Song(track) => {
            push_unique(&mut page.songs, &mut seen.songs, Some(track), |t| {
                t.video_id.clone()
            });
        }
        SectionRow::Video(track) => {
            push_unique(&mut page.videos, &mut seen.videos, Some(track), |t| {
                t.video_id.clone()
            });
        }
        SectionRow::Artist(card) => {
            push_unique(&mut page.artists, &mut seen.artists, Some(card), |a| {
                a.browse_id.clone()
            });
        }
        SectionRow::Album(card) => {
            push_unique(&mut page.albums, &mut seen.albums, Some(card), |a| {
                a.browse_id.clone()
            });
        }
        SectionRow::Playlist(card) => {
            push_unique(&mut page.playlists, &mut seen.playlists, Some(card), |p| {
                p.id.clone()
            });
        }
    }
}

/// Per-section dedup keys of one [`parse_search_page`] pass.
#[derive(Default)]
struct SectionSets {
    songs: std::collections::HashSet<String>,
    videos: std::collections::HashSet<String>,
    artists: std::collections::HashSet<String>,
    albums: std::collections::HashSet<String>,
    playlists: std::collections::HashSet<String>,
}

/// A row parsed from a headerless shelf: which section it belongs to.
#[derive(Debug, Clone)]
enum SectionRow {
    Song(Track),
    Video(Track),
    Artist(ArtistCard),
    Album(AlbumCard),
    Playlist(PlaylistCard),
}

/// Appends an already-parsed row when parsing succeeded and its key is
/// new for this section.
fn push_unique<T>(
    out: &mut Vec<T>,
    seen: &mut std::collections::HashSet<String>,
    parsed: Option<T>,
    key: impl Fn(&T) -> String,
) {
    if let Some(value) = parsed
        && seen.insert(key(&value))
    {
        out.push(value);
    }
}

/// Row-kind inference for headerless layouts: the row's own navigation
/// page type first (album/artist/playlist), then the song-vs-video
/// heuristic on the playable rows (video rows word "views" or "Video").
/// The other page types the flat layout carries (user profiles, podcast
/// shows) are skipped: the app doesn't render them from search.
fn infer_row(item: &Value) -> Option<SectionRow> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let page_type = row_browse_endpoint(renderer)
        .and_then(|endpoint| endpoint.pointer(ROW_PAGE_TYPE))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match page_type {
        "MUSIC_PAGE_TYPE_ALBUM" => parse_album_row(item).map(SectionRow::Album),
        "MUSIC_PAGE_TYPE_ARTIST" => parse_artist_row(item).map(SectionRow::Artist),
        "MUSIC_PAGE_TYPE_PLAYLIST" => parse_playlist_row(item).map(SectionRow::Playlist),
        // Playable audio rows (songs, videos, podcast episodes): they
        // word themselves in the subtitle runs; episodes carry the
        // NON_MUSIC_AUDIO_TRACK_PAGE type and an MPED browse id beside
        // their playlistItemData.
        "" | "MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE" => parse_playable_row(item),
        // User profiles, podcast shows and other page types the app
        // doesn't render from search.
        _ => None,
    }
}

/// A playable row, classified song-vs-video by its own wording.
fn parse_playable_row(item: &Value) -> Option<SectionRow> {
    let track = parse_responsive_track(item)?;
    let all = all_runs_text(item.get("musicResponsiveListItemRenderer")?);
    if all.contains("Video") || all.contains("views") {
        Some(SectionRow::Video(track))
    } else {
        Some(SectionRow::Song(track))
    }
}

/// Which shelf a title words ("Songs", "Community playlists", ...) maps
/// to; the casing and exact wording drift, the nouns don't.
fn section_of(title: &str) -> Option<Section> {
    let title = title.to_ascii_lowercase();
    if title.contains("playlist") {
        Some(Section::Playlists)
    } else if title.contains("song") {
        Some(Section::Songs)
    } else if title.contains("video") {
        Some(Section::Videos)
    } else if title.contains("artist") {
        Some(Section::Artists)
    } else if title.contains("album") {
        Some(Section::Albums)
    } else {
        None
    }
}

/// A search section: which [`SearchPage`] slot its rows belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Songs,
    Videos,
    Artists,
    Albums,
    Playlists,
}

/// The top-result card (`musicCardShelfRenderer`). The card navigates to
/// the artist channel, the song's watch page, an album or a playlist -
/// on the card level or the title run's; anything else is skipped,
/// never guessed.
fn parse_best_result(card: &Value) -> Option<BestResult> {
    let title = card
        .pointer("/title/runs/0/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)?;
    let subtitle = runs_text(card.get("subtitle"));
    // The subtitle's artist-typed run names the artist page the card's
    // artist line opens (song cards word it too: "Song • Daft Punk • 2001").
    let artist_browse_id = browse_id_of_run_type(
        card.get("subtitle")
            .and_then(|s| s.get("runs"))
            .and_then(Value::as_array)
            .map(|runs| runs.as_slice())
            .unwrap_or(&[]),
        &["MUSIC_PAGE_TYPE_ARTIST", "MUSIC_PAGE_TYPE_USER_CHANNEL"],
    );
    let thumbnail_url = card
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    let endpoint = card
        .get("navigationEndpoint")
        .filter(|endpoint| !endpoint.is_null())
        .or_else(|| card.pointer("/title/runs/0/navigationEndpoint"))?;
    if let Some(video_id) = endpoint
        .pointer("/watchEndpoint/videoId")
        .and_then(Value::as_str)
    {
        return Some(BestResult {
            kind: BestResultKind::Song,
            title,
            subtitle,
            id: video_id.to_owned(),
            artist_browse_id,
            // A song card always has a video id to derive its cover from
            // when the card words none.
            thumbnail_url: thumbnail_url.or_else(|| video_art_url(video_id)),
        });
    }
    let (id, kind) = classify_navigation(Some(endpoint))?;
    let kind = match kind {
        CardKind::Artist => BestResultKind::Artist,
        CardKind::Album => BestResultKind::Album,
        CardKind::Playlist => BestResultKind::Playlist,
        CardKind::Track | CardKind::Video => return None,
    };
    Some(BestResult {
        kind,
        title,
        subtitle,
        id,
        artist_browse_id,
        thumbnail_url,
    })
}

/// An artist row: a row navigating to an artist channel page, with the
/// audience stat line when present.
fn parse_artist_row(item: &Value) -> Option<ArtistCard> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let endpoint = row_browse_endpoint(renderer)?;
    let browse_id = endpoint
        .pointer("/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let page_type = endpoint
        .pointer(ROW_PAGE_TYPE)
        .and_then(Value::as_str)
        .unwrap_or_default();
    if page_type != "MUSIC_PAGE_TYPE_ARTIST"
        && !(page_type.is_empty() && browse_id.starts_with("UC"))
    {
        return None;
    }
    let name = flex_text(renderer, 0);
    if name.is_empty() {
        return None;
    }
    // The stat line is the subtitle's last segment as the row words it
    // ("249M monthly audience", "5.4M subscribers"); the kind word and
    // user profiles' @handles are dropped.
    let joined: String = flex_column_runs(renderer, 1)
        .iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .collect();
    let subscriber_count = joined
        .split(['\u{2022}', '|'])
        .rev()
        .map(str::trim)
        .find(|part| !part.is_empty() && !matches!(*part, "Artist" | "Profile"))
        .map(str::to_owned);
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    Some(ArtistCard {
        name,
        browse_id: browse_id.to_owned(),
        subscriber_count,
        thumbnail_url,
    })
}

/// An album row: a row navigating to an album release, with the artist
/// line, the release year and the playable playlist id when present.
fn parse_album_row(item: &Value) -> Option<AlbumCard> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let endpoint = row_browse_endpoint(renderer)?;
    let browse_id = endpoint
        .pointer("/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let page_type = endpoint
        .pointer(ROW_PAGE_TYPE)
        .and_then(Value::as_str)
        .unwrap_or_default();
    if page_type != "MUSIC_PAGE_TYPE_ALBUM"
        && !browse_id.starts_with("MPREb")
        && !browse_id.starts_with("OLAK5uy")
    {
        return None;
    }
    let title = flex_text(renderer, 0);
    if title.is_empty() {
        return None;
    }
    let column = flex_column_runs(renderer, 1);
    let year = column
        .iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .find(|text| text.trim().len() == 4 && text.trim().chars().all(|c| c.is_ascii_digit()))
        .map(str::to_owned);
    let playlist_id = find_all(renderer, "watchEndpoint")
        .into_iter()
        .filter_map(|watch| watch.get("playlistId").and_then(Value::as_str))
        .find(|id| id.starts_with("OLAK5uy"))
        .map(str::to_owned);
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    Some(AlbumCard {
        title,
        browse_id: browse_id.to_owned(),
        playlist_id,
        artist: artist_line(renderer),
        year,
        thumbnail_url,
    })
}

/// A community-playlist row: a row navigating to a playlist page, with
/// the author line and the track count when present.
fn parse_playlist_row(item: &Value) -> Option<PlaylistCard> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let endpoint = row_browse_endpoint(renderer)?;
    let browse_id = endpoint
        .pointer("/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
    if !id.starts_with("PL") && !id.starts_with("RD") {
        return None;
    }
    let title = flex_text(renderer, 0);
    if title.is_empty() {
        return None;
    }
    let column = flex_column_runs(renderer, 1);
    let author = artist_from_runs(column)
        .or_else(|| plain_artist_from_runs(column))
        .unwrap_or_default();
    let count = column
        .iter()
        .chain(
            renderer
                .get("secondSubtitle")
                .and_then(Value::as_object)
                .and_then(|o| o.get("runs"))
                .and_then(Value::as_array)
                .map(|runs| runs.as_slice())
                .unwrap_or(&[]),
        )
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .find_map(parse_count);
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    Some(PlaylistCard {
        title,
        id: id.to_owned(),
        author,
        count: count.unwrap_or(0),
        thumbnail_url,
    })
}

/// "1,024 songs" / "50 items" / "12 tracks" -> 1024 / 50 / 12; anything
/// else -> None.
fn parse_count(text: &str) -> Option<u32> {
    let text = text.trim();
    let (number, unit) = text.split_once(' ')?;
    let unit = unit.trim_end_matches('s');
    if !matches!(unit, "song" | "item" | "track" | "video" | "episode") {
        return None;
    }
    number.replace(',', "").parse().ok()
}

/// The row-level browse navigation, else the title run's (some rows
/// carry navigation only on the title run). Explicit nulls count as
/// absent.
fn row_browse_endpoint(renderer: &Value) -> Option<&Value> {
    let row_endpoint = renderer
        .get("navigationEndpoint")
        .filter(|e| !e.is_null())
        .filter(|e| e.pointer("/browseEndpoint/browseId").is_some());
    if row_endpoint.is_some() {
        return row_endpoint;
    }
    renderer.pointer(
        "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint",
    )
}

/// The page-type pointer inside a browse navigation.
const ROW_PAGE_TYPE: &str = "/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType";

/// Every carousel shelf in the response tree, in document order.
fn parse_carousels(node: &Value) -> Vec<Shelf> {
    let mut shelves = Vec::new();
    for renderer in find_all(node, "musicCarouselShelfRenderer") {
        let title = renderer
            .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title/runs/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut items = Vec::new();
        if let Some(contents) = renderer.get("contents").and_then(Value::as_array) {
            for item in contents {
                if let Some(card) = parse_two_row_card(item) {
                    items.push(card);
                } else if let Some(card) = parse_responsive_card(item) {
                    items.push(card);
                }
            }
        }
        if !title.is_empty() && !items.is_empty() {
            shelves.push(Shelf { title, items });
        }
    }
    shelves
}

/// The titled shelf of a feed (`musicShelfRenderer`): the home feed's
/// quick-picks shape alongside the carousels. Rows parse as cards through
/// the same two paths the carousels take.
fn parse_shelf_of_cards(renderer: &Value) -> Option<Shelf> {
    let title = shelf_title(renderer)?;
    let contents = renderer.get("contents")?.as_array()?;
    let mut items = Vec::new();
    for item in contents {
        if let Some(card) = parse_two_row_card(item) {
            items.push(card);
        } else if let Some(card) = parse_responsive_card(item) {
            items.push(card);
        }
    }
    (!items.is_empty()).then_some(Shelf { title, items })
}

/// The title of a `musicShelfRenderer` (runs or `simpleText`), None when
/// the shelf words none.
fn shelf_title(renderer: &Value) -> Option<String> {
    let title = renderer.get("title").map(text_of).unwrap_or_default();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The shelf feed's full shelf list: carousels first, then the titled
/// plain shelves (the home feed's quick picks ride the second shape),
/// in document order. The artist page parser stays on
/// [`parse_carousels`]: its top-songs shelf is read by name, not as a
/// card row.
fn parse_shelves(node: &Value) -> Vec<Shelf> {
    let mut shelves = parse_carousels(node);
    for renderer in find_all(node, "musicShelfRenderer") {
        if let Some(shelf) = parse_shelf_of_cards(renderer) {
            shelves.push(shelf);
        }
    }
    shelves
}

/// A playlist or album page: `musicResponsiveHeaderRenderer` plus a
/// playlist shelf (`musicPlaylistShelfRenderer`) or plain shelf
/// (`musicShelfRenderer`) of tracks.
fn parse_collection(id: &str, node: &Value) -> CollectionPage {
    let header = first(node, "musicResponsiveHeaderRenderer");
    let title = header
        .and_then(|h| h.pointer("/title/runs/0/text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let subtitle = runs_text(header.and_then(|h| h.get("subtitle")));
    let second_subtitle = runs_text(header.and_then(|h| h.get("secondSubtitle")));
    let thumbnail_url = header
        .and_then(|h| h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"))
        .and_then(pick_thumbnail);
    let mut tracks = Vec::new();
    for shelf_kind in ["musicPlaylistShelfRenderer", "musicShelfRenderer"] {
        if let Some(shelf) = first(node, shelf_kind) {
            if let Some(contents) = shelf.get("contents").and_then(Value::as_array) {
                for item in contents {
                    if let Some(track) = parse_responsive_track(item) {
                        tracks.push(track);
                    }
                }
            }
            if !tracks.is_empty() {
                break;
            }
        }
    }
    CollectionPage {
        id: id.to_owned(),
        title,
        subtitle,
        second_subtitle,
        thumbnail_url,
        tracks,
    }
}

/// The header runs' artist line plus its channel id: the artist-typed
/// run's text and browse id, else the plain first artist-looking segment
/// with no navigation.
fn header_artist_line(runs: &[Value]) -> (String, Option<String>) {
    let mut name = String::new();
    let mut browse_id = None;
    for run in runs {
        let text = run.get("text").and_then(Value::as_str).unwrap_or_default();
        // The run's browse endpoint is already the browseEndpoint object
        // (one level below navigationEndpoint), so the page type sits at
        // the supported-configs path from here - the row-level constant
        // would repeat the browseEndpoint segment.
        let endpoint = run.pointer("/navigationEndpoint/browseEndpoint");
        let page_type = endpoint
            .and_then(|e| {
                e.pointer(
                    "/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
                )
            })
            .and_then(Value::as_str)
            .unwrap_or_default();
        if matches!(
            page_type,
            "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL"
        ) {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !name.is_empty() {
                name.push_str(", ");
            }
            name.push_str(trimmed);
            if browse_id.is_none()
                && let Some(id) = endpoint
                    .and_then(|e| e.get("browseId"))
                    .and_then(Value::as_str)
            {
                browse_id = Some(id.to_owned());
            }
        }
    }
    if name.is_empty() {
        name = plain_artist_from_runs(runs).unwrap_or_default();
    }
    (name, browse_id)
}

/// The header runs' 4-digit year segment, when one words itself there
/// (its own run, or glued into a bullet-joined one).
fn header_year(runs: &[Value]) -> Option<String> {
    runs.iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .find_map(header_year_from_text)
}

/// The track listing under a collection header: the playlist shelf first,
/// then the plain shelf, first non-empty wins (the same order
/// [`parse_collection`] reads).
fn collection_tracks(node: &Value) -> Vec<Track> {
    let mut tracks = Vec::new();
    for shelf_kind in ["musicPlaylistShelfRenderer", "musicShelfRenderer"] {
        if let Some(shelf) = first(node, shelf_kind)
            && let Some(contents) = shelf.get("contents").and_then(Value::as_array)
        {
            for item in contents {
                if let Some(track) = parse_responsive_track(item) {
                    tracks.push(track);
                }
            }
            if !tracks.is_empty() {
                break;
            }
        }
    }
    tracks
}

/// An album release page: `musicResponsiveHeaderRenderer` whose subtitle
/// words "Artist • Year" (the artist run navigating to the channel),
/// above the numbered track shelf.
fn parse_album_page(id: &str, node: &Value) -> AlbumPage {
    let header = first(node, "musicResponsiveHeaderRenderer");
    let title = header
        .and_then(|h| h.pointer("/title/runs/0/text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let runs = header_runs(header);
    let (artist, artist_browse_id) = header_artist_line(runs);
    let year = header_year(runs);
    let subtitle = runs_text(header.and_then(|h| h.get("subtitle")));
    let second_subtitle = runs_text(header.and_then(|h| h.get("secondSubtitle")));
    let thumbnail_url = header
        .and_then(|h| h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"))
        .and_then(pick_thumbnail);
    AlbumPage {
        id: id.to_owned(),
        title,
        artist,
        artist_browse_id,
        year,
        subtitle,
        second_subtitle,
        thumbnail_url,
        description: parse_description_shelf(node),
        tracks: collection_tracks(node),
    }
}

/// A playlist page: the same header shape; the owner line comes from the
/// subtitle's channel-typed run when it carries one.
fn parse_playlist_page(id: &str, node: &Value) -> PlaylistPage {
    let header = first(node, "musicResponsiveHeaderRenderer");
    let title = header
        .and_then(|h| h.pointer("/title/runs/0/text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let runs = header_runs(header);
    let (author, author_browse_id) = header_artist_line(runs);
    let subtitle = runs_text(header.and_then(|h| h.get("subtitle")));
    let second_subtitle = runs_text(header.and_then(|h| h.get("secondSubtitle")));
    let thumbnail_url = header
        .and_then(|h| h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"))
        .and_then(pick_thumbnail);
    PlaylistPage {
        id: id.to_owned(),
        title,
        author,
        author_browse_id,
        subtitle,
        second_subtitle,
        thumbnail_url,
        description: parse_description_shelf(node),
        tracks: collection_tracks(node),
    }
}

/// The page's description shelf (`musicDescriptionShelfRenderer`), when
/// the release or playlist ships one: the joined run text, trimmed.
/// `None` when no shelf words itself.
fn parse_description_shelf(node: &Value) -> Option<String> {
    let shelf = first(node, "musicDescriptionShelfRenderer")?;
    let text = shelf.get("description").map(text_of).unwrap_or_default();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The header subtitle's runs (empty slice when the shape is absent).
fn header_runs(header: Option<&Value>) -> &[Value] {
    const NO_RUNS: [Value; 0] = [];
    header
        .and_then(|h| h.get("subtitle"))
        .and_then(|s| s.get("runs"))
        .and_then(Value::as_array)
        .map(|runs| runs.as_slice())
        .unwrap_or(NO_RUNS.as_slice())
}

/// The explore page's moods and genres: every navigation button's text
/// and browse params. Buttons ride two title spellings (`buttonText` and
/// `title`); anything without a params-bearing click endpoint is skipped.
fn parse_moods(node: &Value) -> Vec<Mood> {
    let mut moods = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for renderer in find_all(node, "musicNavigationButtonRenderer") {
        let title = renderer
            .pointer("/buttonText/runs/0/text")
            .or_else(|| renderer.pointer("/title/runs/0/text"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        let params = renderer
            .pointer("/clickEndpoint/browseEndpoint/params")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let (Some(title), Some(params)) = (title, params) else {
            continue;
        };
        if seen.insert(params.clone()) {
            moods.push(Mood { title, params });
        }
    }
    moods
}

/// One mood's playlist list: every two-row playlist card under the
/// moods-and-genres answer, wherever the grids hide them.
fn parse_mood_playlists(node: &Value) -> Vec<PlaylistCard> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for renderer in find_all(node, "musicTwoRowItemRenderer") {
        if let Some(card) = parse_two_row_playlist(renderer)
            && seen.insert(card.id.clone())
        {
            out.push(card);
        }
    }
    out
}

/// The new-releases grid: every two-row album card under the page.
fn parse_new_releases(node: &Value) -> Vec<AlbumCard> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for renderer in find_all(node, "musicTwoRowItemRenderer") {
        if let Some(card) = parse_two_row_album(renderer)
            && seen.insert(card.browse_id.clone())
        {
            out.push(card);
        }
    }
    out
}

/// A two-row playlist card (`musicTwoRowItemRenderer` navigating to a
/// playlist page): the mood grids' card shape. The author is the
/// subtitle's first segment; the count rides wherever the card words it.
fn parse_two_row_playlist(renderer: &Value) -> Option<PlaylistCard> {
    let (id, kind) = classify_navigation(
        renderer
            .get("navigationEndpoint")
            .or_else(|| renderer.pointer("/title/runs/0/navigationEndpoint")),
    )?;
    if !matches!(kind, CardKind::Playlist) {
        return None;
    }
    let title = renderer
        .pointer("/title/runs/0/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)?;
    let subtitle = runs_text(renderer.get("subtitle"));
    // The author is the subtitle's owner segment: the kind word and the
    // count line are dropped by the same filter the search rows use.
    let author = subtitle
        .split(['\u{2022}', '|'])
        .map(str::trim)
        .find(|part| !part.is_empty() && is_artist_part(part))
        .unwrap_or_default()
        .to_owned();
    let count = subtitle
        .split(['\u{2022}', '|'])
        .find_map(parse_count)
        .unwrap_or(0);
    let thumbnail_url = renderer
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    Some(PlaylistCard {
        title,
        id,
        author,
        count,
        thumbnail_url,
    })
}

/// A two-row album card: the new-releases grid's shape. The artist is
/// the subtitle's artist-looking segment, the year its 4-digit one.
fn parse_two_row_album(renderer: &Value) -> Option<AlbumCard> {
    let (id, kind) = classify_navigation(
        renderer
            .get("navigationEndpoint")
            .or_else(|| renderer.pointer("/title/runs/0/navigationEndpoint")),
    )?;
    if !matches!(kind, CardKind::Album) {
        return None;
    }
    let title = renderer
        .pointer("/title/runs/0/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)?;
    let subtitle = runs_text(renderer.get("subtitle"));
    let artist = subtitle
        .split(['\u{2022}', '|'])
        .map(str::trim)
        .find(|part| !part.is_empty() && is_artist_part(part))
        .unwrap_or_default()
        .to_owned();
    let year = header_year_from_text(&subtitle);
    let playlist_id = find_all(renderer, "watchEndpoint")
        .into_iter()
        .filter_map(|watch| watch.get("playlistId").and_then(Value::as_str))
        .find(|id| id.starts_with("OLAK5uy"))
        .map(str::to_owned);
    let thumbnail_url = renderer
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    Some(AlbumCard {
        title,
        browse_id: id,
        playlist_id,
        artist,
        year,
        thumbnail_url,
    })
}

/// A 4-digit year segment inside a plain text line.
fn header_year_from_text(text: &str) -> Option<String> {
    text.split(['\u{2022}', '|'])
        .map(str::trim)
        .find(|text| text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

/// Whether a playlist mutation's answer spells success. Google answers
/// `STATUS_SUCCEEDED` (and an already-in-playlist add dedupes to success
/// too); anything explicitly failed, or carrying an `error` object, is
/// an [`crate::Error::Innertube`] with the status text.
fn mutate_status_ok(json: &Value) -> Result<()> {
    let status = json
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("STATUS_SUCCEEDED");
    if status.starts_with("STATUS_FAILED") || json.get("error").is_some() {
        return Err(crate::Error::Innertube(format!(
            "playlist mutation: {status}"
        )));
    }
    Ok(())
}

/// An artist page: immersive header (name, counts, photo), the "Top
/// songs" shelf, the discography carousels (Albums, Singles) and the
/// about shelf.
fn parse_artist(channel_id: &str, node: &Value) -> ArtistPage {
    let header = first(node, "musicImmersiveHeaderRenderer");
    let name = header
        .and_then(|h| h.pointer("/title/runs/0/text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let monthly_listeners = header
        .and_then(|h| h.pointer("/monthlyListenerCount/runs/0/text"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let subscriber_count = header
        .and_then(|h| {
            h.pointer("/subscriptionButton/subscribeButtonRenderer/subscriberCountText/runs/0/text")
        })
        .and_then(Value::as_str)
        .map(str::to_string);
    let thumbnail_url = header
        .and_then(|h| h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"))
        .and_then(pick_thumbnail);
    // The top-songs queue comes from the shelf the page words as songs;
    // when no title says so, the first responsive-row shelf stands in.
    // Other responsive shelves (Videos) must not leak into the queue,
    // which is why the winner is picked before any rows are read.
    let shelves_by_name = find_all(node, "musicShelfRenderer");
    let songs_shelf = shelves_by_name
        .iter()
        .find(|shelf| shelf_title(shelf).is_some_and(|t| t.to_ascii_lowercase().contains("song")))
        .or_else(|| shelves_by_name.first())
        .copied();
    let mut top_tracks = Vec::new();
    if let Some(section) = songs_shelf
        && let Some(contents) = section.get("contents").and_then(Value::as_array)
    {
        for item in contents {
            if let Some(track) = parse_responsive_track(item) {
                top_tracks.push(track);
            }
        }
    }
    let shelves = parse_carousels(node);
    let mut about = None;
    if let Some(description) =
        first(node, "musicDescriptionShelfRenderer").and_then(|d| d.get("description"))
    {
        let text = runs_text(Some(description));
        if !text.is_empty() {
            about = Some(text);
        }
    }
    ArtistPage {
        channel_id: channel_id.to_owned(),
        name,
        thumbnail_url,
        monthly_listeners,
        subscriber_count,
        top_tracks,
        shelves,
        about,
    }
}

/// The signed-in library playlists tab: a grid of `musicTwoRowItemRenderer`
/// cards, each navigating to its playlist page. The "New playlist" button
/// card and the auto "Liked Music" card navigate elsewhere (or to no
/// PL/RD id), so the id filter drops them naturally. Signed-out or
/// reshaped responses hold no such cards, so the empty vec is the
/// tolerant result, never an error.
fn parse_library_playlists(node: &Value) -> Vec<PlaylistSummary> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for renderer in find_all(node, "musicTwoRowItemRenderer") {
        let Some(id) = library_playlist_id(renderer) else {
            continue;
        };
        let title = renderer
            .pointer("/title/runs/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if title.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        out.push(PlaylistSummary {
            id,
            title,
            count: library_playlist_count(renderer),
            thumbnail_url: renderer
                .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
                .and_then(pick_thumbnail),
        });
    }
    out
}

/// The playlist browse id on a library card: a `VL…` browse id (or a bare
/// `PL…`/`RD…`), VL prefix stripped like everywhere else. Cards that
/// navigate to a non-playlist page (buttons, auto mixes) return None.
fn library_playlist_id(renderer: &Value) -> Option<String> {
    let browse = renderer
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let id = browse.strip_prefix("VL").unwrap_or(browse);
    (id.starts_with("PL") || id.starts_with("RD")).then(|| id.to_owned())
}

/// The track count as worded in the card subtitle ("Playlist • 23 songs");
/// 0 when the subtitle is missing or words nothing numeric.
fn library_playlist_count(renderer: &Value) -> u32 {
    let text = runs_text(renderer.get("subtitle")).replace(',', "");
    let Some(start) = text.find(|c: char| c.is_ascii_digit()) else {
        return 0;
    };
    text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// A carousel card from `musicTwoRowItemRenderer` (albums, artists,
/// playlists, videos, tracks).
fn parse_two_row_card(item: &Value) -> Option<MediaCard> {
    let renderer = item.get("musicTwoRowItemRenderer")?;
    let title = renderer
        .pointer("/title/runs/0/text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if title.is_empty() {
        return None;
    }
    let subtitle = runs_text(renderer.get("subtitle"));
    let (id, kind) = classify_navigation(
        renderer
            .get("navigationEndpoint")
            .or_else(|| renderer.pointer("/title/runs/0/navigationEndpoint")),
    )
    .or_else(|| {
        // Track cards expose their video id on the play overlay.
        renderer
            .pointer("/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
            .and_then(Value::as_str)
            .map(|id| (id.to_owned(), CardKind::Track))
    })?;
    // Video-backed cards (track/video kinds carry a video id) derive
    // their cover when the card words none; browse-backed cards keep
    // None (no canonical URL exists for a browse id).
    let thumbnail_url = renderer
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail)
        .or_else(|| {
            if matches!(kind, CardKind::Track | CardKind::Video) {
                video_art_url(&id)
            } else {
                None
            }
        });
    Some(MediaCard {
        id,
        kind,
        title,
        subtitle,
        thumbnail_url,
    })
}

/// A card from `musicResponsiveListItemRenderer` (mix shelves): only when
/// it navigates somewhere (browse id or video id); playable tracks without
/// a browse target still come through as tracks.
fn parse_responsive_card(item: &Value) -> Option<MediaCard> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let title = flex_text(renderer, 0);
    if title.is_empty() {
        return None;
    }
    let subtitle = flex_text(renderer, 1);
    let (id, kind) = classify_navigation(renderer.get("navigationEndpoint"))
        .or_else(|| {
            renderer
                .pointer("/playlistItemData/videoId")
                .and_then(Value::as_str)
                .map(|id| (id.to_owned(), CardKind::Track))
        })
        .or_else(|| {
            renderer
                .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
                .map(|id| (id.to_owned(), CardKind::Track))
        })?;
    // The same video-backed cover derivation the carousel cards take.
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail)
        .or_else(|| {
            if matches!(kind, CardKind::Track | CardKind::Video) {
                video_art_url(&id)
            } else {
                None
            }
        });
    Some(MediaCard {
        id,
        kind,
        title,
        subtitle,
        thumbnail_url,
    })
}

/// A playable track row from `musicResponsiveListItemRenderer` (songs,
/// videos, episodes share the shape; episode rows are flagged, videos
/// carry "views" wording in their subtitle runs).
fn parse_responsive_track(item: &Value) -> Option<Track> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let title = flex_text(renderer, 0);
    let video_id = renderer
        .pointer("/playlistItemData/videoId")
        .and_then(Value::as_str)
        .or_else(|| {
            renderer
                .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            renderer
                .pointer("/navigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            renderer
                .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            renderer
                .pointer("/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            // The menu's watch endpoints ("Start radio") as a last resort.
            find_all(renderer, "watchEndpoint")
                .into_iter()
                .find_map(|watch| watch.get("videoId").and_then(Value::as_str))
        })?
        .to_string();
    let duration_secs = duration_of(renderer);
    // Rows the API words no thumbnail for (a few songs ship none) still
    // carry the video id: the canonical /vi/ cover heals them, so the
    // row never stays a placeholder for a missing thumbnail alone.
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail)
        .or_else(|| video_art_url(&video_id));
    if title.is_empty() {
        return None;
    }
    // Podcast rows name themselves in any run text.
    let all_runs = all_runs_text(renderer);
    const EPISODE_WORDS: [&str; 3] = ["Episode", "Podcast", "Podcasts"];
    let is_episode = EPISODE_WORDS.iter().any(|word| all_runs.contains(word));
    // Episode rows word their line "Episode • date • show name"; the
    // show name is the line worth keeping as the author. Song rows whose
    // subtitle runs name no artist (the All layout words some of them
    // "Song • 3:48" only) take the artist from their own play button's
    // accessibility label instead.
    let author = if is_episode {
        podcast_line(renderer)
    } else {
        let from_runs = artist_line(renderer);
        if from_runs.is_empty() {
            overlay_artist_line(renderer).unwrap_or_default()
        } else {
            from_runs
        }
    };
    // The navigations the row's subtitle carries: the title click opens
    // the album page, the artist line click the artist page. Runs word
    // their page types, so the lookup is exact. The album run's display
    // text rides along as the row's album name (the playlist table's
    // ALBUM column); rows that word no album stay None on both.
    let subtitle_runs = flex_column_runs(renderer, 1);
    let artist_id = browse_id_of_run_type(
        subtitle_runs,
        &["MUSIC_PAGE_TYPE_ARTIST", "MUSIC_PAGE_TYPE_USER_CHANNEL"],
    );
    let album_run = find_run_of_page_type(subtitle_runs, &["MUSIC_PAGE_TYPE_ALBUM"]);
    let album_id = album_run
        .and_then(|run| run.pointer("/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let album = album_run
        .and_then(|run| run.get("text"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    Some(Track {
        video_id,
        title,
        author,
        duration_secs,
        thumbnail_url,
        is_music: true,
        is_episode,
        album_id,
        artist_id,
        album,
    })
}

/// The page-type pointer inside a run's browse navigation.
const RUN_PAGE_TYPE: &str = "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/\
     browseEndpointContextMusicConfig/pageType";

/// The first run in `runs` navigating to one of `page_types`, so a row
/// carries both the display text and the browse id its own line names.
/// None when no run navigates to one of the types.
fn find_run_of_page_type<'a>(runs: &'a [Value], page_types: &[&str]) -> Option<&'a Value> {
    runs.iter().find(|run| {
        let page_type = run
            .pointer(RUN_PAGE_TYPE)
            .and_then(Value::as_str)
            .unwrap_or_default();
        page_types.contains(&page_type)
    })
}

/// The browse id of the first run in `runs` navigating to one of
/// `page_types`, so a row carries the links its own lines name. None
/// when no run navigates to one of the types.
fn browse_id_of_run_type(runs: &[Value], page_types: &[&str]) -> Option<String> {
    find_run_of_page_type(runs, page_types)
        .and_then(|run| run.pointer("/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The duration: the fixed column first (playlist/album/search rows),
/// then a `m:ss` run in the subtitle columns ("Song • artist • 3:48"),
/// including durations glued into a longer run ("Song • 3:48" as one
/// run). The title column never counts: a song name with a time in it is
/// not a duration. Rows carrying no duration at all yield 0 (the row
/// renders none); plain numbers (years, counts) are never mistaken for
/// durations.
fn duration_of(renderer: &Value) -> u64 {
    let fixed = renderer
        .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
        .map(text_of)
        .unwrap_or_default();
    if let Some(secs) = parse_duration(fixed.trim()) {
        return secs;
    }
    let Some(columns) = renderer.get("flexColumns").and_then(Value::as_array) else {
        return 0;
    };
    for (index, flex) in columns.iter().enumerate() {
        // The title column is skipped: its text is the song's name, and
        // names may contain anything.
        if index == 0 {
            continue;
        }
        let column = flex.pointer("/musicResponsiveListItemFlexColumnRenderer/text");
        if let Some(text) = column
            .and_then(|t| t.get("simpleText"))
            .and_then(Value::as_str)
            && let Some(secs) = parse_duration(text)
        {
            return secs;
        }
        let Some(runs) = column.and_then(|t| t.get("runs")).and_then(Value::as_array) else {
            continue;
        };
        for run in runs {
            if let Some(text) = run.get("text").and_then(Value::as_str)
                && let Some(secs) = parse_duration(text).or_else(|| duration_tail(text))
            {
                return secs;
            }
        }
    }
    0
}

/// A duration embedded in a longer run (" • 3:48" glued onto the kind
/// word or the artist): the last separator segment that parses as a
/// time. Bullet-separated segments keep years and view counts away (they
/// carry no colon).
fn duration_tail(text: &str) -> Option<u64> {
    text.split(['\u{2022}', '|'])
        .rev()
        .map(str::trim)
        .find_map(parse_duration)
}

/// Every run text in the row, joined (for kind words like "Episode").
fn all_runs_text(renderer: &Value) -> String {
    let mut text = String::new();
    if let Some(columns) = renderer.get("flexColumns").and_then(Value::as_array) {
        for column in columns {
            let column = column.pointer("/musicResponsiveListItemFlexColumnRenderer/text");
            if let Some(simple) = column
                .and_then(|t| t.get("simpleText"))
                .and_then(Value::as_str)
            {
                text.push_str(simple);
                text.push(' ');
            }
            if let Some(runs) = column.and_then(|t| t.get("runs")).and_then(Value::as_array) {
                for run in runs {
                    if let Some(part) = run.get("text").and_then(Value::as_str) {
                        text.push_str(part);
                        text.push(' ');
                    }
                }
            }
        }
    }
    text
}

/// Classifies a navigation endpoint into (id, kind) by its page type.
fn classify_navigation(endpoint: Option<&Value>) -> Option<(String, CardKind)> {
    let endpoint = endpoint?;
    let browse = endpoint
        .pointer("/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let page_type = endpoint
        .pointer("/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let kind = match page_type {
        "MUSIC_PAGE_TYPE_ALBUM" => CardKind::Album,
        "MUSIC_PAGE_TYPE_ARTIST" => CardKind::Artist,
        "MUSIC_PAGE_TYPE_PLAYLIST" => CardKind::Playlist,
        _ => {
            // A bare VL-prefixed browse id is a playlist; MPREb is an album
            // release; UC is an artist channel.
            if browse.starts_with("VL") || browse.starts_with("PL") || browse.starts_with("RD") {
                CardKind::Playlist
            } else if browse.starts_with("MPREb") || browse.starts_with("OLAK5uy") {
                CardKind::Album
            } else if browse.starts_with("UC") {
                CardKind::Artist
            } else {
                return None;
            }
        }
    };
    let id = browse.strip_prefix("VL").unwrap_or(browse).to_string();
    Some((id, kind))
}

/// Joins the text of flex column `index` (runs or `simpleText`).
fn flex_text(renderer: &Value, index: usize) -> String {
    renderer
        .pointer(&format!(
            "/flexColumns/{index}/musicResponsiveListItemFlexColumnRenderer/text"
        ))
        .map(text_of)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// The runs of flex column `index` (empty slice when the shape is
/// absent).
fn flex_column_runs(renderer: &Value, index: usize) -> &[Value] {
    const NO_RUNS: [Value; 0] = [];
    renderer
        .pointer(&format!(
            "/flexColumns/{index}/musicResponsiveListItemFlexColumnRenderer/text/runs"
        ))
        .and_then(Value::as_array)
        .map(|runs| runs.as_slice())
        .unwrap_or(NO_RUNS.as_slice())
}

/// The joined run texts of a Music `text` node, or its `simpleText`
/// when the shape spells the column that way.
fn text_of(text: &Value) -> String {
    if let Some(runs) = text.get("runs").and_then(Value::as_array) {
        let mut joined = String::new();
        for run in runs {
            if let Some(part) = run.get("text").and_then(Value::as_str) {
                joined.push_str(part);
            }
        }
        if !joined.is_empty() {
            return joined;
        }
    }
    text.get("simpleText")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The artist display line of a row: the navigate-bearing artist /
/// user-channel runs joined, else the plain text with the row's kind
/// words, counts and years dropped. Covers every real run shape: song
/// rows ("Song • artist • album" with navigations), video rows
/// ("artist • views"), and plain-text rows.
fn artist_line(renderer: &Value) -> String {
    let runs = flex_column_runs(renderer, 1);
    artist_from_runs(runs).unwrap_or_else(|| plain_artist_from_runs(runs).unwrap_or_default())
}

/// The artist a row's own play button names: the thumbnail overlay's
/// accessibility label spells "Play {title} - {artist}" on playable rows,
/// including the All layout's top song rows whose subtitle runs carry
/// only "Song • 3:48". The last " - " segment is the artist - song
/// titles carry dashes more often than artist names do.
fn overlay_artist_line(renderer: &Value) -> Option<String> {
    for spelling in ["overlay", "thumbnailOverlay"] {
        let label = renderer
            .pointer(&format!(
                "/{spelling}/musicItemThumbnailOverlayRenderer/content/\
                 musicPlayButtonRenderer/accessibilityPlayData/accessibilityData/label"
            ))
            .and_then(Value::as_str);
        if let Some(label) = label
            && let Some(rest) = label.strip_prefix("Play ")
            && let Some((_, artist)) = rest.rsplit_once(" - ")
        {
            let artist = artist.trim();
            if !artist.is_empty() {
                return Some(artist.to_owned());
            }
        }
    }
    None
}

/// The navigate-bearing artist / user-channel run texts of a column,
/// joined for display.
fn artist_from_runs(runs: &[Value]) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for run in runs {
        let page_type = run
            .pointer(
                "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/\
                 browseEndpointContextMusicConfig/pageType",
            )
            .and_then(Value::as_str);
        if matches!(
            page_type,
            Some("MUSIC_PAGE_TYPE_ARTIST") | Some("MUSIC_PAGE_TYPE_USER_CHANNEL")
        ) && let Some(text) = run.get("text").and_then(Value::as_str)
        {
            let name = text.trim();
            if !name.is_empty() {
                names.push(name.to_owned());
            }
        }
    }
    (!names.is_empty()).then(|| names.join(", "))
}

/// The podcast line of an episode row: the show-name run (navigating to
/// the podcast show page) joined, else the subtitle's last segment
/// ("Episode • Apr 9, 2025 • One Song Podcast" -> "One Song Podcast").
fn podcast_line(renderer: &Value) -> String {
    let runs = flex_column_runs(renderer, 1);
    let mut shows: Vec<String> = Vec::new();
    for run in runs {
        let page_type = run
            .pointer(
                "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/\
                 browseEndpointContextMusicConfig/pageType",
            )
            .and_then(Value::as_str);
        if matches!(
            page_type,
            Some("MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE") | Some("MUSIC_PAGE_TYPE_PODCAST_SHOW")
        ) && let Some(text) = run.get("text").and_then(Value::as_str)
        {
            let name = text.trim();
            if !name.is_empty() {
                shows.push(name.to_owned());
            }
        }
    }
    if !shows.is_empty() {
        return shows.join(", ");
    }
    let joined: String = runs
        .iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .collect();
    joined
        .split(['\u{2022}', '|'])
        .rev()
        .map(str::trim)
        .find(|part| !part.is_empty() && !matches!(*part, "Episode" | "Podcast"))
        .unwrap_or_default()
        .to_owned()
}

/// Plain-text fallback for artist lines: split on the separators, drop
/// the row's kind words, counts, durations and years, keep the first
/// segment left (the artist).
fn plain_artist_from_runs(runs: &[Value]) -> Option<String> {
    let joined: String = runs
        .iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .collect();
    joined
        .split(['\u{2022}', '|'])
        .map(str::trim)
        .find(|part| !part.is_empty() && is_artist_part(part))
        .map(str::to_owned)
}

/// Whether a trimmed separator segment looks like an artist name rather
/// than the row's kind word, a view/subscriber/count line, a duration
/// or a year.
fn is_artist_part(part: &str) -> bool {
    if matches!(
        part,
        "Song"
            | "Video"
            | "Album"
            | "Single"
            | "EP"
            | "Playlist"
            | "Artist"
            | "Episode"
            | "Podcast"
            | "Featured playlists"
    ) {
        return false;
    }
    let lower = part.to_ascii_lowercase();
    for suffix in [
        "views",
        "view",
        "subscribers",
        "subscriber",
        "songs",
        "song",
        "items",
        "plays",
        "listeners",
    ] {
        if lower.ends_with(suffix) {
            return false;
        }
    }
    if parse_duration(part).is_some() {
        return false;
    }
    !(part.len() == 4 && part.chars().all(|c| c.is_ascii_digit()))
}

/// Joins a `runs` object's texts with spaces between segments.
fn runs_text(node: Option<&Value>) -> String {
    let Some(runs) = node
        .and_then(Value::as_object)
        .and_then(|o| o.get("runs"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let mut text = String::new();
    for run in runs {
        if let Some(part) = run.get("text").and_then(Value::as_str) {
            text.push_str(part);
        }
    }
    text.trim().to_string()
}

/// The first `renderer` of `name` found anywhere in the tree.
fn first<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    find_all(node, name).into_iter().next()
}

/// Depth-first collection of every object under key `name`.
fn find_all<'a>(node: &'a Value, name: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    walk(node, name, &mut found);
    found
}

fn walk<'a>(node: &'a Value, name: &str, found: &mut Vec<&'a Value>) {
    match node {
        Value::Object(map) => {
            for (key, value) in map {
                if key == name {
                    found.push(value);
                }
                walk(value, name, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, name, found);
            }
        }
        _ => {}
    }
}

/// The best thumbnail URL: smallest at least 226px wide, else the
/// largest. Entries without a usable url are skipped rather than fatal:
/// one malformed rung must not cost the row its artwork.
fn pick_thumbnail(thumbnail: &Value) -> Option<String> {
    let thumbs = thumbnail.get("thumbnails")?.as_array()?;
    let mut best: Option<(u64, String)> = None;
    for thumb in thumbs {
        let Some(url) = thumb.get("url").and_then(Value::as_str) else {
            continue;
        };
        let width = thumb.get("width").and_then(Value::as_u64).unwrap_or(0);
        if width >= 226 {
            return Some(url.to_string());
        }
        if best.is_none() || width > best.as_ref().map_or(0, |(w, _)| *w) {
            best = Some((width, url.to_string()));
        }
    }
    best.map(|(_, url)| url)
}

/// The canonical cover URL for a video-backed row the API worded no
/// thumbnail for: the image CDN serves `/vi/{id}/...` for every public
/// video, so the id alone heals the row (the fetch ladder falls through
/// further variants when one answer is missing). This was the missing-
/// artwork root cause: such rows carried `None` and never fetched at
/// all.
fn video_art_url(video_id: &str) -> Option<String> {
    (!video_id.is_empty()).then(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"))
}

/// "3:45" / "1:02:30" -> seconds. At least one colon is required, so
/// plain numbers (years, view counts, counts) never parse as durations.
fn parse_duration(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let nums: Option<Vec<u64>> = parts.iter().map(|p| p.trim().parse().ok()).collect();
    match nums?.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library-playlists-shaped response: the signed-in grid with two
    /// playlist cards (one VL browse id, one bare PL), the "New playlist"
    /// button card, a track card, and a playlist card without a title.
    /// Matches what FEmusic_liked_playlists returns signed in.
    fn library_fixture() -> Value {
        serde_json::json!({
            "contents": [{
                "gridRenderer": { "items": [
                    {
                        "musicTwoRowItemRenderer": {
                            "title": { "runs": [{ "text": "Road trips" }] },
                            "subtitle": { "runs": [{ "text": "Playlist \u{2022} 23 songs" }] },
                            "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLabc123" } },
                            "thumbnailRenderer": {
                                "musicThumbnailRenderer": {
                                    "thumbnail": { "thumbnails": [
                                        { "url": "https://i.ytimg.com/vi/abc/xs60.jpg", "width": 60, "height": 60 },
                                        { "url": "https://i.ytimg.com/vi/abc/xl544.jpg", "width": 544, "height": 544 }
                                    ] }
                                }
                            }
                        }
                    },
                    {
                        "musicTwoRowItemRenderer": {
                            "title": { "runs": [{ "text": "Big list" }] },
                            "subtitle": { "runs": [{ "text": "1,024 songs" }] },
                            "navigationEndpoint": { "browseEndpoint": { "browseId": "PLbig456" } }
                        }
                    },
                    {
                        "musicTwoRowItemRenderer": {
                            "title": { "runs": [{ "text": "New playlist" }] },
                            "navigationEndpoint": { "browseEndpoint": { "browseId": "FEmusic_create" } }
                        }
                    },
                    {
                        "musicTwoRowItemRenderer": {
                            "title": { "runs": [{ "text": "Some song" }] },
                            "thumbnailOverlay": {
                                "musicItemThumbnailOverlayRenderer": {
                                    "content": {
                                        "musicPlayButtonRenderer": {
                                            "playNavigationEndpoint": {
                                                "watchEndpoint": { "videoId": "dQw4w9WgXcQ" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    {
                        "musicTwoRowItemRenderer": {
                            "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLnoname" } }
                        }
                    }
                ] }
            }]
        })
    }

    #[test]
    fn library_playlists_parse_from_playlist_rows() {
        let out = parse_library_playlists(&library_fixture());
        assert_eq!(out.len(), 2, "button, song and titleless cards are skipped");
        assert_eq!(out[0].id, "PLabc123", "VL prefix stripped");
        assert_eq!(out[0].title, "Road trips");
        assert_eq!(out[0].count, 23);
        assert_eq!(
            out[0].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/abc/xl544.jpg"),
            "the card cover rides along"
        );
        assert_eq!(out[1].id, "PLbig456");
        assert_eq!(out[1].count, 1024, "thousands separators tolerated");
        assert_eq!(out[1].thumbnail_url, None, "cover-less cards stay None");
    }

    #[test]
    fn library_playlists_tolerate_missing_count_and_shapes() {
        let signed_out = serde_json::json!({ "contents": [] });
        assert!(
            parse_library_playlists(&signed_out).is_empty(),
            "signed out: no rows"
        );
        let no_subtitle = serde_json::json!({
            "x": [{ "musicTwoRowItemRenderer": {
                "title": { "runs": [{ "text": "No count" }] },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLnoCount" } }
            } }]
        });
        let out = parse_library_playlists(&no_subtitle);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].count, 0, "missing subtitle means zero");
        let rd = serde_json::json!({
            "x": [{ "musicTwoRowItemRenderer": {
                "title": { "runs": [{ "text": "Mix" }] },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "RDAMVMsome" } }
            } }]
        });
        assert_eq!(parse_library_playlists(&rd)[0].id, "RDAMVMsome");
        let junk = serde_json::json!({ "x": [{
            "musicTwoRowItemRenderer": {
                "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREbAlbum" } }
            }
        }] });
        assert!(
            parse_library_playlists(&junk).is_empty(),
            "albums are not playlists"
        );
    }

    /// The best-result card's subtitle run names the artist page its
    /// artist line opens; cards without the run stay None.
    #[test]
    fn best_result_parses_the_subtitle_artist_run() {
        let card = serde_json::json!({
            "musicCardShelfRenderer": {
                "title": { "runs": [{ "text": "One More Time" }] },
                "subtitle": { "runs": [
                    { "text": "Song" },
                    { "text": " • " },
                    { "text": "Daft Punk",
                      "navigationEndpoint": { "browseEndpoint": {
                          "browseId": "UCdaftpunk",
                          "browseEndpointContextSupportedConfigs": {
                              "browseEndpointContextMusicConfig": {
                                  "pageType": "MUSIC_PAGE_TYPE_ARTIST" } } } } },
                    { "text": " • 2001" }
                ] },
                "navigationEndpoint": { "watchEndpoint": { "videoId": "abc123def45" } }
            }
        });
        let best = parse_best_result(&card.get("musicCardShelfRenderer").unwrap())
            .expect("song card parses");
        assert_eq!(best.artist_browse_id.as_deref(), Some("UCdaftpunk"));
        let bare = serde_json::json!({
            "title": { "runs": [{ "text": "One More Time" }] },
            "subtitle": { "runs": [{ "text": "Song • 2001" }] },
            "navigationEndpoint": { "watchEndpoint": { "videoId": "abc123def45" } }
        });
        let best = parse_best_result(&bare).expect("bare song card parses");
        assert_eq!(best.artist_browse_id, None, "no artist run, no link");
    }

    /// The playlist-row album run's display text rides along as the
    /// row's album name (the table's ALBUM column); rows worded no
    /// album stay None.
    #[test]
    fn responsive_track_parses_the_album_name_and_id() {
        let item = serde_json::json!({
            "musicResponsiveListItemRenderer": {
                "flexColumns": [
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": {
                        "runs": [{ "text": "Digital Love" }] } } },
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [
                        { "text": "Daft Punk",
                          "navigationEndpoint": { "browseEndpoint": {
                              "browseId": "UCdaftpunk",
                              "browseEndpointContextSupportedConfigs": {
                                  "browseEndpointContextMusicConfig": {
                                      "pageType": "MUSIC_PAGE_TYPE_ARTIST" } } } } },
                        { "text": " • " },
                        { "text": "Discovery",
                          "navigationEndpoint": { "browseEndpoint": {
                              "browseId": "MPREbdiscovery",
                              "browseEndpointContextSupportedConfigs": {
                                  "browseEndpointContextMusicConfig": {
                                      "pageType": "MUSIC_PAGE_TYPE_ALBUM" } } } } }
                    ] } } }
                ],
                "playlistItemData": { "videoId": "abc123def45" }
            }
        });
        let track = parse_responsive_track(&item).expect("row parses");
        assert_eq!(track.album.as_deref(), Some("Discovery"));
        assert_eq!(track.album_id.as_deref(), Some("MPREbdiscovery"));
        let bare = serde_json::json!({
            "musicResponsiveListItemRenderer": {
                "flexColumns": [
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": {
                        "runs": [{ "text": "Digital Love" }] } } },
                    { "musicResponsiveListItemFlexColumnRenderer": { "text": {
                        "runs": [{ "text": "Daft Punk" }] } } }
                ],
                "playlistItemData": { "videoId": "abc123def45" }
            }
        });
        let track = parse_responsive_track(&bare).expect("bare row parses");
        assert_eq!(track.album, None, "no album run, blank cell");
        assert_eq!(track.album_id, None);
    }

    /// The description shelf lands on the page when the release ships
    /// one, and stays None when it does not.
    #[test]
    fn collection_pages_parse_the_description_shelf() {
        let with = serde_json::json!({
            "musicResponsiveHeaderRenderer": {
                "title": { "runs": [{ "text": "Discovery" }] },
                "subtitle": { "runs": [{ "text": "Album" }] }
            },
            "musicDescriptionShelfRenderer": {
                "description": { "runs": [{ "text": "Discovery is the second album." }] }
            }
        });
        let page = parse_playlist_page("PLabc", &with);
        assert_eq!(
            page.description.as_deref(),
            Some("Discovery is the second album.")
        );
        let bare = serde_json::json!({
            "musicResponsiveHeaderRenderer": {
                "title": { "runs": [{ "text": "Discovery" }] }
            }
        });
        let page = parse_playlist_page("PLabc", &bare);
        assert_eq!(page.description, None, "no shelf, no description");
    }

    #[test]
    fn session_headers_land_on_api_requests() {
        let client = reqwest::Client::new();
        let base = client.post("https://music.youtube.com/youtubei/v1/browse");
        let session = Session::new("SID=abc; SAPISID=def123");
        let req = apply_session_headers(base, Some(&session), 1_730_000_000)
            .build()
            .expect("request builds");
        assert_eq!(
            req.headers()
                .get(reqwest::header::COOKIE)
                .and_then(|v| v.to_str().ok()),
            Some("SID=abc; SAPISID=def123"),
            "the raw header rides as Cookie"
        );
        assert_eq!(
            req.headers()
                .get(reqwest::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok()),
            Some("SAPISIDHASH 1730000000_d5949aa27b32582b482bccd86b7076667f9fb6fe"),
            "the SAPISIDHASH authorization is derived from the session"
        );
        assert_eq!(
            req.headers()
                .get("X-Goog-AuthUser")
                .and_then(|v| v.to_str().ok()),
            Some("0"),
            "authenticated calls name the auth user"
        );
    }

    #[test]
    fn signed_out_requests_carry_no_session_headers() {
        let client = reqwest::Client::new();
        let req = apply_session_headers(client.post("https://x"), None, 1)
            .build()
            .expect("request builds");
        assert!(req.headers().get(reqwest::header::COOKIE).is_none());
        assert!(req.headers().get(reqwest::header::AUTHORIZATION).is_none());
        assert!(req.headers().get("X-Goog-AuthUser").is_none());
        // Header without SAPISID: Cookie still rides, Authorization does not.
        let session = Session::new("PREF=1");
        let req = apply_session_headers(client.post("https://x"), Some(&session), 1)
            .build()
            .expect("request builds");
        assert!(req.headers().get(reqwest::header::COOKIE).is_some());
        assert!(req.headers().get(reqwest::header::AUTHORIZATION).is_none());
        assert_eq!(
            req.headers()
                .get("X-Goog-AuthUser")
                .and_then(|v| v.to_str().ok()),
            Some("0"),
            "the auth user rides even without SAPISIDHASH"
        );
    }

    /// Authenticated bodies lose the anonymous visitorData; anonymous
    /// bodies keep it.
    #[test]
    fn authenticated_post_strips_visitor_data() {
        let cfg = PageConfig {
            visitor_data: Some("CgtvNmhJSk5Qcw==".to_owned()),
            client_version: "1.20260101.01.00".to_owned(),
            from_page: true,
            fetched_at: Instant::now(),
        };
        let mut body =
            serde_json::json!({ "context": context(&cfg), "browseId": "FEmusic_playlists" });
        strip_visitor_data(&mut body);
        assert!(
            body.pointer("/context/client/visitorData").is_none(),
            "the anonymous visitor id must not ride an authenticated body"
        );
        assert_eq!(
            body.pointer("/context/client/clientName"),
            Some(&Value::String("WEB_REMIX".to_owned()))
        );
        let anon = context(&cfg);
        assert_eq!(
            anon.pointer("/client/visitorData").and_then(Value::as_str),
            Some("CgtvNmhJSk5Qcw==")
        );
    }

    #[test]
    fn search_fixture_parses_categorized_results() {
        let raw = include_bytes!("../tests/fixtures/innertube_search.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_search_page("test", &json);
        assert!(page.songs.len() >= 2, "fixture holds two track rows");
        let first = &page.songs[0];
        assert_eq!(first.video_id.len(), 11, "a real video id");
        assert!(!first.title.is_empty());
        assert!(
            first
                .thumbnail_url
                .as_deref()
                .is_some_and(|u| u.starts_with("http")),
            "cover url parsed"
        );
        assert!(first.is_music);
        assert!(!first.is_episode, "song rows are not episodes");
    }

    #[test]
    fn home_fixture_parses_shelves_of_cards() {
        let raw = include_bytes!("../tests/fixtures/innertube_home.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let shelves = parse_carousels(&json);
        assert!(!shelves.is_empty(), "a carousel shelf parsed");
        let shelf = &shelves[0];
        assert!(!shelf.title.is_empty());
        assert!(shelf.items.len() >= 2);
        assert!(
            shelf
                .items
                .iter()
                .any(|card| card.kind == CardKind::Track && !card.id.is_empty())
        );
        assert!(
            shelf
                .items
                .iter()
                .any(|card| card.kind == CardKind::Album && card.id.starts_with("MPREb"))
        );
    }

    /// The recorded real All-layout response for "daft punk" (a
    /// best-result card shelf carrying the top songs, then flat item
    /// sections): pins the row classification, the best-result card and
    /// the metadata lines.
    #[test]
    fn search_all_fixture_parses_flat_sections() {
        let raw = include_bytes!("../tests/fixtures/innertube_search_all.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_search_page("daft punk", &json);
        let best = page.best_result.as_ref().expect("a best-result card");
        assert_eq!(best.kind, BestResultKind::Artist);
        assert_eq!(best.title, "Daft Punk");
        assert!(best.id.starts_with("UC"));
        assert!(best.subtitle.contains("monthly audience"));

        assert!(page.songs.len() >= 5, "songs: {}", page.songs.len());
        for song in &page.songs {
            assert!(!song.author.is_empty(), "song author: {}", song.title);
            assert_ne!(song.author, "Song", "kind word leaked: {}", song.title);
            assert_eq!(song.video_id.len(), 11);
        }
        // The best-result card's own top songs ride the card shelf's
        // contents (not the flat sections) and lead the songs list; the
        // flat sections' rows follow.
        assert_eq!(
            page.songs[0].title, "Derezzed (Remixed by The Glitch Mob)",
            "card-shelf rows route into songs"
        );
        // The card's song rows word their subtitle "Song • 3:48" with no
        // artist run at all: the artist comes from the row's play button
        // accessibility label. Every song row in this fixture names an
        // artist now.
        let derezzed = &page.songs[0];
        assert_eq!(derezzed.author, "Daft Punk", "overlay artist recovered");
        assert_eq!(derezzed.duration_secs, 263, "the run duration");
        // The later song rows carry no duration text anywhere; they parse
        // as 0 and the row renders no duration, never "0:00".
        let undated = page.songs.iter().filter(|s| s.duration_secs == 0);
        assert!(undated.count() >= 3, "duration-less rows stay 0");
        // Episode rows keep flowing through (flagged, hidden behind the
        // podcasts toggle) with the show name as their author line.
        let episode = page
            .songs
            .iter()
            .find(|song| song.video_id == "sgeykEelDOc")
            .expect("the episode row of the fixture");
        assert!(episode.is_episode);
        assert_eq!(episode.author, "One Song Podcast - Full Episodes");

        assert!(page.artists.len() >= 3, "artists: {}", page.artists.len());
        for artist in &page.artists {
            assert!(artist.browse_id.starts_with("UC"), "{}", artist.name);
            assert!(!artist.name.is_empty());
        }
        assert!(
            page.artists.iter().any(|artist| artist
                .subscriber_count
                .as_deref()
                .is_some_and(|s| s.contains("monthly audience"))),
            "the audience stat line is kept"
        );

        assert!(page.albums.len() >= 3, "albums: {}", page.albums.len());
        for album in &page.albums {
            assert!(album.browse_id.starts_with("MPREb"), "{}", album.title);
            assert!(!album.artist.is_empty(), "{}", album.title);
        }
        let ram = page
            .albums
            .iter()
            .find(|album| album.title == "Random Access Memories")
            .expect("RAM in the fixture");
        assert_eq!(ram.year.as_deref(), Some("2013"));
        assert!(
            ram.playlist_id
                .as_deref()
                .is_some_and(|id| id.starts_with("OLAK5uy")),
            "the playable album playlist id"
        );

        assert!(
            page.playlists.len() >= 5,
            "playlists: {}",
            page.playlists.len()
        );
        for playlist in &page.playlists {
            assert!(
                playlist.id.starts_with("PL") || playlist.id.starts_with("RD"),
                "{}",
                playlist.id
            );
            assert!(
                !playlist.author.is_empty(),
                "playlist author: {}",
                playlist.title
            );
        }
        let presenting = page
            .playlists
            .iter()
            .find(|pl| pl.title == "Presenting Daft Punk")
            .expect("the curated playlist");
        assert_eq!(presenting.author, "YouTube Music");
        assert_eq!(presenting.count, 35);

        assert!(page.videos.len() >= 3, "videos: {}", page.videos.len());

        // Rows the app doesn't render from search stay out of the typed
        // sections.
        assert!(
            page.artists
                .iter()
                .all(|artist| !artist.name.contains("lover")),
            "user profiles are not artists"
        );
        assert!(
            page.playlists
                .iter()
                .all(|pl| pl.title != "Humo sobre el Rock"),
            "podcast shows are not playlists"
        );
    }

    /// The recorded real Songs-filter response for "daft punk": one
    /// titled shelf, durations inline in the subtitle runs.
    #[test]
    fn search_songs_fixture_parses_filter_shelf() {
        let raw = include_bytes!("../tests/fixtures/innertube_search_songs.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_search_page("daft punk", &json);
        assert!(
            page.best_result.is_none(),
            "filtered responses have no card"
        );
        assert!(page.artists.is_empty());
        assert!(page.albums.is_empty());
        assert!(page.playlists.is_empty());
        assert_eq!(page.songs.len(), 20, "the full Songs shelf");
        for song in &page.songs {
            assert!(song.duration_secs > 0, "duration: {}", song.title);
            assert!(!song.author.is_empty(), "author: {}", song.title);
            assert!(!song.is_episode);
        }
        let crush = &page.songs[0];
        assert_eq!(crush.title, "Instant Crush (feat. Julian Casablancas)");
        assert!(
            crush.author.contains("Daft Punk") && crush.author.contains("Julian Casablancas"),
            "both artists parsed: {}",
            crush.author
        );
    }

    /// The artist line parses from every real run shape: navigate-bearing
    /// runs (song and video rows), plain runs (collection rows), and
    /// multi-artist rows; kind words, counts and years never leak in.
    #[test]
    fn artist_line_covers_every_run_shape() {
        let artist_run = |text: &str| {
            serde_json::json!({
                "text": text,
                "navigationEndpoint": { "browseEndpoint": {
                    "browseId": "UC123",
                    "browseEndpointContextSupportedConfigs": {
                        "browseEndpointContextMusicConfig": {
                            "pageType": "MUSIC_PAGE_TYPE_ARTIST"
                        }
                    }
                }}
            })
        };
        let plain_run = |text: &str| serde_json::json!({ "text": text });
        let renderer = |runs: Vec<Value>| {
            serde_json::json!({ "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": {
                    "runs": [{ "text": "Title" }] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": runs } } }
            ] })
        };
        // Song row: "Song • Daft Punk<artist> • Discovery<album>".
        let song = renderer(vec![
            plain_run("Song"),
            plain_run(" \u{2022} "),
            artist_run("Daft Punk"),
            plain_run(" \u{2022} "),
            serde_json::json!({ "text": "Discovery", "navigationEndpoint": {
                "browseEndpoint": { "browseId": "MPREb1", "browseEndpointContextSupportedConfigs": {
                    "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ALBUM" } } } } }),
        ]);
        assert_eq!(artist_line(&song), "Daft Punk", "nav runs win");
        // Plain runs: "Song • Daft Punk • Discovery" (no navigations).
        let plain = renderer(vec![
            plain_run("Song"),
            plain_run(" \u{2022} "),
            plain_run("Daft Punk"),
            plain_run(" \u{2022} "),
            plain_run("Discovery"),
        ]);
        assert_eq!(artist_line(&plain), "Daft Punk", "kind word dropped");
        // Video row: "Daft Punk<artist> • 65M views".
        let video = renderer(vec![
            artist_run("Daft Punk"),
            plain_run(" \u{2022} "),
            plain_run("65M views"),
        ]);
        assert_eq!(artist_line(&video), "Daft Punk", "views line dropped");
        // Multi-artist: two artist runs.
        let multi = renderer(vec![
            artist_run("Daft Punk"),
            plain_run(" & "),
            artist_run("Julian Casablancas"),
        ]);
        assert_eq!(artist_line(&multi), "Daft Punk, Julian Casablancas");
        // Year-only trailing run never becomes the artist.
        let album = renderer(vec![
            plain_run("Album"),
            plain_run(" \u{2022} "),
            plain_run("Daft Punk"),
            plain_run(" \u{2022} "),
            plain_run("2013"),
        ]);
        assert_eq!(artist_line(&album), "Daft Punk", "year dropped");
        // A user channel run also counts as the artist line.
        let channel = serde_json::json!({
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "T" }] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{
                    "text": "Some Channel",
                    "navigationEndpoint": { "browseEndpoint": { "browseId": "UC9",
                        "browseEndpointContextSupportedConfigs": {
                            "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_USER_CHANNEL" } } } }
                }] } } }
            ]
        });
        assert_eq!(artist_line(&channel), "Some Channel");
    }

    /// Durations require a colon: plain numbers (years, counts) never
    /// parse; the count wordings do.
    #[test]
    fn duration_and_count_shapes() {
        assert_eq!(parse_duration("3:48"), Some(228));
        assert_eq!(parse_duration("1:02:30"), Some(3750));
        assert_eq!(parse_duration("2001"), None, "a year is not a duration");
        assert_eq!(parse_duration("65M views"), None);
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("57M plays"), None);
        assert_eq!(parse_count("1,024 songs"), Some(1024));
        assert_eq!(parse_count("50 items"), Some(50));
        assert_eq!(parse_count("12 tracks"), Some(12));
        assert_eq!(parse_count("248 views"), None, "views are not a count");
        assert_eq!(parse_count("Playlist"), None);
    }

    /// The recorded album-page shape: the hero names the artist with a
    /// channel link and the year; the numbered shelf parses with
    /// durations and the artist navigation on every row.
    #[test]
    fn album_fixture_parses_hero_and_tracks() {
        let raw = include_bytes!("../tests/fixtures/innertube_album.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_album_page("MPREb_discovery", &json);
        assert_eq!(page.id, "MPREb_discovery");
        assert_eq!(page.title, "Discovery");
        assert_eq!(page.artist, "Daft Punk", "the artist run's text");
        assert_eq!(page.artist_browse_id.as_deref(), Some("UCdaftpunk"));
        assert_eq!(page.year.as_deref(), Some("2001"));
        assert!(page.subtitle.contains("Album"), "{}", page.subtitle);
        assert_eq!(page.second_subtitle, "3 songs, 12 minutes");
        assert!(
            page.thumbnail_url
                .as_deref()
                .is_some_and(|u| u.ends_with("album544.jpg"))
        );
        assert_eq!(page.tracks.len(), 3);
        for track in &page.tracks {
            assert_eq!(track.video_id.len(), 11);
            assert_eq!(track.artist_id.as_deref(), Some("UCdaftpunk"));
            assert!(track.duration_secs > 0, "{}", track.title);
        }
        assert_eq!(page.tracks[0].title, "One More Time");
        assert_eq!(page.tracks[0].duration_secs, 320);
    }

    /// The recorded artist page: subscriber count and monthly audience
    /// both parse, the songs shelf fills top tracks and the Videos shelf
    /// stays out of them, and the Albums / Singles carousels land as
    /// shelves.
    #[test]
    fn artist_fixture_parses_header_and_shelves() {
        let raw = include_bytes!("../tests/fixtures/innertube_artist.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_artist("UCdaftpunk", &json);
        assert_eq!(page.name, "Daft Punk");
        assert_eq!(page.subscriber_count.as_deref(), Some("5.83M"));
        assert_eq!(
            page.monthly_listeners.as_deref(),
            Some("31.9M monthly audience")
        );
        assert!(
            page.thumbnail_url
                .as_deref()
                .is_some_and(|u| u.ends_with("artist544.jpg"))
        );
        assert_eq!(page.top_tracks.len(), 2, "the Videos shelf stays out");
        assert_eq!(
            page.top_tracks[0].title,
            "Get Lucky (feat. Pharrell Williams)"
        );
        assert_eq!(page.top_tracks[0].duration_secs, 369);
        assert_eq!(page.top_tracks[0].artist_id.as_deref(), Some("UCdaftpunk"));
        let titles: Vec<&str> = page.shelves.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["Albums", "Singles"], "{titles:?}");
        assert!(
            page.shelves[0]
                .items
                .iter()
                .any(|card| card.kind == CardKind::Album && card.id == "MPREb_discovery")
        );
        assert_eq!(
            page.about.as_deref(),
            Some("Daft Punk were a French electronic music duo formed in 1993.")
        );
    }

    /// The recorded playlist page: the owner line carries the channel
    /// navigation and the track rows carry both the artist and the album
    /// links (the row click split rides them).
    #[test]
    fn playlist_fixture_parses_owner_and_links() {
        let raw = include_bytes!("../tests/fixtures/innertube_playlist.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let page = parse_playlist_page("PLdrive01", &json);
        assert_eq!(page.id, "PLdrive01");
        assert_eq!(page.title, "Evening drive");
        assert_eq!(page.author, "PixelAsh6");
        assert_eq!(page.author_browse_id.as_deref(), Some("UCowner"));
        assert_eq!(page.second_subtitle, "2 songs, 8 minutes");
        assert_eq!(page.tracks.len(), 2);
        let love = &page.tracks[0];
        assert_eq!(love.title, "Digital Love");
        assert_eq!(love.duration_secs, 298);
        assert_eq!(love.artist_id.as_deref(), Some("UCdaftpunk"));
        assert_eq!(love.album_id.as_deref(), Some("MPREb_discovery"));
    }

    /// The explore page's navigation buttons: titles ride two spellings,
    /// a button without params is dropped, a duplicate params row dedupes.
    #[test]
    fn moods_fixture_parses_navigation_buttons() {
        let raw = include_bytes!("../tests/fixtures/innertube_moods.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let moods = parse_moods(&json);
        assert_eq!(moods.len(), 3, "{:?}", moods.iter().map(|m| &m.title));
        assert_eq!(moods[0].title, "Chill");
        assert_eq!(moods[0].params, "AAgBAxgBEgChillParams");
        assert_eq!(moods[1].title, "Energy Boosters", "the title spelling");
        assert_eq!(moods[2].title, "Focus");
        let signed_out = serde_json::json!({ "contents": [] });
        assert!(parse_moods(&signed_out).is_empty(), "empty is fine");
    }

    /// One mood's playlist grids: the owner and count parse from the
    /// subtitle segments; album cards and titleless cards stay out.
    #[test]
    fn mood_playlists_fixture_parses_grid_cards() {
        let raw = include_bytes!("../tests/fixtures/innertube_mood_playlists.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let playlists = parse_mood_playlists(&json);
        assert_eq!(playlists.len(), 2);
        let chill = &playlists[0];
        assert_eq!(chill.id, "PLchill01");
        assert_eq!(chill.title, "Late night chill");
        assert_eq!(chill.author, "YouTube Music", "the kind word dropped");
        assert_eq!(chill.count, 50);
        assert!(
            chill
                .thumbnail_url
                .as_deref()
                .is_some_and(|u| u.ends_with("chill544.jpg"))
        );
        let focus = &playlists[1];
        assert_eq!(focus.author, "Study Vibes", "owner before the kind word");
        assert_eq!(focus.count, 62);
    }

    /// The new-releases grid: album cards with artist, year and the
    /// playable playlist id; a playlist card stays out.
    #[test]
    fn new_releases_fixture_parses_album_cards() {
        let raw = include_bytes!("../tests/fixtures/innertube_new_releases.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let albums = parse_new_releases(&json);
        assert_eq!(albums.len(), 2);
        let first = &albums[0];
        assert_eq!(first.title, "New Wave Classics");
        assert_eq!(first.browse_id, "MPREb_newrel01");
        assert_eq!(first.artist, "The Synth Kids");
        assert_eq!(first.year.as_deref(), Some("2026"));
        assert_eq!(
            first.playlist_id.as_deref(),
            Some("OLAK5uy_newrel01"),
            "the play overlay's playlist id"
        );
        assert!(
            first
                .thumbnail_url
                .as_deref()
                .is_some_and(|u| u.ends_with("newrel544.jpg"))
        );
        assert_eq!(
            albums[1].playlist_id.as_deref(),
            Some("OLAK5uy_newrel02"),
            "the thumbnail overlay path also reads"
        );
    }

    /// The create mutation's answer shape: the new playlist's id rides
    /// `playlistId` exactly the way the parser reads it.
    #[test]
    fn playlist_create_fixture_carries_the_new_id() {
        let raw = include_bytes!("../tests/fixtures/innertube_playlist_create.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let id = json
            .get("playlistId")
            .and_then(Value::as_str)
            .expect("the create answer carries playlistId");
        assert_eq!(id, "PLcreated12345");
        assert!(mutate_status_ok(&json).is_ok());
        let failed = serde_json::json!({ "status": "STATUS_FAILED_UNKNOWN" });
        assert!(mutate_status_ok(&failed).is_err());
        let errored = serde_json::json!({ "status": "OK", "error": {"code": 403} });
        assert!(mutate_status_ok(&errored).is_err());
        let empty = serde_json::json!({});
        assert!(mutate_status_ok(&empty).is_ok(), "no status means success");
    }

    /// The home feed's plain titled shelf (quick picks) joins the
    /// carousels through [`parse_shelves`], its responsive rows parsed
    /// as cards.
    #[test]
    fn home_fixture_quick_picks_join_the_shelves() {
        let raw = include_bytes!("../tests/fixtures/innertube_home.json");
        let json: Value = serde_json::from_slice(raw).expect("fixture json");
        let shelves = parse_shelves(&json);
        let quick = shelves.iter().find(|shelf| shelf.title == "Quick picks");
        let Some(quick) = quick else {
            panic!(
                "the quick picks shelf parsed; shelves: {:?}",
                shelves.iter().map(|s| &s.title)
            );
        };
        assert_eq!(quick.items.len(), 1);
        assert_eq!(quick.items[0].kind, CardKind::Track);
        assert_eq!(quick.items[0].id, "qpQUfXq8lC8");
    }

    /// Run navigation lookups: an artist-typed run answers its browse id,
    /// album runs theirs, plain runs none.
    #[test]
    fn run_navigation_types_answer_their_browse_ids() {
        let run = |page_type: &str, id: &str| {
            serde_json::json!({
                "text": "x",
                "navigationEndpoint": { "browseEndpoint": {
                    "browseId": id,
                    "browseEndpointContextSupportedConfigs": {
                        "browseEndpointContextMusicConfig": { "pageType": page_type }
                    }
                }}
            })
        };
        let runs = vec![
            run("MUSIC_PAGE_TYPE_ARTIST", "UCartist"),
            run("MUSIC_PAGE_TYPE_ALBUM", "MPREbalbum"),
        ];
        assert_eq!(
            browse_id_of_run_type(&runs, &["MUSIC_PAGE_TYPE_ARTIST"]).as_deref(),
            Some("UCartist")
        );
        assert_eq!(
            browse_id_of_run_type(&runs, &["MUSIC_PAGE_TYPE_ALBUM"]).as_deref(),
            Some("MPREbalbum")
        );
        assert_eq!(
            browse_id_of_run_type(&runs, &["MUSIC_PAGE_TYPE_PLAYLIST"]),
            None
        );
        let plain = vec![serde_json::json!({ "text": "3:48" })];
        assert_eq!(
            browse_id_of_run_type(&plain, &["MUSIC_PAGE_TYPE_ARTIST"]),
            None
        );
    }

    /// The play button's accessibility label yields the artist the
    /// subtitle runs left out; a label without a dash yields nothing.
    #[test]
    fn the_overlay_label_yields_the_missing_artist() {
        let renderer = |label: Value| {
            serde_json::json!({ "overlay": { "musicItemThumbnailOverlayRenderer": {
                "content": { "musicPlayButtonRenderer": {
                    "accessibilityPlayData": { "accessibilityData": { "label": label } }
                } } } } })
        };
        let with_artist = renderer(serde_json::json!(
            "Play Derezzed (Remixed by The Glitch Mob) - Daft Punk"
        ));
        assert_eq!(
            overlay_artist_line(&with_artist),
            Some("Daft Punk".to_owned()),
            "the last dash segment is the artist"
        );
        let dashed_title = renderer(serde_json::json!(
            "Play Around the World - Part 2 - Daft Punk"
        ));
        assert_eq!(
            overlay_artist_line(&dashed_title),
            Some("Daft Punk".to_owned()),
            "a dashed title does not swallow the artist"
        );
        let nameless = renderer(serde_json::json!("Play Something Or Other"));
        assert_eq!(overlay_artist_line(&nameless), None, "no dash, no artist");
        let bare = serde_json::json!({ "flexColumns": [] });
        assert_eq!(overlay_artist_line(&bare), None, "no overlay at all");
    }

    /// Durations glued into a longer run parse; titles, years and counts
    /// never do (the title column is skipped by the caller anyway).
    #[test]
    fn duration_tails_parse_out_of_longer_runs() {
        assert_eq!(duration_tail("Song • 3:48"), Some(228));
        assert_eq!(duration_tail("Daft Punk • 1:02:30"), Some(3750));
        assert_eq!(duration_tail(" • 4:23"), Some(263));
        assert_eq!(duration_tail("2013"), None, "a year is not a duration");
        assert_eq!(duration_tail("65M views"), None);
    }

    /// The filter `params` are the public base64 constants every web
    /// client sends; `All` sends none.
    #[test]
    fn search_filter_params_are_the_public_constants() {
        assert_eq!(SearchFilter::All.params(), None);
        assert_eq!(
            SearchFilter::Songs.params(),
            Some("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D")
        );
        assert_eq!(
            SearchFilter::Artists.params(),
            Some("EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D")
        );
        assert_eq!(
            SearchFilter::Albums.params(),
            Some("EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D")
        );
        assert_eq!(
            SearchFilter::Playlists.params(),
            Some("EgeKAQQoAEABagoQAxAEEAkQBRAE")
        );
        assert_eq!(
            SearchFilter::Videos.params(),
            Some("EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D")
        );
    }

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("2:56"), Some(176));
        assert_eq!(parse_duration("1:02:30"), Some(3750));
        assert_eq!(parse_duration(""), None);
    }

    #[test]
    fn ytcfg_strings_extract() {
        let page = r#"ytcfg.set({"INNERTUBE_CONTEXT_CLIENT_VERSION":"1.20260101.01.00","VISITOR_DATA":"Cgt abc%3D"});"#;
        assert_eq!(
            extract_ytcfg_string(page, "INNERTUBE_CONTEXT_CLIENT_VERSION"),
            Some("1.20260101.01.00".to_owned())
        );
        assert_eq!(
            extract_ytcfg_string(page, "VISITOR_DATA"),
            Some("Cgt abc%3D".to_owned())
        );
        assert_eq!(extract_ytcfg_string(page, "MISSING_KEY"), None);
        let escaped = r#"ytcfg.set({"VISITOR_DATA":"Cgt="});"#;
        assert_eq!(
            extract_ytcfg_string(escaped, "VISITOR_DATA"),
            Some(r"Cgt=".to_owned())
        );
        // music.youtube.com spells the visitor id camelCase inside the
        // InnerTube context; the EOM variant must never match.
        let music_page = r#""deviceModel":"","visitorData":"CgtvNmhJSk5Qcw==","#;
        assert_eq!(
            extract_ytcfg_string(music_page, "visitorData"),
            Some("CgtvNmhJSk5Qcw==".to_owned())
        );
        assert_eq!(extract_ytcfg_string(music_page, "EOM_VISITOR_DATA"), None);
    }
}
