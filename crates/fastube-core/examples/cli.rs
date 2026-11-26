//! Manual verification CLI: real anonymous YouTube Music catalog calls.
//!
//! Usage:
//!   cargo run -p fastube-core --example cli -- search "query" [limit]
//!   cargo run -p fastube-core --example cli -- home
//!   cargo run -p fastube-core --example cli -- explore
//!   cargo run -p fastube-core --example cli -- album <browseId>
//!   cargo run -p fastube-core --example cli -- artist <browseId>
//!   cargo run -p fastube-core --example cli -- playlist <browseId_or_url_id>

use fastube_core::innertube::Innertube;
use fastube_core::models::{CardKind, MediaCard, Track};
use serde::Serialize;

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
struct SearchSummary<'a> {
    query: &'a str,
    top: Option<CardSummary<'a>>,
    song_count: usize,
    songs: Vec<TrackSummary<'a>>,
    artist_count: usize,
    artists: Vec<CardSummary<'a>>,
    album_count: usize,
    albums: Vec<CardSummary<'a>>,
    playlist_count: usize,
    playlists: Vec<CardSummary<'a>>,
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
    top_track_count: usize,
    top_tracks: Vec<TrackSummary<'a>>,
    shelves: Vec<ShelfSummary<'a>>,
    about: Option<&'a str>,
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
        eprintln!("usage: cli <search|home|explore|album|artist|playlist> ...");
        std::process::exit(2);
    }

    let http = reqwest::Client::new();
    let innertube = Innertube::new(http).await;
    let exit = match args[0].as_str() {
        "search" => {
            let Some(query) = args.get(1) else {
                eprintln!("search needs a query");
                std::process::exit(2);
            };
            let limit = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
            match innertube.search(query, limit).await {
                Ok(r) => {
                    print(&SearchSummary {
                        query: &r.query,
                        top: r.top.as_ref().map(card_summary),
                        song_count: r.songs.len(),
                        songs: r.songs.iter().map(track_summary).collect(),
                        artist_count: r.artists.len(),
                        artists: r.artists.iter().map(card_summary).collect(),
                        album_count: r.albums.len(),
                        albums: r.albums.iter().map(card_summary).collect(),
                        playlist_count: r.playlists.len(),
                        playlists: r.playlists.iter().map(card_summary).collect(),
                    });
                    0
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
        "album" | "playlist" => {
            let Some(browse_id) = args.get(1) else {
                eprintln!("{0} needs a browse id", args[0]);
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
