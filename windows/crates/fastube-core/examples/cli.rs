//! Manual verification CLI: real anonymous YouTube Music catalog calls.
//!
//! Usage:
//!   cargo run -p fastube-core --example cli -- search --filter songs "query"
//!   cargo run -p fastube-core --example cli -- search-all "query"
//!   cargo run -p fastube-core --example cli -- home
//!   cargo run -p fastube-core --example cli -- explore
//!   cargo run -p fastube-core --example cli -- album <browseId>
//!   cargo run -p fastube-core --example cli -- artist <browseId>
//!   cargo run -p fastube-core --example cli -- playlist <browseId_or_url_id>
//!   cargo run -p fastube-core --example cli -- moods
//!   cargo run -p fastube-core --example cli -- mood-playlists <params>
//!   cargo run -p fastube-core --example cli -- new-releases
//!   cargo run -p fastube-core --example cli -- record songs "query"
//!     (gated by FASTUBE_RECORD_SEARCH=1; writes the raw response to
//!      tests/fixtures/innertube_search_<filter>.json for parser tests)
//!   cargo run -p fastube-core --example cli -- create-playlist "Title"
//!     (gated by FASTUBE_MUTATE=1 + FASTUBE_SESSION_HEADER=<cookie header>;
//!      a real signed-in mutation, PRIVATE, listed in the account library)

use fastube_core::innertube::Innertube;
use fastube_core::models::{
    AlbumCard, ArtistCard, BestResult, BestResultKind, CardKind, FilteredResults, MediaCard,
    PlaylistCard, SearchFilter, SearchPage, Track,
};
use serde::Serialize;
use std::path::PathBuf;

/// Compact JSON to stdout.
fn print<T: Serialize>(v: &T) {
    println!("{}", serde_json::to_string(v).expect("serialize"));
}

#[derive(Serialize)]
struct TrackSummary<'a> {
    id: &'a str,
    title: &'a str,
    author: &'a str,
    duration_secs: u64,
}

#[derive(Serialize)]
struct CardSummary<'a> {
    id: &'a str,
    kind: &'a str,
    title: &'a str,
}

#[derive(Serialize)]
struct ArtistCardSummary<'a> {
    id: &'a str,
    name: &'a str,
    subscribers: Option<&'a str>,
}

#[derive(Serialize)]
struct AlbumCardSummary<'a> {
    id: &'a str,
    playlist_id: Option<&'a str>,
    title: &'a str,
    artist: &'a str,
    year: Option<&'a str>,
}

#[derive(Serialize)]
struct PlaylistCardSummary<'a> {
    id: &'a str,
    title: &'a str,
    author: &'a str,
    count: u32,
}

#[derive(Serialize)]
struct BestSummary<'a> {
    kind: &'static str,
    title: &'a str,
    subtitle: &'a str,
    id: &'a str,
}

#[derive(Serialize)]
struct ShelfSummary<'a> {
    title: &'a str,
    count: usize,
    items: Vec<CardSummary<'a>>,
}

#[derive(Serialize)]
struct FeedSummary<'a> {
    shelf_count: usize,
    shelves: Vec<ShelfSummary<'a>>,
}

#[derive(Serialize)]
struct CollectionSummary<'a> {
    id: &'a str,
    title: &'a str,
    subtitle: &'a str,
    second_subtitle: &'a str,
    track_count: usize,
    tracks: Vec<TrackSummary<'a>>,
}

#[derive(Serialize)]
struct ArtistSummary<'a> {
    channel_id: &'a str,
    name: &'a str,
    monthly_listeners: Option<&'a str>,
    subscriber_count: Option<&'a str>,
    top_track_count: usize,
    top_tracks: Vec<TrackSummary<'a>>,
    shelves: Vec<ShelfSummary<'a>>,
    about: Option<&'a str>,
}

#[derive(Serialize)]
struct AlbumPageSummary<'a> {
    id: &'a str,
    title: &'a str,
    artist: &'a str,
    artist_browse_id: Option<&'a str>,
    year: Option<&'a str>,
    second_subtitle: &'a str,
    track_count: usize,
    tracks: Vec<TrackSummary<'a>>,
}

#[derive(Serialize)]
struct PlaylistPageSummary<'a> {
    id: &'a str,
    title: &'a str,
    author: &'a str,
    author_browse_id: Option<&'a str>,
    second_subtitle: &'a str,
    track_count: usize,
    tracks: Vec<TrackSummary<'a>>,
}

#[derive(Serialize)]
struct MoodSummary<'a> {
    title: &'a str,
    params: &'a str,
}

fn track_summary(t: &Track) -> TrackSummary<'_> {
    TrackSummary {
        id: &t.video_id,
        title: &t.title,
        author: &t.author,
        duration_secs: t.duration_secs,
    }
}

fn card_summary(c: &MediaCard) -> CardSummary<'_> {
    CardSummary {
        id: &c.id,
        kind: kind_str(&c.kind),
        title: &c.title,
    }
}

fn kind_str(kind: &CardKind) -> &'static str {
    match kind {
        CardKind::Track => "track",
        CardKind::Album => "album",
        CardKind::Artist => "artist",
        CardKind::Playlist => "playlist",
        CardKind::Video => "video",
    }
}

fn best_summary(best: &BestResult) -> BestSummary<'_> {
    BestSummary {
        kind: best_kind_str(best.kind),
        title: &best.title,
        subtitle: &best.subtitle,
        id: &best.id,
    }
}

fn best_kind_str(kind: BestResultKind) -> &'static str {
    match kind {
        BestResultKind::Artist => "artist",
        BestResultKind::Song => "song",
        BestResultKind::Album => "album",
        BestResultKind::Playlist => "playlist",
    }
}

fn artist_summary(card: &ArtistCard) -> ArtistCardSummary<'_> {
    ArtistCardSummary {
        id: &card.browse_id,
        name: &card.name,
        subscribers: card.subscriber_count.as_deref(),
    }
}

fn album_summary(card: &AlbumCard) -> AlbumCardSummary<'_> {
    AlbumCardSummary {
        id: &card.browse_id,
        playlist_id: card.playlist_id.as_deref(),
        title: &card.title,
        artist: &card.artist,
        year: card.year.as_deref(),
    }
}

fn playlist_summary(card: &PlaylistCard) -> PlaylistCardSummary<'_> {
    PlaylistCardSummary {
        id: &card.id,
        title: &card.title,
        author: &card.author,
        count: card.count,
    }
}

/// Section counts plus the first few rows of each: the human-readable
/// shape of an All-layout search.
#[derive(Serialize)]
struct PageSummary<'a> {
    query: &'a str,
    best_result: Option<BestSummary<'a>>,
    song_count: usize,
    songs: Vec<TrackSummary<'a>>,
    artist_count: usize,
    artists: Vec<ArtistCardSummary<'a>>,
    album_count: usize,
    albums: Vec<AlbumCardSummary<'a>>,
    playlist_count: usize,
    playlists: Vec<PlaylistCardSummary<'a>>,
    video_count: usize,
    videos: Vec<TrackSummary<'a>>,
}

fn page_summary(page: &SearchPage) -> PageSummary<'_> {
    PageSummary {
        query: &page.query,
        best_result: page.best_result.as_ref().map(best_summary),
        song_count: page.songs.len(),
        songs: page.songs.iter().take(5).map(track_summary).collect(),
        artist_count: page.artists.len(),
        artists: page.artists.iter().take(3).map(artist_summary).collect(),
        album_count: page.albums.len(),
        albums: page.albums.iter().take(3).map(album_summary).collect(),
        playlist_count: page.playlists.len(),
        playlists: page
            .playlists
            .iter()
            .take(3)
            .map(playlist_summary)
            .collect(),
        video_count: page.videos.len(),
        videos: page.videos.iter().take(3).map(track_summary).collect(),
    }
}

/// Filtered-search output: the one typed list the filter asked for.
#[derive(Serialize)]
struct FilteredSummary<'a> {
    query: &'a str,
    filter: &'static str,
    count: usize,
    tracks: Vec<TrackSummary<'a>>,
    artists: Vec<ArtistCardSummary<'a>>,
    albums: Vec<AlbumCardSummary<'a>>,
    playlists: Vec<PlaylistCardSummary<'a>>,
}

fn filtered_summary<'a>(
    query: &'a str,
    filter: SearchFilter,
    results: &'a FilteredResults,
) -> FilteredSummary<'a> {
    let mut summary = FilteredSummary {
        query,
        filter: filter_name(filter),
        count: 0,
        tracks: vec![],
        artists: vec![],
        albums: vec![],
        playlists: vec![],
    };
    match results {
        FilteredResults::Sections(page) => {
            summary.count = page.songs.len()
                + page.videos.len()
                + page.artists.len()
                + page.albums.len()
                + page.playlists.len();
        }
        FilteredResults::Tracks(tracks) => {
            summary.count = tracks.len();
            summary.tracks = tracks.iter().map(track_summary).collect();
        }
        FilteredResults::Artists(artists) => {
            summary.count = artists.len();
            summary.artists = artists.iter().map(artist_summary).collect();
        }
        FilteredResults::Albums(albums) => {
            summary.count = albums.len();
            summary.albums = albums.iter().map(album_summary).collect();
        }
        FilteredResults::Playlists(playlists) => {
            summary.count = playlists.len();
            summary.playlists = playlists.iter().map(playlist_summary).collect();
        }
    }
    summary
}

fn parse_filter(name: &str) -> Option<SearchFilter> {
    match name {
        "all" => Some(SearchFilter::All),
        "songs" => Some(SearchFilter::Songs),
        "artists" => Some(SearchFilter::Artists),
        "albums" => Some(SearchFilter::Albums),
        "playlists" => Some(SearchFilter::Playlists),
        "videos" => Some(SearchFilter::Videos),
        _ => None,
    }
}

fn filter_name(filter: SearchFilter) -> &'static str {
    match filter {
        SearchFilter::All => "all",
        SearchFilter::Songs => "songs",
        SearchFilter::Artists => "artists",
        SearchFilter::Albums => "albums",
        SearchFilter::Playlists => "playlists",
        SearchFilter::Videos => "videos",
    }
}

fn feed_summary(feed: &fastube_core::models::HomeFeed) -> FeedSummary<'_> {
    FeedSummary {
        shelf_count: feed.shelves.len(),
        shelves: feed
            .shelves
            .iter()
            .map(|shelf| ShelfSummary {
                title: &shelf.title,
                count: shelf.items.len(),
                items: shelf.items.iter().map(card_summary).collect(),
            })
            .collect(),
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: cli <search|search-all|home|explore|album|artist|playlist|record> ...");
        std::process::exit(2);
    }

    let http = reqwest::Client::new();
    let innertube = Innertube::new(http).await;
    let exit = match args[0].as_str() {
        "search" => {
            // search [--filter <f>] <query words...>
            let mut filter = SearchFilter::All;
            let mut words: Vec<&str> = Vec::new();
            let mut rest: &[String] = &args[1..];
            while let Some(arg) = rest.first() {
                if *arg == "--filter" {
                    let Some(value) = rest.get(1).and_then(|v| parse_filter(v)) else {
                        eprintln!(
                            "--filter needs one of all|songs|artists|albums|playlists|videos"
                        );
                        std::process::exit(2);
                    };
                    filter = value;
                    rest = &rest[2..];
                } else {
                    words.push(arg);
                    rest = &rest[1..];
                }
            }
            if words.is_empty() {
                eprintln!("search needs a query");
                std::process::exit(2);
            }
            let query = words.join(" ");
            match innertube.search_filtered(&query, filter).await {
                Ok(results) => {
                    print(&filtered_summary(&query, filter, &results));
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "search-all" => {
            if args[1..].is_empty() {
                eprintln!("search-all needs a query");
                std::process::exit(2);
            }
            let query = args[1..].join(" ");
            match innertube.search_sections(&query).await {
                Ok(page) => {
                    print(&page_summary(&page));
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "record" => {
            // record <all|songs|artists|albums|playlists|videos> <query...>
            // gated: writes the raw search response into tests/fixtures/.
            if std::env::var("FASTUBE_RECORD_SEARCH").as_deref() != Ok("1") {
                eprintln!("recording is gated: set FASTUBE_RECORD_SEARCH=1 to write fixtures");
                std::process::exit(2);
            }
            let Some(name) = args.get(1).and_then(|n| parse_filter(n)) else {
                eprintln!("record needs one of all|songs|artists|albums|playlists|videos");
                std::process::exit(2);
            };
            if args[2..].is_empty() {
                eprintln!("record needs a query");
                std::process::exit(2);
            }
            let query = args[2..].join(" ");
            match innertube.search_response(&query, name).await {
                Ok(response) => {
                    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
                    if std::fs::create_dir_all(&dir).is_err() {
                        eprintln!("error: cannot create {}", dir.display());
                        std::process::exit(1);
                    }
                    let path = dir.join(format!("innertube_search_{}.json", filter_name(name)));
                    match std::fs::write(
                        &path,
                        serde_json::to_string_pretty(&response).expect("json"),
                    ) {
                        Ok(()) => {
                            eprintln!("wrote {}", path.display());
                            0
                        }
                        Err(e) => {
                            eprintln!("error: write {}: {e}", path.display());
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "home" | "explore" => {
            let feed = if args[0] == "home" {
                innertube.browse_home().await
            } else {
                innertube.browse_explore().await
            };
            match feed {
                Ok(feed) => {
                    print(&feed_summary(&feed));
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "album" => {
            let Some(browse_id) = args.get(1) else {
                eprintln!("album needs a browse id");
                std::process::exit(2);
            };
            match innertube.browse_album(browse_id).await {
                Ok(page) => {
                    print(&AlbumPageSummary {
                        id: &page.id,
                        title: &page.title,
                        artist: &page.artist,
                        artist_browse_id: page.artist_browse_id.as_deref(),
                        year: page.year.as_deref(),
                        second_subtitle: &page.second_subtitle,
                        track_count: page.tracks.len(),
                        tracks: page.tracks.iter().map(track_summary).collect(),
                    });
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "playlist" => {
            let Some(browse_id) = args.get(1) else {
                eprintln!("playlist needs a browse id");
                std::process::exit(2);
            };
            match innertube.browse_playlist(browse_id).await {
                Ok(page) => {
                    print(&PlaylistPageSummary {
                        id: &page.id,
                        title: &page.title,
                        author: &page.author,
                        author_browse_id: page.author_browse_id.as_deref(),
                        second_subtitle: &page.second_subtitle,
                        track_count: page.tracks.len(),
                        tracks: page.tracks.iter().map(track_summary).collect(),
                    });
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "moods" => match innertube.browse_moods().await {
            Ok(moods) => {
                print(
                    &moods
                        .iter()
                        .map(|mood| MoodSummary {
                            title: &mood.title,
                            params: &mood.params,
                        })
                        .collect::<Vec<MoodSummary>>(),
                );
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        },
        "mood-playlists" => {
            let Some(params) = args.get(1) else {
                eprintln!("mood-playlists needs a mood's params (see moods)");
                std::process::exit(2);
            };
            match innertube.browse_mood_playlists(params).await {
                Ok(playlists) => {
                    print(
                        &playlists
                            .iter()
                            .map(playlist_summary)
                            .collect::<Vec<PlaylistCardSummary>>(),
                    );
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "new-releases" => match innertube.browse_new_releases().await {
            Ok(albums) => {
                print(
                    &albums
                        .iter()
                        .map(album_summary)
                        .collect::<Vec<AlbumCardSummary>>(),
                );
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        },
        "create-playlist" => {
            // create-playlist <title> (gated by FASTUBE_MUTATE=1; a real
            // signed-in mutation, PRIVATE, listed in the account library).
            if std::env::var("FASTUBE_MUTATE").as_deref() != Ok("1") {
                eprintln!("mutation gated: set FASTUBE_MUTATE=1");
                std::process::exit(2);
            }
            let Some(title) = args.get(1) else {
                eprintln!("create-playlist needs a title");
                std::process::exit(2);
            };
            let header = std::env::var("FASTUBE_SESSION_HEADER").unwrap_or_default();
            if header.is_empty() {
                eprintln!("create-playlist needs FASTUBE_SESSION_HEADER");
                std::process::exit(2);
            }
            let client = innertube.with_session(header);
            match client.create_playlist(title).await {
                Ok(id) => {
                    print(&serde_json::json!({ "playlistId": id }));
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "collection" => {
            // The legacy generic collection view (kept for old scripts).
            let Some(browse_id) = args.get(1) else {
                eprintln!("collection needs a browse id");
                std::process::exit(2);
            };
            match innertube.browse_collection(browse_id).await {
                Ok(page) => {
                    print(&CollectionSummary {
                        id: &page.id,
                        title: &page.title,
                        subtitle: &page.subtitle,
                        second_subtitle: &page.second_subtitle,
                        track_count: page.tracks.len(),
                        tracks: page.tracks.iter().map(track_summary).collect(),
                    });
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "artist" => {
            let Some(channel_id) = args.get(1) else {
                eprintln!("artist needs a channel id");
                std::process::exit(2);
            };
            match innertube.browse_artist(channel_id).await {
                Ok(page) => {
                    print(&ArtistSummary {
                        channel_id: &page.channel_id,
                        name: &page.name,
                        monthly_listeners: page.monthly_listeners.as_deref(),
                        subscriber_count: page.subscriber_count.as_deref(),
                        top_track_count: page.top_tracks.len(),
                        top_tracks: page.top_tracks.iter().map(track_summary).collect(),
                        shelves: page
                            .shelves
                            .iter()
                            .map(|shelf| ShelfSummary {
                                title: &shelf.title,
                                count: shelf.items.len(),
                                items: shelf.items.iter().map(card_summary).collect(),
                            })
                            .collect(),
                        about: page.about.as_deref(),
                    });
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        other => {
            eprintln!("unknown command: {other}");
            2
        }
    };
    std::process::exit(exit);
}
