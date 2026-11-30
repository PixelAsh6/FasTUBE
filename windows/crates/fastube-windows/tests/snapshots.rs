//! Shell snapshot tests: the whole app at three window sizes, with a
//! fixture search result list and a fixture playlist (no network, no
//! workers, no audio). Snapshots land in `tests/snapshots/`. The M4.5
//! round adds the All-layout search page fixture.

use fastube_core::models::{
    AlbumCard, ArtistCard, BestResult, BestResultKind, FilteredResults, PlaylistCard, SearchPage,
    Track,
};
use fastube_windows::app::FastubeApp;
use fastube_windows::state::settings::Drawer;

fn track(id: &str, title: &str, author: &str, secs: u64) -> Track {
    Track {
        video_id: id.to_owned(),
        title: title.to_owned(),
        author: author.to_owned(),
        duration_secs: secs,
        thumbnail_url: None,
        is_music: true,
        is_episode: false,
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
fn fixture_app() -> FastubeApp {
    let mut app = FastubeApp::for_tests();
    app.search_results = FilteredResults::Sections(Box::new(fixture_search_page("daft punk")));
    app.nav.search_text = "daft punk".into();
    app.prime_search("daft punk");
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
