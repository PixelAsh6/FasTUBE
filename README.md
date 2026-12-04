# FasTUBE

<p align="center">
  <img src="windows/assets/icon/icon.png" alt="FasTUBE" width="128">
</p>

A YouTube Music desktop experience for Windows, in a fast native app: group
listening on your own relay, lyrics that sing along, thirty themes, and a queue
you can actually shape. No Electron, no browser inside.

**FasTUBE is a fork of [grapedjuice/ytm-rs](https://github.com/grapedjuice/ytm-rs).**
Everything good in here started there - the app, the look, the plumbing. FasTUBE
is that project shaped onto Windows and our own design; see
[A fork of ytm-rs](#a-fork-of-ytm-rs) for exactly what changed.

## Badges

![License](https://img.shields.io/badge/license-GPL--3.0-blue) ![Platform](https://img.shields.io/badge/platform-Windows-blue) ![Made with Rust](https://img.shields.io/badge/made%20with-Rust-orange)

## Screenshots

| | |
|---|---|
| ![Home](docs/readme/home.jpg) | ![Now playing](docs/readme/hero.jpg) |
| ![Group Control](docs/readme/listen-together.jpg) | ![Themes](docs/readme/settings-themes.jpg) |

## Features

**Listening**

- Home, search, explore, library, playlists - the whole YouTube Music surface
- A queue with three sections (Now playing / In queue / Next up), drag to
  reorder within and across sections, batch select, history mode
- Downloads with lyrics, sleep timer, SponsorBlock skip, autoplay radio
- Ten-band equalizer, crossfeed, balance, playback speed and tempo with pitch
  keep, normalization, crossfade and a Smart fade that muffles out and opens up
- Four transition styles (Normal, Gapless, Crossfade, Smart fade) with a
  keep-playing swap: the next song is ready before this one ends
- A thumbs-down on the player bar: dislike a song, and the room moves on

**Lyrics and looks**

- Karaoke-style synced lyrics, romanization and translation with a skip list
  for languages you already speak - the list takes effect on the song you're
  on, not just the next one
- Thirty themes, from Apple Music to YouTube TV; custom accent and colors;
  light and dark; animated covers and backgrounds
- Fullscreen now playing built for the big screen, with the queue beside the
  lyrics
- A visualizer behind the player bar, drawn in the theme's own colours

**Together**

- Group Control: share a link or QR, up to 16 people see the same queue and
  steer the same playback, avatars and all - on a relay you deploy to **your
  own** Cloudflare account from inside the app
- The host decides what the guests may do: add songs, control the playback,
  and whether the guests hear the music or follow it silently
- Spotify playlist transfer, Last.fm and ListenBrainz scrobbling, Discord rich
  presence

**Desktop**

- One copy of the app, whatever launches it: a link or a second start hands
  over to the copy already running
- System-wide shortcuts (Shift+arrows by default), with a switch to hand the
  keys back to other apps
- Pin two output devices and jump between them from anywhere
- Tray, mini player, media keys, 20 languages, auto-updates, portable mode

## Installation

Windows x64. The [releases](https://github.com/PixelAsh6/FasTUBE/releases) page
has the current setup and portable zip; the in-app updater keeps it current
after that.

**Setup** - run `fastube-setup-<version>.exe`. Installs to your user programs
folder, puts shortcuts down, registers the `fastube://` link that Group
Control invites use, and stays removable from Add/Remove Programs.

**Portable** - unzip `fastube-portable-<version>.zip` anywhere and run
`fastube.exe`. While `portable.txt` sits next to it, settings and caches live
in a `data` folder beside it, and updates install into that same folder.
Delete the file to use the normal `%APPDATA%\fastube` location instead.

If the updater hits GitHub's rate limit (403s on a shared IP), a personal
access token in the `YTM_GITHUB_TOKEN` environment variable lifts it.

## Usage

| To... | Do this |
|---|---|
| Sign in | The profile button in the sidebar's foot |
| Start a group | Player bar > devices > Create Group; share the link or QR |
| Join one | Open the invite's `fastube://` link, or paste the room code |
| Put your relay up | Settings > Account > Cloudflare relay; needs a Workers-deploy token |
| Move to Spotify (or back) | Playlist > the share menu > transfer |
| Download songs | The Download button on any playlist or album |
| Scrobble | Settings > Services > Last.fm / ListenBrainz |
| Change the theme | Settings > Appearance; or import one as JSON |
| Sound shaping | Settings > Playback: EQ, crossfeed, tempo, transition style |
| Shortcuts | Settings > Keyboard shortcuts; the system-wide ones have an off switch |

## Building from source

Windows with the MSVC toolchain:

```
git clone https://github.com/PixelAsh6/FasTUBE
cd FasTUBE/windows
cargo build --release
```

The exe lands in `target/release`. Tests, clippy and licenses run like CI
does: `cargo test --locked`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo deny check licenses`.

### Group Control relay

The relay is the Cloudflare Worker in `server/`. Inside the app it deploys
itself to the user's own Cloudflare account (Settings > Account > Cloudflare
relay); for development, `npx wrangler dev --local` in `server/` and
`YTM_JAM_SERVER=ws://127.0.0.1:8787`. The relay carries queue metadata and
controls, never audio.

There is no relay of ours: Group Control needs one, and the app has to put up
your own first (Settings > Account > Cloudflare relay). It takes a Cloudflare
API token with the Workers edit permission, and the workers.dev address it
gets is remembered for the next start.

## Notes

- FasTUBE is an unofficial client: it speaks YouTube Music's own web API,
  which can change under it at any time.
- Signing in opens a temporary browser window to YouTube's own page; the
  app never sees the password.
- The first song of a session takes a few seconds longer to start.
- Lyric providers other than YouTube's own can be down without the app
  being broken.
- The group relay sees queue metadata for the rooms it carries - one more
  reason it runs on your account, not ours.

## License

GPL-3.0, see [LICENSE](LICENSE).

## Acknowledgements

- **[grapedjuice/ytm-rs](https://github.com/grapedjuice/ytm-rs)** - the app
  FasTUBE forks, and the design everything here inherits. The look, the
  layout, the feel: that's the original project's work.
- egui, eframe and epaint - the UI
- rodio and Symphonia - the audio
- The YouTube Music web API, as spoken by the unofficial-client community
- Better Lyrics - background ideas and theme inspiration
- SongRec - song recognition
- The theme creators behind the bundled presets
- Inter and the other bundled fonts (SIL OFL), Lucide icons

## Status

Windows: release candidate. Android and Wear OS: not started.
