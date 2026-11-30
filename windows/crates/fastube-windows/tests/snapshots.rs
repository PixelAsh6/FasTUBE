//! Shell snapshot tests: the whole app at three window sizes, with a
//! fixture search result list and a fixture playlist (no network, no
//! workers, no audio). Snapshots land in `tests/snapshots/`.

use fastube_core::models::Track;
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

/// The app every snapshot drives: shell state only, fixtures injected.
fn fixture_app() -> FastubeApp {
    let mut app = FastubeApp::for_tests();
    app.search_results.songs = vec![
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
    ];
    app.nav.search_text = "daft punk".into();
    app.prime_search("daft punk");
    app.playlists = vec![
        fastube_core::models::PlaylistSummary {
            id: "PL1".into(),
            title: "Evening drive".into(),
            count: 24,
        },
        fastube_core::models::PlaylistSummary {
            id: "PL2".into(),
            title: "Focus".into(),
            count: 61,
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
