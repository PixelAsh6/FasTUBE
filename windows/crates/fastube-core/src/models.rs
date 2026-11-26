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
    pub top_tracks: Vec<Track>,
    pub shelves: Vec<Shelf>,
    pub about: Option<String>,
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
