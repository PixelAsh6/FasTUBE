use serde::{Deserialize, Serialize};

/// A single piece of music, identified by its YouTube video ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    pub author: String,
    pub duration_secs: u64,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// True when the track came from the YouTube Music catalog.
    #[serde(default)]
    pub is_music: bool,
    /// Podcast episodes and other spoken rows: hidden unless the user
    /// turns podcasts on in settings.
    #[serde(default)]
    pub is_episode: bool,
    /// The album release browse id (`MPREb...`) the row's album run
    /// navigates to, when the API words one: the row title's click opens
    /// the album page.
    #[serde(default)]
    pub album_id: Option<String>,
    /// The artist channel id (`UC...`) the row's artist run navigates
    /// to, when the API words one: the artist line's click opens the
    /// artist page.
    #[serde(default)]
    pub artist_id: Option<String>,
    /// The album name the row's subtitle words (the playlist table's
    /// ALBUM column), when the API words one. The name rides the same
    /// run [`Self::album_id`] navigates with; `None` renders a blank
    /// cell, spacing preserved.
    #[serde(default)]
    pub album: Option<String>,
}

/// The categorized answer of a catalog search (Spotifast's search page
/// sections: top result, songs, artists, albums, playlists).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResults {
    pub query: String,
    /// The best single match, when the API names one.
    pub top: Option<MediaCard>,
    pub songs: Vec<Track>,
    pub artists: Vec<MediaCard>,
    pub albums: Vec<MediaCard>,
    pub playlists: Vec<MediaCard>,
}

impl SearchResults {
    /// Whether any section holds something.
    pub fn is_empty(&self) -> bool {
        self.top.is_none()
            && self.songs.is_empty()
            && self.artists.is_empty()
            && self.albums.is_empty()
            && self.playlists.is_empty()
    }
}

/// Which YouTube Music search filter a search runs against. `All` is the
/// unfiltered query (the sectioned layout); the rest send the filter's
/// `params` and return one typed list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchFilter {
    #[default]
    All,
    Songs,
    Artists,
    Albums,
    Playlists,
    Videos,
}

impl SearchFilter {
    /// The InnerTube search `params` selecting this filter: the public
    /// base64 constants every web client sends (`All` sends none). The
    /// `Playlists` value is the community-playlists scope.
    pub fn params(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Songs => Some("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"),
            Self::Artists => Some("EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D"),
            Self::Albums => Some("EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D"),
            Self::Playlists => Some("EgeKAQQoAEABagoQAxAEEAkQBRAE"),
            Self::Videos => Some("EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D"),
        }
    }
}

/// An artist row of a search (the Artists shelf or the Artists filter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistCard {
    pub name: String,
    /// Channel id (`UC...`), ready to browse.
    pub browse_id: String,
    /// The audience stat line as the row words it ("5.4M subscribers",
    /// "249M monthly audience"), absent on some rows.
    #[serde(default)]
    pub subscriber_count: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// An album row of a search (the Albums shelf or the Albums filter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumCard {
    pub title: String,
    /// The album release browse id (`MPREb...`), ready to browse.
    pub browse_id: String,
    /// The release's playlist id (`OLAK5uy_...`) when the row carries it
    /// (the play button target); lets the player stream the album.
    #[serde(default)]
    pub playlist_id: Option<String>,
    pub artist: String,
    /// Release year when the row words it.
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// A playlist row of a search (the community-playlists shelf or the
/// Playlists filter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistCard {
    pub title: String,
    /// Playlist id without the VL prefix, ready to browse.
    pub id: String,
    pub author: String,
    /// Track count when the row words it ("50 songs"), else 0.
    pub count: u32,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// What the top-result card opens as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BestResultKind {
    Artist,
    Song,
    Album,
    Playlist,
}

/// The top-result card of the All layout (`musicCardShelfRenderer`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BestResult {
    pub kind: BestResultKind,
    pub title: String,
    /// The card's subtitle line ("Artist • 5.4M subscribers" for artists,
    /// "Song • artist • year" for songs), as the API words it.
    pub subtitle: String,
    /// Video id for songs, browse id for the rest.
    pub id: String,
    /// The artist channel id the card's subtitle run navigates to, when
    /// it words one: the card's artist line opens the artist page.
    #[serde(default)]
    pub artist_browse_id: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// The All layout of a catalog search: the top-result card plus every
/// row routed into its fixed slot (the flat row layout and the older
/// titled shelves both parse). The UI lays the struct out in its own
/// order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchPage {
    pub query: String,
    pub best_result: Option<BestResult>,
    pub songs: Vec<Track>,
    pub artists: Vec<ArtistCard>,
    pub albums: Vec<AlbumCard>,
    pub playlists: Vec<PlaylistCard>,
    /// The "Videos" shelf when present (official music videos).
    pub videos: Vec<Track>,
}

impl SearchPage {
    /// Whether nothing parsed at all.
    pub fn is_empty(&self) -> bool {
        self.best_result.is_none()
            && self.songs.is_empty()
            && self.artists.is_empty()
            && self.albums.is_empty()
            && self.playlists.is_empty()
            && self.videos.is_empty()
    }
}

/// The typed answer of a filtered search
/// ([`crate::innertube::Innertube::search_filtered`]): which variant is
/// filled follows the requested [`SearchFilter`] (`All` -> sections).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilteredResults {
    /// The All layout, fully sectioned.
    Sections(Box<SearchPage>),
    /// Songs and Videos filters.
    Tracks(Vec<Track>),
    Artists(Vec<ArtistCard>),
    Albums(Vec<AlbumCard>),
    Playlists(Vec<PlaylistCard>),
}

/// The pre-M4.5 card view of the new search rows, one `From` each so the
/// legacy [`SearchResults`] stays a thin projection of [`SearchPage`].
impl From<&ArtistCard> for MediaCard {
    fn from(card: &ArtistCard) -> Self {
        Self {
            id: card.browse_id.clone(),
            kind: CardKind::Artist,
            title: card.name.clone(),
            subtitle: card.subscriber_count.clone().unwrap_or_default(),
            thumbnail_url: card.thumbnail_url.clone(),
        }
    }
}

impl From<&AlbumCard> for MediaCard {
    fn from(card: &AlbumCard) -> Self {
        let mut subtitle = card.artist.clone();
        if let Some(year) = &card.year {
            if !subtitle.is_empty() {
                subtitle.push_str(" • ");
            }
            subtitle.push_str(year);
        }
        Self {
            id: card.browse_id.clone(),
            kind: CardKind::Album,
            title: card.title.clone(),
            subtitle,
            thumbnail_url: card.thumbnail_url.clone(),
        }
    }
}

impl From<&PlaylistCard> for MediaCard {
    fn from(card: &PlaylistCard) -> Self {
        let mut subtitle = card.author.clone();
        if card.count > 0 {
            if !subtitle.is_empty() {
                subtitle.push_str(" • ");
            }
            subtitle.push_str(&format!("{} songs", card.count));
        }
        Self {
            id: card.id.clone(),
            kind: CardKind::Playlist,
            title: card.title.clone(),
            subtitle,
            thumbnail_url: card.thumbnail_url.clone(),
        }
    }
}

impl From<&BestResult> for MediaCard {
    fn from(card: &BestResult) -> Self {
        let kind = match card.kind {
            BestResultKind::Artist => CardKind::Artist,
            BestResultKind::Song => CardKind::Track,
            BestResultKind::Album => CardKind::Album,
            BestResultKind::Playlist => CardKind::Playlist,
        };
        Self {
            id: card.id.clone(),
            kind,
            title: card.title.clone(),
            subtitle: card.subtitle.clone(),
            thumbnail_url: card.thumbnail_url.clone(),
        }
    }
}

/// Which YouTube surface a search runs against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Catalog {
    YtMusic,
    YouTube,
}

/// A time-limited direct audio URL produced by a resolve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedAudio {
    pub video_id: String,
    pub stream_url: String,
    /// Container/codec extension as reported by the extractor (m4a, webm).
    pub ext: String,
    pub average_bitrate: u64,
    pub fetched_at_secs: u64,
}

/// A playlist fetched from a remote catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistInfo {
    pub playlist_id: String,
    pub title: String,
    pub tracks: Vec<Track>,
}

/// Lifecycle of a download job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Pending,
    Downloading,
    PostProcess,
    Done,
    Failed,
}

impl DownloadState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Downloading => "downloading",
            Self::PostProcess => "postprocess",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "downloading" => Some(Self::Downloading),
            "postprocess" => Some(Self::PostProcess),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// What a feed card opens: a watch (track/video), a browse page, or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Track,
    Album,
    Artist,
    Playlist,
    Video,
}

/// One card in a feed shelf or discography carousel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaCard {
    /// Video id (track/video) or browse id (album/artist/playlist).
    pub id: String,
    pub kind: CardKind,
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// A titled carousel of cards (a home shelf, an artist discography row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<MediaCard>,
}

/// A shelf feed of cards: the anonymous YouTube Music home feed and the
/// explore page share this shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HomeFeed {
    pub shelves: Vec<Shelf>,
}

/// A playlist or album page: the same header shape over a track list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectionPage {
    /// Browse id without the VL prefix (playlist id or MPREb album id).
    pub id: String,
    pub title: String,
    /// "Playlist" / "Album" plus year, as the API words it.
    pub subtitle: String,
    /// The count/length line ("45 songs | 2 hours, 27 minutes").
    pub second_subtitle: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    pub tracks: Vec<Track>,
}

/// One row of the signed-in user's playlist library: enough to list and
/// open them (the full page comes from [`CollectionPage`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaylistSummary {
    /// Playlist id without the VL prefix, ready to browse.
    pub id: String,
    pub title: String,
    /// Track count when the API exposes it, else 0.
    pub count: u32,
    /// The card's cover URL when the two-row item carries one (sidebar
    /// thumbnails).
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

/// An artist page: header, top tracks, discography shelves.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtistPage {
    pub channel_id: String,
    pub name: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// "46.1M monthly audience", as the API words it.
    pub monthly_listeners: Option<String>,
    /// The subscriber count line the header's subscribe button words
    /// ("5.4M"), when present; the hero shows whichever count the page
    /// carries (this first, then the monthly audience).
    #[serde(default)]
    pub subscriber_count: Option<String>,
    /// The top-songs shelf's tracks (the play disc's queue and the
    /// page's first list).
    pub top_tracks: Vec<Track>,
    pub shelves: Vec<Shelf>,
    pub about: Option<String>,
}

/// An album release page (`MPREb...`): the hero's header fields over the
/// numbered track listing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlbumPage {
    /// The release browse id (`MPREb...`), unprefixed.
    pub id: String,
    pub title: String,
    /// The artist display line the header words.
    pub artist: String,
    /// The artist channel id the header's artist run navigates to (the
    /// hero's artist link); absent when the header words none.
    #[serde(default)]
    pub artist_browse_id: Option<String>,
    /// Release year when the header words it.
    #[serde(default)]
    pub year: Option<String>,
    /// The header's subtitle line as the API words it ("Album" plus any
    /// extra wording beyond the artist and the year).
    pub subtitle: String,
    /// The count/length line ("14 songs, 41 minutes").
    pub second_subtitle: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// The page's description shelf text, when the release ships one
    /// (the hero's preview paragraph).
    #[serde(default)]
    pub description: Option<String>,
    /// The numbered listing, in the page's order.
    pub tracks: Vec<Track>,
}

/// A playlist page (`PL...` / `RD...`): the same hero shape as
/// [`AlbumPage`] over a track listing. Covers the signed-in account
/// playlists and the community ones alike.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaylistPage {
    /// The playlist id without the VL prefix.
    pub id: String,
    pub title: String,
    /// The owner display line the header words.
    pub author: String,
    /// The owner's channel id when the header's owner run navigates to
    /// one (the hero's owner link).
    #[serde(default)]
    pub author_browse_id: Option<String>,
    /// The header's subtitle line as the API words it ("Playlist" plus
    /// anything beyond the owner line).
    pub subtitle: String,
    /// The count/length line ("45 songs, 2 hours, 27 minutes").
    pub second_subtitle: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// The page's description shelf text, when the playlist ships one
    /// (the hero's preview paragraph).
    #[serde(default)]
    pub description: Option<String>,
    pub tracks: Vec<Track>,
}

/// One tile of the explore page's moods and genres grid: the display
/// title plus the browse `params` that fetch the mood's playlist list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mood {
    pub title: String,
    /// The browse params the mood's navigation button carries (`AAgB...`).
    pub params: String,
}

/// A stored download job with its current state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub video_id: String,
    pub state: DownloadState,
    pub path: Option<String>,
    pub format: Option<String>,
    /// 0.0 - 1.0, from yt-dlp progress.
    pub progress: f32,
    pub error: Option<String>,
    pub updated_at_secs: u64,
}
