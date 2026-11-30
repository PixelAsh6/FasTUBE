//! FasTUBE Windows app entry point: theme install, the tray, and the
//! eframe run loop (dark only, 1200x800 default, 760x480 minimum).

use fastube_windows::app::FastubeApp;
use fastube_windows::theme;
use fastube_windows::tokens::TOKENS;
use fastube_windows::tray;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FasTUBE")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([760.0, 480.0])
            // The M4.5 borderless shell: the title bar is drawn (merged
            // with the top bar); the seek strip rides the window's top
            // edge.
            .with_decorations(false)
            .with_icon(icon_data()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "FasTUBE",
        native,
        Box::new(|cc| {
            // Dark only (the tokens have no light theme in v1); fonts and
            // icons installed before the first frame.
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            theme::install(&cc.egui_ctx, false);
            Ok(Box::new(FastubeApp::new()))
        }),
    );
    if let Err(e) = result {
        eprintln!("FasTUBE failed to start: {e}");
        std::process::exit(1);
    }
}

/// The window icon: the F monogram, the same pixels the tray uses.
fn icon_data() -> egui::IconData {
    let rgba = tray::monogram_rgba(64, 64);
    egui::IconData {
        width: 64,
        height: 64,
        rgba,
    }
}

// The tokens module only needs compiling here to guarantee the parse
// happens once at startup (the LazyLock is first touched by the theme).
#[allow(dead_code)]
fn _tokens_warmup() {
    let _ = &*TOKENS;
}
