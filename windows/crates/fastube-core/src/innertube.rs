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
    CardKind, CollectionPage, HomeFeed, MediaCard, PlaylistSummary, SearchResults, Shelf, Track,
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
        let url = format!("{BASE}/{endpoint}?prettyPrint=false");
        let mut req = self.http.post(url).json(&body);
        if !authenticated && let Some(visitor) = &cfg.visitor_data {
            req = req.header("X-Goog-Visitor-Id", visitor);
        }
        let unix_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|age| age.as_secs())
            .unwrap_or_default();
        req = apply_session_headers(req, self.session.as_ref(), unix_time);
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

    /// Search the YouTube Music catalog: categorized like the app's search
    /// page (top result, songs, artists, albums, playlists).
    pub async fn search(&self, query: &str, limit: u32) -> Result<SearchResults> {
        let cfg = self.config().await;
        let json = self
            .post(
                &cfg,
                "search",
                serde_json::json!({ "context": context(&cfg), "query": query }),
            )
            .await?;
        Ok(parse_search(query, &json, limit))
    }

    /// The anonymous home feed: titled shelves of cards.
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
            shelves: parse_carousels(&json),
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

    /// An artist page (channel id `UC…`).
    pub async fn browse_artist(&self, channel_id: &str) -> Result<crate::models::ArtistPage> {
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

/// Categorizes every responsive row of a search response.
fn parse_search(query: &str, node: &Value, limit: u32) -> SearchResults {
    let mut results = SearchResults {
        query: query.to_owned(),
        ..Default::default()
    };
    // The best match rides a musicCardShelfRenderer.
    let top = first(node, "musicCardShelfRenderer").and_then(|shelf| {
        let title = shelf
            .pointer("/title/runs/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if title.is_empty() {
            return None;
        }
        let subtitle = runs_text(shelf.get("subtitle"));
        let thumbnail_url = shelf
            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
            .and_then(pick_thumbnail);
        let (id, kind) = classify_navigation(shelf.get("navigationEndpoint"))?;
        Some(MediaCard {
            id,
            kind,
            title,
            subtitle,
            thumbnail_url,
        })
    });
    if let Some(card) = top {
        results.top = Some(card);
    }
    let mut songs: Vec<Track> = Vec::new();
    let mut seen_songs = std::collections::HashSet::new();
    for item in find_all(node, "musicResponsiveListItemRenderer") {
        let wrapper = Value::Object(
            [("musicResponsiveListItemRenderer".to_string(), item.clone())]
                .into_iter()
                .collect(),
        );
        if let Some(track) = parse_responsive_track(&wrapper) {
            if seen_songs.insert(track.video_id.clone()) {
                songs.push(track);
            }
            continue;
        }
        if let Some(card) = parse_responsive_card(&wrapper) {
            match card.kind {
                CardKind::Artist => results.artists.push(card),
                CardKind::Album => results.albums.push(card),
                CardKind::Playlist => results.playlists.push(card),
                _ => {}
            }
        }
    }
    songs.truncate(limit as usize);
    // Song rows carry a "Song"/"Video" word in the artist line; keep the
    // artist names themselves for display.
    for song in &mut songs {
        song.author = clean_author(&song.author);
    }
    results.songs = songs;
    results.artists.truncate(8);
    results.albums.truncate(8);
    results.playlists.truncate(8);
    results
}

/// Drops the row's kind words ("Song", "Video", "Episode") from a joined
/// artist line, keeping the names around the separators.
fn clean_author(joined: &str) -> String {
    let parts: Vec<&str> = joined
        .split(['\u{2022}', '|', ','])
        .map(str::trim)
        .filter(|part| {
            !part.is_empty()
                && !matches!(
                    *part,
                    "Song" | "Video" | "Episode" | "Podcast" | "single" | "EP"
                )
        })
        .collect();
    parts.join(", ")
}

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

/// An artist page: immersive header, a "Top songs" shelf, carousels, about.
fn parse_artist(channel_id: &str, node: &Value) -> crate::models::ArtistPage {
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
    let thumbnail_url = header
        .and_then(|h| h.pointer("/thumbnail/musicThumbnailRenderer/thumbnail"))
        .and_then(pick_thumbnail);
    let mut top_tracks = Vec::new();
    let mut shelves = Vec::new();
    let mut about = None;
    for section in find_all(node, "musicShelfRenderer") {
        if let Some(contents) = section.get("contents").and_then(Value::as_array) {
            for item in contents {
                if let Some(track) = parse_responsive_track(item) {
                    top_tracks.push(track);
                }
            }
        }
    }
    for shelf in parse_carousels(node) {
        shelves.push(shelf);
    }
    if let Some(description) =
        first(node, "musicDescriptionShelfRenderer").and_then(|d| d.get("description"))
    {
        let text = runs_text(Some(description));
        if !text.is_empty() {
            about = Some(text);
        }
    }
    crate::models::ArtistPage {
        channel_id: channel_id.to_owned(),
        name,
        thumbnail_url,
        monthly_listeners,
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
    let thumbnail_url = renderer
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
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
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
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
    Some(MediaCard {
        id,
        kind,
        title,
        subtitle,
        thumbnail_url,
    })
}

/// A playable track row from `musicResponsiveListItemRenderer`.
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
                .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })?
        .to_string();
    let author = flex_artist(renderer).unwrap_or_default();
    let duration_secs = duration_of(renderer);
    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(pick_thumbnail);
    if title.is_empty() {
        return None;
    }
    // Podcast rows name themselves in any run text.
    let all_runs = all_runs_text(renderer);
    const EPISODE_WORDS: [&str; 3] = ["Episode", "Podcast", "Podcasts"];
    let is_episode = EPISODE_WORDS.iter().any(|word| all_runs.contains(word));
    Some(Track {
        video_id,
        title,
        author,
        duration_secs,
        thumbnail_url,
        is_music: true,
        is_episode,
    })
}

/// The duration: the fixed column on playlist/album rows, else a `m:ss`
/// run anywhere in the flex columns (search rows put it there).
fn duration_of(renderer: &Value) -> u64 {
    if let Some(text) = renderer
        .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text/runs/0/text")
        .and_then(Value::as_str)
        .and_then(parse_duration)
    {
        return text;
    }
    let Some(columns) = renderer.get("flexColumns").and_then(Value::as_array) else {
        return 0;
    };
    for column in columns {
        let Some(runs) = column
            .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
            .and_then(Value::as_array)
        else {
            continue;
        };
        for run in runs {
            if let Some(text) = run.get("text").and_then(Value::as_str)
                && let Some(secs) = parse_duration(text)
            {
                return secs;
            }
        }
    }
    0
}

/// Every run text in the row, joined (for kind words like "Episode").
fn all_runs_text(renderer: &Value) -> String {
    let mut text = String::new();
    if let Some(columns) = renderer.get("flexColumns").and_then(Value::as_array) {
        for column in columns {
            if let Some(runs) = column
                .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                .and_then(Value::as_array)
            {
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

/// Joins the runs of flex column `index`, skipping separator runs.
fn flex_text(renderer: &Value, index: usize) -> String {
    let runs = renderer.pointer(&format!(
        "/flexColumns/{index}/musicResponsiveListItemFlexColumnRenderer/text/runs"
    ));
    let Some(runs) = runs.and_then(Value::as_array) else {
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

/// The artist line: runs whose navigation targets an artist page, joined;
/// the whole column when nothing navigates.
fn flex_artist(renderer: &Value) -> Option<String> {
    let runs =
        renderer.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")?;
    let array = runs.as_array()?;
    let mut artists: Vec<String> = Vec::new();
    let mut plain = String::new();
    for run in array {
        let text = run.get("text").and_then(Value::as_str).unwrap_or_default();
        let is_artist = run
            .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
            .and_then(Value::as_str)
            .is_some_and(|page| page == "MUSIC_PAGE_TYPE_ARTIST");
        if is_artist {
            artists.push(text.trim().to_string());
        }
        plain.push_str(text);
    }
    if artists.is_empty() {
        let cleaned = plain
            .split(['\u{2022}', '|'])
            .map(str::trim)
            .find(|part| !part.is_empty())
            .unwrap_or_default()
            .to_string();
        (!cleaned.is_empty()).then_some(cleaned)
    } else {
        Some(artists.join(", "))
    }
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

/// The best thumbnail URL: smallest at least 226px wide, else the largest.
fn pick_thumbnail(thumbnail: &Value) -> Option<String> {
    let thumbs = thumbnail.get("thumbnails")?.as_array()?;
    let mut best: Option<(u64, String)> = None;
    for thumb in thumbs {
        let url = thumb.get("url")?.as_str()?.to_string();
        let width = thumb.get("width").and_then(Value::as_u64).unwrap_or(0);
        if width >= 226 {
            return Some(url);
        }
        if best.is_none() || width > best.as_ref().map_or(0, |(w, _)| *w) {
            best = Some((width, url));
        }
    }
    best.map(|(_, url)| url)
}

/// "3:45" / "1:02:30" -> seconds.
fn parse_duration(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let nums: Option<Vec<u64>> = parts.iter().map(|p| p.trim().parse().ok()).collect();
    match nums?.as_slice() {
        [s] => Some(*s),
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
                            "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLabc123" } }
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
        assert_eq!(out[1].id, "PLbig456");
        assert_eq!(out[1].count, 1024, "thousands separators tolerated");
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
        let results = parse_search("test", &json, 25);
        assert!(results.songs.len() >= 2, "fixture holds two track rows");
        let first = &results.songs[0];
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
