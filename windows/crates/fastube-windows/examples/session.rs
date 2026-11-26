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
//!   header in the vault.
//! - `status` / `signout` report or clear the vault; cookie values are
//!   never printed, only masked lengths.
//! - `library` lists the signed-in user's playlists through InnerTube.
//! - `resolve` runs the yt-dlp ladder with the session cookie (a fake
//!   wire-up header when signed out) and verifies no cookie jar survives.
//!
//! The interactive step of `signin` needs the user at the keyboard; the
//! other subcommands run unattended.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastube_core::engine::Engine;
use fastube_core::session::{SecretStore, Session};
use fastube_windows::vault::Vault;

/// The profile the sign-in child browses with (kept separate from the
/// app's data so it can be deleted without touching downloads).
fn webview_profile() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("FasTUBE-rework")
        .join("webview-profile")
}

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

/// Locates the fastube-signin child next to this example (dev layout:
/// target/debug/fastube-signin.exe; installed layout: the same directory).
fn find_signin_child() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "fastube-signin.exe"
    } else {
        "fastube-signin"
    };
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    // Examples live in target/debug/examples/, bins one level up in
    // target/debug/; installed, everything sits in the same directory.
    for dir in [
        dir.to_path_buf(),
        dir.parent().map(Path::to_path_buf).unwrap_or_default(),
    ] {
        let candidate = dir.join(name);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let candidate = dir.parent()?.join(name);
    candidate.exists().then_some(candidate)
}

/// Runs the child, parses its last stdout line per the contract, and
/// stores the captured header in the vault. Prints `stored` on success.
fn signin() -> i32 {
    let Some(child) = find_signin_child() else {
        println!("failed fastube-signin not found next to the example; build the workspace first");
        return 1;
    };
    let profile = webview_profile();
    println!(
        "opening the sign-in window (profile: {})",
        profile.display()
    );
    let output = match Command::new(&child).arg("--profile").arg(&profile).output() {
        Ok(output) => output,
        Err(e) => {
            println!("failed spawning fastube-signin: {e}");
            return 1;
        }
    };
    let last_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(str::to_owned);
    match last_line.as_deref() {
        Some(line) if line.starts_with("cookie ") => {
            let header = line["cookie ".len()..].trim();
            if header.is_empty() {
                println!("failed empty cookie header");
                return 1;
            }
            let vault = Vault::new();
            vault.store(header);
            // Confirm the store actually persisted before claiming success.
            if vault.load().as_deref() == Some(header) {
                println!("stored");
                0
            } else {
                println!("failed vault verification");
                1
            }
        }
        Some("cancelled") => {
            println!("cancelled");
            0
        }
        Some(line) if line.starts_with("failed ") => {
            println!("{line}");
            1
        }
        _ => {
            println!("failed unexpected child exit ({})", output.status);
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
