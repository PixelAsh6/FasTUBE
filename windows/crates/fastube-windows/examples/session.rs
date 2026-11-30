//! M3 spike: the sign-in lifecycle from the CLI.
//!
//! Usage:
//!   cargo run -p fastube-windows --example session -- signin
//!   cargo run -p fastube-windows --example session -- status
//!   cargo run -p fastube-windows --example session -- signout
//!   cargo run -p fastube-windows --example session -- library
//!   cargo run -p fastube-windows --example session -- resolve <video_id>
//!
//! - `signin` launches the fastube-signin child (a real Google login in a
//!   WebView2 window, typed by the user) and stores the captured cookie
//!   header in the vault. The machinery lives in the crate's `session`
//!   module since M4 - the same path the app's Sign in pill takes.
//! - `status` / `signout` report or clear the vault; cookie values are
//!   never printed, only masked lengths.
//! - `library` lists the signed-in user's playlists through InnerTube.
//! - `resolve` runs the yt-dlp ladder with the session cookie (a fake
//!   wire-up header when signed out) and verifies no cookie jar survives.
//!
//! The interactive step of `signin` needs the user at the keyboard; the
//! other subcommands run unattended.

use std::path::{Path, PathBuf};

use fastube_core::engine::Engine;
use fastube_core::session::{SecretStore, Session};
use fastube_windows::vault::Vault;

/// A well-formed but fake header for the wire-up test of `resolve` when
/// no real session is stored; not secret.
const WIREUP_COOKIE: &str = "SID=fake-wireup; SAPISID=fake-wireup; HSID=fake-wireup";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("signin") => signin(),
        Some("status") => status(),
        Some("signout") => signout(),
        Some("library") => library(),
        Some("resolve") => resolve(args.get(1).map(String::as_str)),
        _ => {
            eprintln!("usage: session <signin|status|signout|library|resolve <video_id>>");
            2
        }
    };
    std::process::exit(code);
}

/// Runs the sign-in child through the crate's shared session module (the
/// same path the app's Sign in pill takes) and reports the outcome.
fn signin() -> i32 {
    let profile = fastube_windows::session::webview_profile();
    println!(
        "opening the sign-in window (profile: {})",
        profile.display()
    );
    match fastube_windows::session::run_signin() {
        fastube_windows::session::SigninResult::Stored => {
            println!("stored");
            0
        }
        fastube_windows::session::SigninResult::Cancelled => {
            println!("cancelled");
            0
        }
        fastube_windows::session::SigninResult::Failed(why) => {
            println!("failed {why}");
            1
        }
    }
}

/// Vault contents, masked: lengths only, never the cookie itself.
fn status() -> i32 {
    match Vault::new().load() {
        Some(header) => {
            let sapisid = Session::new(&header).sapisid().is_some();
            println!(
                "signed in: cookie header {} chars, SAPISID {}",
                header.chars().count(),
                if sapisid { "yes" } else { "no" }
            );
            0
        }
        None => {
            println!("signed out");
            1
        }
    }
}

fn signout() -> i32 {
    let vault = Vault::new();
    let was = vault.load().is_some();
    vault.clear();
    if vault.load().is_none() {
        println!("{}", if was { "cleared" } else { "already signed out" });
        0
    } else {
        println!("failed clearing the vault");
        1
    }
}

/// The signed-in user's playlists via the authenticated browse.
fn library() -> i32 {
    let Some(header) = Vault::new().load() else {
        println!("signed out; run `session signin` first");
        return 1;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let result = runtime.block_on(async {
        let innertube = fastube_core::innertube::Innertube::new(reqwest::Client::new())
            .await
            .with_session(header);
        innertube.library_playlists().await
    });
    match result {
        Ok(playlists) => {
            if playlists.is_empty() {
                println!("no playlists returned (none created, or the session expired)");
            }
            for playlist in &playlists {
                println!("{}\t{}\t{}", playlist.id, playlist.title, playlist.count);
            }
            println!("{} playlists", playlists.len());
            0
        }
        Err(e) => {
            println!("failed library browse: {e}");
            1
        }
    }
}

/// Resolves a video through the engine with the session cookie (or the
/// fake wire-up header when signed out), then checks that no per-call
/// cookie jar was left in the data dir.
fn resolve(video_id: Option<&str>) -> i32 {
    let Some(video_id) = video_id else {
        eprintln!("usage: session resolve <video_id>");
        return 2;
    };
    let (mode, cookie) = match Vault::new().load() {
        Some(header) => ("vault session", header),
        None => (
            "wire-up fake cookie (no sign-in present)",
            WIREUP_COOKIE.to_owned(),
        ),
    };
    println!("mode: {mode}");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let result = runtime.block_on(async {
        let engine = Engine::open().await?;
        let resolved = engine.resolve_with_cookie(video_id, Some(&cookie)).await;
        resolved.map(|pair| (engine.data_dir().to_path_buf(), pair))
    });
    let (data_dir, (track, audio)) = match result {
        Ok(pair) => pair,
        // The engine error carries yt-dlp's own last stderr line.
        Err(e) => {
            println!("failed resolve: {e}");
            return 1;
        }
    };
    println!(
        "\"{}\" by {} ({} s), stream: {} @ {} kbps",
        track.title, track.author, track.duration_secs, audio.ext, audio.average_bitrate
    );
    match leftover_jars(&data_dir) {
        Ok(jars) if jars.is_empty() => {
            println!("no cookie jar left");
            0
        }
        Ok(jars) => {
            println!("failed {} cookie jar(s) left: {:?}", jars.len(), jars);
            1
        }
        Err(e) => {
            println!("failed scanning the data dir: {e}");
            1
        }
    }
}

fn leftover_jars(data_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut jars = Vec::new();
    for entry in std::fs::read_dir(data_dir)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("cookies-"))
        {
            jars.push(path);
        }
    }
    Ok(jars)
}
