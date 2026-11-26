//! M2 spike: resolve a video id through the engine and play it audibly on
//! the default output for N seconds (default 15).
//!
//! Usage:
//!   cargo run -p fastube-windows --example play -- <video_id> [seconds]
//!
//! Set FASTUBE_COOKIE="name=value; ..." to exercise the M3 cookie hook; the
//! resolve then runs with a per-call Netscape jar that is deleted afterwards.

use std::sync::Arc;
use std::time::{Duration, Instant};

use fastube_core::engine::Engine;
use fastube_core::http_source::HttpReader;
use rodio::{Decoder, OutputStreamBuilder, Sink};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(video_id) = args.first() else {
        eprintln!("usage: play <video_id> [seconds]");
        std::process::exit(2);
    };
    let seconds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(15);

    let engine = match Engine::open().await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("engine open failed: {e}");
            std::process::exit(1);
        }
    };
    let tools = engine.tool_status();
    println!(
        "yt-dlp: {} (downloaded now: {}, version: {})",
        tools.ytdlp_path.display(),
        tools.ytdlp_downloaded_now,
        tools.ytdlp_version.as_deref().unwrap_or("existing"),
    );
    println!(
        "js runtime: {}",
        tools
            .qjs_path
            .as_ref()
            .map(|p| format!("quickjs:{}", p.display()))
            .unwrap_or_else(|| "yt-dlp default".into()),
    );

    let cookie = std::env::var("FASTUBE_COOKIE").ok();
    let resolve_started = Instant::now();
    let (track, audio) = match engine
        .resolve_with_cookie(video_id, cookie.as_deref())
        .await
    {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("resolve failed after {:?}: {e}", resolve_started.elapsed());
            std::process::exit(1);
        }
    };
    println!(
        "resolved in {:?}: \"{}\" by {} ({}s)",
        resolve_started.elapsed(),
        track.title,
        track.author,
        track.duration_secs,
    );
    println!(
        "stream: ext={} bitrate={} url={}..{}",
        audio.ext,
        audio.average_bitrate,
        &audio.stream_url[..audio.stream_url.len().min(60)],
        audio.stream_url.len(),
    );

    // Decode + play on a plain thread: reqwest's blocking client builds an
    // internal runtime and must not be created inside the tokio context.
    let url = audio.stream_url.clone();
    let handle = std::thread::spawn(move || play(&url, seconds));
    match handle.join() {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            eprintln!("playback failed: {e}");
            std::process::exit(1);
        }
        Err(_) => {
            eprintln!("playback thread panicked");
            std::process::exit(1);
        }
    }
    println!("done: played ~{seconds}s of \"{}\"", track.title);
}

/// Streams the URL through the byte-range reader into symphonia (via rodio's
/// decoder) and plays it on the default output, stopping after `seconds`.
fn play(url: &str, seconds: u64) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = Arc::new(
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()?,
    );
    let reader = HttpReader::new(client, url);
    let source = Decoder::new(std::io::BufReader::with_capacity(64 * 1024, reader))?;
    let stream = OutputStreamBuilder::open_default_stream()?;
    let sink = Sink::connect_new(stream.mixer());
    sink.append(source);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline && !sink.empty() {
        std::thread::sleep(Duration::from_millis(100));
    }
    sink.stop();
    drop(sink);
    drop(stream);
    Ok(())
}
