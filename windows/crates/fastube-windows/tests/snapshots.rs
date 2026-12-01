//! Shell snapshot tests: the whole app at three window sizes, with a
//! fixture search result list and a fixture playlist (no network, no
//! workers, no audio). Snapshots land in `tests/snapshots/`. The M4.5
//! round adds the All-layout search page fixture.

use fastube_core::models::{
    AlbumCard, ArtistCard, BestResult, BestResultKind, CardKind, FilteredResults, HomeFeed,
    MediaCard, Mood, PlaylistCard, SearchPage, Shelf, Track,
};
use fastube_windows::app::FastubeApp;
use fastube_windows::state::settings::Drawer;

fn track(id: &str, title: &str, author: &str, secs: u64) -> Track {
    track_linked(id, title, author, secs, None, None)
}

/// A track whose row words the album and artist navigations (the M5
/// click split rides these).
fn track_linked(
    id: &str,
    title: &str,
    author: &str,
    secs: u64,
    album_id: Option<&str>,
    artist_id: Option<&str>,
) -> Track {
    track_of(id, title, author, secs, album_id, artist_id, None)
}

/// A track whose row words everything the table and the click split
/// read: the album navigation, the artist navigation and the album
/// display name (the playlist table's ALBUM column).
#[allow(clippy::too_many_arguments)]
fn track_of(
    id: &str,
    title: &str,
    author: &str,
    secs: u64,
    album_id: Option<&str>,
    artist_id: Option<&str>,
    album: Option<&str>,
) -> Track {
    Track {
        video_id: id.to_owned(),
        title: title.to_owned(),
        author: author.to_owned(),
        duration_secs: secs,
        thumbnail_url: None,
        is_music: true,
        is_episode: false,
        album_id: album_id.map(str::to_owned),
        artist_id: artist_id.map(str::to_owned),
        album: album.map(str::to_owned),
    }
}

fn card(id: &str, kind: CardKind, title: &str, subtitle: &str) -> MediaCard {
    MediaCard {
        id: id.to_owned(),
        kind,
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
        thumbnail_url: None,
    }
}

fn artist(name: &str, browse_id: &str, subscribers: &str) -> ArtistCard {
    ArtistCard {
        name: name.to_owned(),
        browse_id: browse_id.to_owned(),
        subscriber_count: Some(subscribers.to_owned()),
        thumbnail_url: None,
    }
}

fn album(title: &str, browse_id: &str, artist: &str, year: &str) -> AlbumCard {
    AlbumCard {
        title: title.to_owned(),
        browse_id: browse_id.to_owned(),
        playlist_id: None,
        artist: artist.to_owned(),
        year: Some(year.to_owned()),
        thumbnail_url: None,
    }
}

fn playlist(title: &str, id: &str, author: &str, count: u32) -> PlaylistCard {
    PlaylistCard {
        title: title.to_owned(),
        id: id.to_owned(),
        author: author.to_owned(),
        count,
        thumbnail_url: None,
    }
}

/// The sectioned All layout of the fixture query (a best match, the
/// Songs column, and every shelf the layout carries).
fn fixture_search_page(query: &str) -> SearchPage {
    SearchPage {
        query: query.to_owned(),
        best_result: Some(BestResult {
            kind: BestResultKind::Song,
            title: "One More Time".to_owned(),
            subtitle: "Song • Daft Punk • 2001".to_owned(),
            id: "two".to_owned(),
            artist_browse_id: Some("UCdaftpunk".to_owned()),
            thumbnail_url: None,
        }),
        songs: vec![
            track("one", "Around the World", "Daft Punk", 428),
            track("two", "One More Time", "Daft Punk", 320),
            track(
                "three",
                "Harder, Better, Faster, Stronger",
                "Daft Punk",
                224,
            ),
            track("four", "Instant Crush", "Daft Punk", 337),
            track("five", "Get Lucky", "Daft Punk & Pharrell Williams", 369),
        ],
        artists: vec![
            artist("Daft Punk", "UCdaftpunk", "5.4M subscribers"),
            artist("Pharrell Williams", "UCpharrell", "12.1M subscribers"),
        ],
        albums: vec![
            album("Discovery", "MPREbdiscovery", "Daft Punk", "2001"),
            album("Random Access Memories", "MPREbram", "Daft Punk", "2013"),
        ],
        playlists: vec![
            playlist("This Is Daft Punk", "PLthisis", "YouTube Music", 32),
            playlist("Electronic focus", "PLelectronic", "FasTUBE user", 61),
        ],
        videos: vec![
            track("vidone", "Around the World (Video)", "Daft Punk", 0),
            track("vidtwo", "Get Lucky (Official Video)", "Daft Punk", 248),
        ],
    }
}

/// The app every snapshot drives: shell state only, fixtures injected.
/// The home feed rides along: with M5 the default page is the feed, and
/// the shell baselines show it (headless tests have no workers, so the
/// fixture data stands in for the fetch).
fn fixture_app() -> FastubeApp {
    let mut app = FastubeApp::for_tests();
    app.search_results = FilteredResults::Sections(Box::new(fixture_search_page("daft punk")));
    app.nav.search_text = "daft punk".into();
    app.prime_search("daft punk");
    app.home = Some(fixture_home_feed());
    app.playlists = vec![
        fastube_core::models::PlaylistSummary {
            id: "PL1".into(),
            title: "Evening drive".into(),
            count: 24,
            thumbnail_url: None,
        },
        fastube_core::models::PlaylistSummary {
            id: "PL2".into(),
            title: "Focus".into(),
            count: 61,
            thumbnail_url: None,
        },
    ];
    app.signed_in = true;
    app
}

fn snapshot_with(name: &str, size: [f32; 2], tune: impl FnOnce(&mut FastubeApp)) {
    let mut harness = egui_kittest::Harness::new_eframe(|cc| {
        // Same startup order as the real app: theme (fonts + icons)
        // before the first frame; OS font fallbacks off for
        // machine-independent text metrics.
        fastube_windows::theme::install(&cc.egui_ctx, false);
        let mut app = fixture_app();
        tune(&mut app);
        app
    });
    harness.set_size(egui::Vec2::new(size[0], size[1]));
    harness.run();
    harness.snapshot(name);
}

fn snapshot(name: &str, size: [f32; 2]) {
    snapshot_with(name, size, |_| {});
}

#[test]
fn shell_at_1280x800() {
    snapshot("shell_1280x800", [1280.0, 800.0]);
}

#[test]
fn shell_at_1920x1080() {
    snapshot("shell_1920x1080", [1920.0, 1080.0]);
}

#[test]
fn shell_at_680x720() {
    snapshot("shell_680x720", [680.0, 720.0]);
}

/// The collapsed rail (round-7 verdict): separator, squircle covers,
/// centred icons - no other snapshot exercises the rail.
#[test]
fn shell_with_collapsed_rail() {
    snapshot_with("shell_collapsed_rail_1280x800", [1280.0, 800.0], |app| {
        app.settings.set(|s| s.sidebar_collapsed = true);
    });
}

#[test]
fn shell_with_queue_drawer() {
    snapshot_with("shell_queue_drawer_1280x800", [1280.0, 800.0], |app| {
        app.settings.set(|s| s.drawer = Drawer::Queue);
        app.playback.play_all(
            vec![
                track("one", "Around the World", "Daft Punk", 428),
                track("two", "One More Time", "Daft Punk", 320),
                track("five", "Get Lucky", "Daft Punk", 369),
            ],
            0,
        );
    });
}

#[test]
fn shell_with_lyrics_drawer() {
    snapshot_with("shell_lyrics_drawer_1280x800", [1280.0, 800.0], |app| {
        app.settings.set(|s| s.drawer = Drawer::Lyrics);
    });
}

/// The signed-out home: the sign-in banner over the explore content
/// (moods tiles + new releases), the M5 spec's signed-out home.
#[test]
fn shell_home_signed_out_1280x800() {
    snapshot_with("shell_home_signed_out_1280x800", [1280.0, 800.0], |app| {
        app.signed_in = false;
        app.playlists.clear();
        app.moods = Some(vec![
            Mood {
                title: "Chill".into(),
                params: "p1".into(),
            },
            Mood {
                title: "Energy Boosters".into(),
                params: "p2".into(),
            },
            Mood {
                title: "Focus".into(),
                params: "p3".into(),
            },
            Mood {
                title: "Feel Good".into(),
                params: "p4".into(),
            },
        ]);
        app.new_releases = Some(vec![fastube_core::models::AlbumCard {
            title: "New Wave Classics".into(),
            browse_id: "MPREbnewrel".into(),
            playlist_id: None,
            artist: "The Synth Kids".into(),
            year: Some("2026".into()),
            thumbnail_url: None,
        }]);
    });
}

/// The All-layout search page with fixture data (no network): chips row,
/// the Best match card, the compact Songs column, and the shelves.
#[test]
fn shell_search_all_layout_1280x800() {
    snapshot_with("shell_search_all_layout_1280x800", [1280.0, 800.0], |app| {
        app.nav.route = fastube_windows::state::nav::Route::Search;
    });
}

/// The Songs chip's filtered list: the fixture page's songs as typed rows.
#[test]
fn shell_search_songs_filter_1280x800() {
    snapshot_with(
        "shell_search_songs_filter_1280x800",
        [1280.0, 800.0],
        |app| {
            let page = fixture_search_page("daft punk");
            app.search_filter = fastube_core::models::SearchFilter::Songs;
            app.search_results = FilteredResults::Tracks(page.songs);
            app.prime_search("daft punk");
            app.nav.route = fastube_windows::state::nav::Route::Search;
        },
    );
}

// --------------------------------------------------------------------------
// M5 pages: the album / artist / playlist / mood pages and the two feed
// pages, at 1280x800. Fixture data injected; no network.
// --------------------------------------------------------------------------

fn fixture_album_page() -> fastube_core::models::AlbumPage {
    fastube_core::models::AlbumPage {
        id: "MPREbdiscovery".into(),
        title: "Discovery".into(),
        artist: "Daft Punk".into(),
        artist_browse_id: Some("UCdaftpunk".into()),
        year: Some("2001".into()),
        subtitle: "Album".into(),
        second_subtitle: "5 songs, 25 minutes".into(),
        thumbnail_url: None,
        description: Some(
            "Discovery is the second studio album by Daft Punk, released in 2001.".to_owned(),
        ),
        tracks: vec![
            track_linked(
                "one",
                "One More Time",
                "Daft Punk",
                320,
                None,
                Some("UCdaftpunk"),
            ),
            track_linked(
                "two",
                "Aerodynamic",
                "Daft Punk",
                207,
                None,
                Some("UCdaftpunk"),
            ),
            track_linked(
                "three",
                "Digital Love",
                "Daft Punk",
                298,
                None,
                Some("UCdaftpunk"),
            ),
            track_linked(
                "four",
                "Harder, Better, Faster, Stronger",
                "Daft Punk",
                224,
                None,
                Some("UCdaftpunk"),
            ),
            track_linked(
                "five",
                "Crescendolls",
                "Daft Punk",
                211,
                None,
                Some("UCdaftpunk"),
            ),
        ],
    }
}

fn fixture_artist_page() -> fastube_core::models::ArtistPage {
    fastube_core::models::ArtistPage {
        channel_id: "UCdaftpunk".into(),
        name: "Daft Punk".into(),
        thumbnail_url: None,
        monthly_listeners: Some("31.9M monthly audience".into()),
        subscriber_count: Some("5.83M".into()),
        top_tracks: vec![
            track("five", "Get Lucky", "Daft Punk", 369),
            track("six", "Instant Crush", "Daft Punk", 337),
            track("seven", "Around the World", "Daft Punk", 428),
        ],
        shelves: vec![
            Shelf {
                title: "Albums".into(),
                items: vec![
                    card("MPREbdiscovery", CardKind::Album, "Discovery", "2001"),
                    card(
                        "MPREbram",
                        CardKind::Album,
                        "Random Access Memories",
                        "2013",
                    ),
                ],
            },
            Shelf {
                title: "Singles".into(),
                items: vec![card(
                    "MPREbsingle",
                    CardKind::Album,
                    "Instant Crush",
                    "Single • 2013",
                )],
            },
        ],
        about: Some("Daft Punk were a French electronic music duo formed in 1993.".to_owned()),
    }
}

fn fixture_playlist_page() -> fastube_core::models::PlaylistPage {
    fastube_core::models::PlaylistPage {
        id: "PLdrive".into(),
        title: "Evening drive".into(),
        author: "PixelAsh6".into(),
        author_browse_id: Some("UCowner".into()),
        subtitle: "Playlist".into(),
        second_subtitle: "3 songs, 14 minutes".into(),
        thumbnail_url: None,
        description: Some(
            "Late-night synth and city lights, sequenced for the drive home.".to_owned(),
        ),
        tracks: vec![
            track_of(
                "one",
                "Digital Love",
                "Daft Punk",
                298,
                Some("MPREbdiscovery"),
                Some("UCdaftpunk"),
                Some("Discovery"),
            ),
            track_of(
                "eight",
                "Nightcall",
                "Kavinsky",
                258,
                Some("MPREboutrun"),
                Some("UCkavinsky"),
                Some("OutRun"),
            ),
            // The table's blank-cell rule: a row worded no album keeps
            // its spacing with an empty cell.
            track_of(
                "nine",
                "Midnight City",
                "M83",
                244,
                None,
                Some("UCm83"),
                None,
            ),
        ],
    }
}

fn fixture_home_feed() -> HomeFeed {
    HomeFeed {
        shelves: vec![
            Shelf {
                title: "Song mixes".into(),
                items: vec![
                    card("mixone", CardKind::Track, "Chill mix", "Mix"),
                    card("mixtwo", CardKind::Track, "Energy mix", "Mix"),
                    card("mixthree", CardKind::Track, "Focus mix", "Mix"),
                ],
            },
            Shelf {
                title: "Recommended albums".into(),
                items: vec![
                    card(
                        "MPREbdiscovery",
                        CardKind::Album,
                        "Discovery",
                        "Daft Punk • 2001",
                    ),
                    card(
                        "MPREbram",
                        CardKind::Album,
                        "Random Access Memories",
                        "Daft Punk • 2013",
                    ),
                ],
            },
            Shelf {
                title: "Artists you like".into(),
                items: vec![
                    card("UCdaftpunk", CardKind::Artist, "Daft Punk", "5.83M"),
                    card("UCkavinsky", CardKind::Artist, "Kavinsky", "2.1M"),
                ],
            },
        ],
    }
}

/// The explore page: moods & genres tiles over the new-releases row.
#[test]
fn shell_explore_1280x800() {
    snapshot_with("shell_explore_1280x800", [1280.0, 800.0], |app| {
        app.moods = Some(vec![
            Mood {
                title: "Chill".into(),
                params: "p1".into(),
            },
            Mood {
                title: "Energy Boosters".into(),
                params: "p2".into(),
            },
            Mood {
                title: "Focus".into(),
                params: "p3".into(),
            },
            Mood {
                title: "Feel Good".into(),
                params: "p4".into(),
            },
            Mood {
                title: "Romance".into(),
                params: "p5".into(),
            },
            Mood {
                title: "Workout".into(),
                params: "p6".into(),
            },
            Mood {
                title: "Sleep".into(),
                params: "p7".into(),
            },
            Mood {
                title: "Party".into(),
                params: "p8".into(),
            },
        ]);
        app.new_releases = Some(vec![
            fastube_core::models::AlbumCard {
                title: "New Wave Classics".into(),
                browse_id: "MPREbnewrel".into(),
                playlist_id: None,
                artist: "The Synth Kids".into(),
                year: Some("2026".into()),
                thumbnail_url: None,
            },
            fastube_core::models::AlbumCard {
                title: "Midnight Drive".into(),
                browse_id: "MPREbdrive".into(),
                playlist_id: None,
                artist: "The Synth Kids".into(),
                year: Some("2026".into()),
                thumbnail_url: None,
            },
        ]);
        app.nav.route = fastube_windows::state::nav::Route::Explore;
    });
}

/// The album page: hero (cover, title, artist link, year, play disc)
/// over the numbered listing.
#[test]
fn shell_album_page_1280x800() {
    snapshot_with("shell_album_page_1280x800", [1280.0, 800.0], |app| {
        let page = fixture_album_page();
        app.pages.insert(
            page.id.clone(),
            fastube_windows::app::LoadedPage::Album(page),
        );
        app.nav.route = fastube_windows::state::nav::Route::Album("MPREbdiscovery".into());
    });
}

/// The artist page: round hero, Top songs, the discography shelves.
#[test]
fn shell_artist_page_1280x800() {
    snapshot_with("shell_artist_page_1280x800", [1280.0, 800.0], |app| {
        let page = fixture_artist_page();
        app.pages.insert(
            page.channel_id.clone(),
            fastube_windows::app::LoadedPage::Artist(page),
        );
        app.nav.route = fastube_windows::state::nav::Route::Artist("UCdaftpunk".into());
    });
}

/// The playlist page: hero plus rows, with the owned-playlist
/// management row (rename / two-step delete).
#[test]
fn shell_playlist_page_1280x800() {
    snapshot_with("shell_playlist_page_1280x800", [1280.0, 800.0], |app| {
        let page = fixture_playlist_page();
        app.pages.insert(
            page.id.clone(),
            fastube_windows::app::LoadedPage::Playlist(page),
        );
        app.nav.route = fastube_windows::state::nav::Route::Collection("PLdrive".into());
    });
}

/// The mood page: the mood tile's playlist list as a card grid.
#[test]
fn shell_mood_page_1280x800() {
    snapshot_with("shell_mood_page_1280x800", [1280.0, 800.0], |app| {
        app.mood_playlists.insert(
            "p1".into(),
            vec![
                fastube_core::models::PlaylistCard {
                    title: "Late night chill".into(),
                    id: "PLchill".into(),
                    author: "YouTube Music".into(),
                    count: 50,
                    thumbnail_url: None,
                },
                fastube_core::models::PlaylistCard {
                    title: "Deep focus".into(),
                    id: "PLfocus".into(),
                    author: "Study Vibes".into(),
                    count: 62,
                    thumbnail_url: None,
                },
            ],
        );
        app.nav.route = fastube_windows::state::nav::Route::Mood("p1".into(), "Chill".into());
    });
}
