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
    /// The home feed (personalized under the session, public without).
    FetchHome,
    /// The explore page's moods and genres.
    FetchMoods,
    /// One mood's playlist list, by its browse params.
    FetchMoodPlaylists {
        params: String,
    },
    /// The new-releases album grid.
    FetchNewReleases,
    /// An album release page (hero plus the numbered listing).
    FetchAlbumPage {
        browse_id: String,
    },
    /// An artist page (hero, top songs, discography shelves).
    FetchArtistPage {
        browse_id: String,
    },
    /// A playlist page (hero plus tracks; signed-in opens the private
    /// account playlists too).
    FetchPlaylistPage {
        playlist_id: String,
    },
    /// Signed-in: create an account playlist, optionally seeding it with
    /// the track the add-to-playlist picker was opened from.
    CreatePlaylist {
        title: String,
        video_id: Option<String>,
    },
    /// Signed-in: add one track to a playlist.
    AddToPlaylist {
        playlist_id: String,
        video_id: String,
    },
    /// Signed-in, best-effort: rename an account playlist.
    RenamePlaylist {
        playlist_id: String,
        title: String,
    },
    /// Signed-in, best-effort: delete an account playlist.
    DeletePlaylist {
        playlist_id: String,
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
    HomeDone {
        feed: fastube_core::models::HomeFeed,
    },
    MoodsDone {
        moods: Vec<fastube_core::models::Mood>,
    },
    MoodPlaylistsDone {
        params: String,
        playlists: Vec<fastube_core::models::PlaylistCard>,
    },
    NewReleasesDone {
        albums: Vec<fastube_core::models::AlbumCard>,
    },
    AlbumPageDone {
        page: fastube_core::models::AlbumPage,
    },
    ArtistPageDone {
        page: fastube_core::models::ArtistPage,
    },
    PlaylistPageDone {
        page: fastube_core::models::PlaylistPage,
    },
    /// A playlist was created: the id is the new playlist's, the seed
    /// video the picker put in it (when any), the list refetches on
    /// arrival.
    PlaylistCreated { id: String, seeded: Option<String> },
    /// A playlist mutation landed (`added` names the video a successful
    /// add put in, so the picker can word its done state).
    PlaylistMutated {
        playlist_id: String,
        added: Option<String>,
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

/// The InnerTube client a session-scoped job runs on: the signed-in
/// client cached per cookie, or the shared anonymous client.
enum CatalogClient<'a> {
    Cached(&'a fastube_core::innertube::Innertube),
    Anon(tokio::sync::MutexGuard<'a, fastube_core::innertube::Innertube>),
}

impl std::ops::Deref for CatalogClient<'_> {
    type Target = fastube_core::innertube::Innertube;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Cached(client) => client,
            Self::Anon(guard) => guard,
        }
    }
}

/// The client for a catalog page fetch or a playlist mutation. The
/// signed-in client is built once per cookie (construction costs one
/// music.youtube.com page fetch, so the cache carries it across every
/// later job under the same session) and dropped when the session
/// changes; signed out the shared anonymous client answers. The build
/// and the borrow stay in separate statements: a match arm returning a
/// borrow while another mutates does not check under the borrow
/// checker's non-lexical regions.
async fn catalog_client<'a>(
    cookie: Option<&str>,
    cache: &'a mut Option<(String, fastube_core::innertube::Innertube)>,
    anon: &'a tokio::sync::Mutex<fastube_core::innertube::Innertube>,
    http: &reqwest::Client,
) -> CatalogClient<'a> {
    let Some(cookie) = cookie else {
        return CatalogClient::Anon(anon.lock().await);
    };
    let stale = !cache
        .as_ref()
        .is_some_and(|(built_for, _)| built_for == cookie);
    if stale {
        let fresh = fastube_core::innertube::Innertube::new(http.clone()).await;
        *cache = Some((cookie.to_owned(), fresh));
    }
    CatalogClient::Cached(
        &cache
            .as_ref()
            .map(|(_, client)| client)
            .expect("the cache entry is present"),
    )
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
        // Session-scoped browsing runs through the per-worker cached
        // client in `catalog_client`.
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
                // This worker's signed-in client, rebuilt only when the
                // session's cookie changes.
                let mut session_cache: Option<(String, fastube_core::innertube::Innertube)> = None;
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
                                let mut cache = session_cache.take();
                                let lists = {
                                    let client = catalog_client(
                                        cookie.as_deref(),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    match cookie {
                                        Some(_) => client.library_playlists().await,
                                        None => Err(fastube_core::Error::Innertube(
                                            "signed out; no playlist library".into(),
                                        )),
                                    }
                                };
                                session_cache = cache;
                                lists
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
                        Job::FetchHome => {
                            let result = rt.block_on(async {
                                let mut cache = session_cache.take();
                                let feed = {
                                    let client = catalog_client(
                                        cookie.as_deref(),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    client.browse_home().await
                                };
                                session_cache = cache;
                                feed
                            });
                            match result {
                                Ok(feed) => Msg::HomeDone { feed },
                                Err(e) => Msg::Failed {
                                    what: format!("home: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::FetchMoods => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.browse_moods().await
                            });
                            match result {
                                Ok(moods) => Msg::MoodsDone { moods },
                                Err(e) => Msg::Failed {
                                    what: format!("moods: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::FetchMoodPlaylists { params } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.browse_mood_playlists(&params).await
                            });
                            match result {
                                Ok(playlists) => Msg::MoodPlaylistsDone { params, playlists },
                                // The params ride the CollectionFailed id
                                // so the app releases the mood's spinner.
                                Err(e) => {
                                    tracing::warn!(params, "mood playlists fetch failed: {e}");
                                    Msg::CollectionFailed { browse_id: params }
                                }
                            }
                        }
                        Job::FetchNewReleases => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.browse_new_releases().await
                            });
                            match result {
                                Ok(albums) => Msg::NewReleasesDone { albums },
                                Err(e) => Msg::Failed {
                                    what: format!("new releases: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::FetchAlbumPage { browse_id } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.browse_album(&browse_id).await
                            });
                            match result {
                                Ok(page) => Msg::AlbumPageDone { page },
                                Err(e) => {
                                    tracing::warn!(browse_id, "album page fetch failed: {e}");
                                    Msg::CollectionFailed { browse_id }
                                }
                            }
                        }
                        Job::FetchArtistPage { browse_id } => {
                            let result = rt.block_on(async {
                                let client = innertube.lock().await;
                                client.browse_artist(&browse_id).await
                            });
                            match result {
                                Ok(page) => Msg::ArtistPageDone { page },
                                Err(e) => {
                                    tracing::warn!(browse_id, "artist page fetch failed: {e}");
                                    Msg::CollectionFailed { browse_id }
                                }
                            }
                        }
                        Job::FetchPlaylistPage { playlist_id } => {
                            let result = rt.block_on(async {
                                let mut cache = session_cache.take();
                                let page = {
                                    let client = catalog_client(
                                        cookie.as_deref(),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    client.browse_playlist(&playlist_id).await
                                };
                                session_cache = cache;
                                page
                            });
                            match result {
                                Ok(page) => Msg::PlaylistPageDone { page },
                                Err(e) => {
                                    tracing::warn!(playlist_id, "playlist page fetch failed: {e}");
                                    Msg::CollectionFailed {
                                        browse_id: playlist_id,
                                    }
                                }
                            }
                        }
                        Job::CreatePlaylist { title, video_id } => {
                            let result = rt.block_on(async {
                                let Some(header) = cookie.as_deref() else {
                                    return Err(fastube_core::Error::Innertube(
                                        "signed out; playlist creation needs a session".into(),
                                    ));
                                };
                                let mut cache = session_cache.take();
                                let created = {
                                    let client = catalog_client(
                                        Some(header),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    let created = client.create_playlist(&title).await?;
                                    if let Some(video_id) = &video_id {
                                        client.add_playlist_item(&created, video_id).await?;
                                    }
                                    created
                                };
                                session_cache = cache;
                                Ok((created, video_id.clone()))
                            });
                            match result {
                                Ok((id, seeded)) => Msg::PlaylistCreated { id, seeded },
                                Err(e) => Msg::Failed {
                                    what: format!("create playlist: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::AddToPlaylist {
                            playlist_id,
                            video_id,
                        } => {
                            let result = rt.block_on(async {
                                let Some(header) = cookie.as_deref() else {
                                    return Err(fastube_core::Error::Innertube(
                                        "signed out; adding needs a session".into(),
                                    ));
                                };
                                let mut cache = session_cache.take();
                                let done = {
                                    let client = catalog_client(
                                        Some(header),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    client.add_playlist_item(&playlist_id, &video_id).await
                                };
                                session_cache = cache;
                                done
                            });
                            match result {
                                Ok(()) => Msg::PlaylistMutated {
                                    playlist_id,
                                    added: Some(video_id),
                                },
                                Err(e) => Msg::Failed {
                                    what: format!("add to playlist: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::RenamePlaylist { playlist_id, title } => {
                            let result = rt.block_on(async {
                                let Some(header) = cookie.as_deref() else {
                                    return Err(fastube_core::Error::Innertube(
                                        "signed out; renaming needs a session".into(),
                                    ));
                                };
                                let mut cache = session_cache.take();
                                let done = {
                                    let client = catalog_client(
                                        Some(header),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    client.rename_playlist(&playlist_id, &title).await
                                };
                                session_cache = cache;
                                done
                            });
                            match result {
                                Ok(()) => Msg::PlaylistMutated {
                                    playlist_id,
                                    added: None,
                                },
                                Err(e) => Msg::Failed {
                                    what: format!("rename playlist: {e}"),
                                    video_id: None,
                                },
                            }
                        }
                        Job::DeletePlaylist { playlist_id } => {
                            let result = rt.block_on(async {
                                let Some(header) = cookie.as_deref() else {
                                    return Err(fastube_core::Error::Innertube(
                                        "signed out; deleting needs a session".into(),
                                    ));
                                };
                                let mut cache = session_cache.take();
                                let done = {
                                    let client = catalog_client(
                                        Some(header),
                                        &mut cache,
                                        &innertube,
                                        &playlist_http,
                                    )
                                    .await;
                                    client.delete_playlist(&playlist_id).await
                                };
                                session_cache = cache;
                                done
                            });
                            match result {
                                Ok(()) => Msg::PlaylistMutated {
                                    playlist_id,
                                    added: None,
                                },
                                Err(e) => Msg::Failed {
                                    what: format!("delete playlist: {e}"),
                                    video_id: None,
                                },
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
