//! Background jobs: search / resolve / artwork / playlists on worker
//! threads, results back to the UI thread over a channel. Ported from
//! TubeFast's jobs pattern onto the fastube engine and InnerTube client.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use fastube_core::engine::Engine;
use fastube_core::models::{FilteredResults, SearchFilter};

/// The job queue. The session cookie is read live from the shared cell, so
/// a sign-in mid-session applies to the next job without restarting
/// workers.
pub enum Job {
    Search {
        query: String,
        filter: SearchFilter,
    },
    Resolve {
        video_id: String,
    },
    FetchArt {
        video_id: String,
        url: String,
    },
    FetchPlaylists,
    /// An artist's top songs for the search card's play button (one
    /// catalog request; the artist page carries the listing).
    FetchArtistSongs {
        browse_id: String,
    },
    /// An album's track listing for the search card's play button.
    FetchAlbumTracks {
        browse_id: String,
    },
}

pub enum Msg {
    SearchDone {
        query: String,
        filter: SearchFilter,
        results: FilteredResults,
    },
    Resolved {
        video_id: String,
        stream_url: String,
    },
    Artwork {
        video_id: String,
        rgba: Vec<u8>,
        accent: [u8; 4],
    },
    PlaylistsDone {
        playlists: Vec<fastube_core::models::PlaylistSummary>,
    },
    ArtistSongs {
        browse_id: String,
        tracks: Vec<fastube_core::models::Track>,
    },
    AlbumTracks {
        browse_id: String,
        tracks: Vec<fastube_core::models::Track>,
    },
    /// An artist/album fetch failed: the card's spinner stops, no queue
    /// starts (its own variant because the generic Failed carries no
    /// browse id).
    CollectionFailed { browse_id: String },
    Failed {
        what: String,
        /// The video id the failed job was for, when there was one, so the
        /// caller can retry later (clears the pending marker).
        video_id: Option<String>,
    },
}

/// The session cookie, shared between the app (writer) and the workers
/// (readers). `None` = anonymous.
pub type SharedSession = Arc<Mutex<Option<String>>>;

pub struct Jobs {
    /// Taken and forgotten on Drop: the runtime's shutdown wait can block
    /// the UI thread at close while a worker is still draining a job.
    _rt: Option<tokio::runtime::Runtime>,
    job_tx: Sender<Job>,
    msg_rx: Receiver<Msg>,
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Disconnect the queue so the workers exit on their own, then skip
        // the runtime's shutdown wait entirely.
        drop(self.job_tx.clone());
        if let Some(rt) = self._rt.take() {
            std::mem::forget(rt);
        }
    }
}

impl Jobs {
    /// Starts the workers. `engine` is the shared resolve engine; `art_dir`
    /// is where cover JPEGs cache on disk.
    pub fn new(engine: Arc<Engine>, art_dir: PathBuf, session: SharedSession) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let (job_tx, job_rx) = channel::<Job>();
        let (msg_tx, msg_rx) = channel::<Msg>();
        // The anonymous InnerTube client for searches, bootstrapped once
        // and shared behind a mutex (Innertube itself is not Clone).
        // Playlist browsing needs a signed-in client instead: built per
        // job there, the way the M3 example does it (Innertube consumes
        // itself when a session attaches).
        let innertube = {
            let http = reqwest::Client::builder()
                .user_agent(concat!("FasTUBE/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("InnerTube http client");
            Arc::new(tokio::sync::Mutex::new(
                rt.block_on(fastube_core::innertube::Innertube::new(http)),
            ))
        };
        let client = Arc::new(
            reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("artwork http client"),
        );
        let playlist_http = reqwest::Client::builder()
            .user_agent(concat!("FasTUBE/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("playlist http client");

        let shared_rx = Arc::new(Mutex::new(job_rx));
        for _ in 0..2 {
            let job_rx = shared_rx.clone();
            let msg_tx = msg_tx.clone();
            let rt = rt.handle().clone();
            let engine = engine.clone();
            let innertube = innertube.clone();
            let session = session.clone();
            let client = client.clone();
            let art_dir = art_dir.clone();
            let playlist_http = playlist_http.clone();
            std::thread::spawn(move || {
                loop {
                    let job = {
                        let rx = job_rx.lock().expect("job queue lock");
                        rx.recv()
                    };
                    let Ok(job) = job else { break };
                    let cookie = session.lock().expect("session lock").clone();
                    let msg = match job {
                        Job::Search { query, filter } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.search_filtered(&query, filter).await
                            });
                            match result {
                                Ok(r) => Msg::SearchDone {
                                    query,
                                    filter,
                                    results: r,
                                },
                                Err(e) => Msg::Failed {
                                    what: format!("search: {e}"),
                                    video_id: None,
                                },
                            }
                        }

                        Job::Resolve { video_id } => {
                            match rt
                                .block_on(engine.resolve_with_cookie(&video_id, cookie.as_deref()))
                            {
                                Ok((_track, audio)) => Msg::Resolved {
                                    video_id,
                                    stream_url: audio.stream_url,
                                },
                                // The id rides along so the app releases
                                // the resolve's in-flight marker (a
                                // failed prefetch must not wedge the
                                // dedupe guard shut).
                                Err(e) => Msg::Failed {
                                    what: format!("resolve: {e}"),
                                    video_id: Some(video_id),
                                },
                            }
                        }
                        Job::FetchArt { video_id, url } => {
                            match fetch_art(&client, &art_dir, &video_id, &url) {
                                Ok(art) => Msg::Artwork {
                                    video_id,
                                    rgba: art.rgba,
                                    accent: art.accent,
                                },
                                Err(e) => Msg::Failed {
                                    what: format!("artwork: {e}"),
                                    video_id: Some(video_id),
                                },
                            }
                        }
                        Job::FetchPlaylists => {
                            let result = rt.block_on(async {
                                let http = playlist_http.clone();
                                let client = fastube_core::innertube::Innertube::new(http).await;
                                match cookie {
                                    Some(header) => {
                                        client.with_session(header).library_playlists().await
                                    }
                                    None => Err(fastube_core::Error::Innertube(
                                        "signed out; no playlist library".into(),
                                    )),
                                }
                            });
                            match result {
                                Ok(playlists) => Msg::PlaylistsDone { playlists },
                                Err(e) => Msg::Failed {
                                    what: format!("playlists: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::FetchArtistSongs { browse_id } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client
                                    .browse_artist(&browse_id)
                                    .await
                                    .map(|page| page.top_tracks)
                            });
                            match result {
                                Ok(tracks) => Msg::ArtistSongs { browse_id, tracks },
                                Err(e) => {
                                    tracing::warn!(browse_id, "artist fetch failed: {e}");
                                    Msg::CollectionFailed { browse_id }
                                }
                            }
                        }
                        Job::FetchAlbumTracks { browse_id } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client
                                    .browse_collection(&browse_id)
                                    .await
                                    .map(|page| page.tracks)
                            });
                            match result {
                                Ok(tracks) => Msg::AlbumTracks { browse_id, tracks },
                                Err(e) => {
                                    tracing::warn!(browse_id, "album fetch failed: {e}");
                                    Msg::CollectionFailed { browse_id }
                                }
                            }
                        }
                    };
                    let _ = msg_tx.send(msg);
                }
            });
        }
        Self {
            _rt: Some(rt),
            job_tx,
            msg_rx,
        }
    }

    pub fn send(&self, job: Job) {
        let _ = self.job_tx.send(job);
    }

    pub fn try_recv(&self) -> Option<Msg> {
        self.msg_rx.try_recv().ok()
    }
}

struct Artwork {
    rgba: Vec<u8>,
    accent: [u8; 4],
}

/// The cover candidates for one fetch: the parsed variant first, then
/// the image CDN's derived fallbacks (the square crop, the guaranteed
/// hqdefault) for /vi/ URLs. A variant that answers nothing no longer
/// starves the row - the next rung lands (the round-5 artwork fix).
fn art_url_candidates(video_id: &str, parsed: &str) -> Vec<String> {
    let mut out = vec![parsed.to_owned()];
    let vi = format!("https://i.ytimg.com/vi/{video_id}/");
    if parsed.starts_with(vi.as_str()) {
        for derived in [
            format!("{vi}w226-h226-l90-rj.jpg"),
            format!("{vi}hqdefault.jpg"),
        ] {
            if !out.contains(&derived) {
                out.push(derived);
            }
        }
    }
    out
}

/// The texture source and accent extraction every arrival path shares.
fn artwork_of(img: &image::DynamicImage) -> Artwork {
    let accent = crate::palette::extract::dominant_accent(img);
    let rgba = img
        .resize_exact(224, 224, image::imageops::FilterType::Triangle)
        .to_rgba8();
    Artwork {
        rgba: rgba.into_raw(),
        accent: [accent.r(), accent.g(), accent.b(), 255],
    }
}

/// Serves a cover: the disk copy from an earlier session first (no
/// network at all, and it heals a row whose fetch failed this session),
/// then the candidate ladder over the network. The first decode wins;
/// a network hit also caches its JPEG on disk.
fn fetch_art(
    client: &reqwest::blocking::Client,
    art_dir: &PathBuf,
    video_id: &str,
    url: &str,
) -> Result<Artwork, String> {
    let cached = art_dir.join(format!("{video_id}.jpg"));
    if let Ok(bytes) = std::fs::read(&cached)
        && let Ok(img) = image::load_from_memory(&bytes)
    {
        return Ok(artwork_of(&img));
    }

    let mut last_error = String::from("no cover variant answered");
    for candidate in art_url_candidates(video_id, url) {
        let bytes = match client
            .get(&candidate)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
        {
            Ok(bytes) => bytes,
            Err(e) => {
                last_error = format!("download failed for {candidate}: {e}");
                continue;
            }
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            last_error = format!("decode failed for {candidate}");
            continue;
        };

        // Disk copy for the art cache (and later milestones' OS
        // integrations).
        let _ = std::fs::create_dir_all(art_dir);
        let small = img.resize(300, 300, image::imageops::FilterType::CatmullRom);
        if let Err(e) = small.save_with_format(&cached, image::ImageFormat::Jpeg) {
            tracing::warn!(video_id, "art cache write failed: {e}");
        }
        return Ok(artwork_of(&img));
    }
    tracing::warn!(video_id, "artwork fetch failed: {last_error}");
    Err(last_error)
}
