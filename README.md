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
- One queue with drag to reorder, batch select, and song info on any row
- Downloads with lyrics, sleep timer, SponsorBlock skip, autoplay radio
- Ten-band equalizer, crossfeed, balance, playback speed and tempo with pitch
  keep, normalization, and crossfade settings

**Lyrics and looks**

- Karaoke-style synced lyrics, romanization and translation
- Thirty themes, from Apple Music to YouTube TV; custom accent and colors;
  light and dark; animated covers and backgrounds
- Fullscreen now playing built for the big screen, with the queue beside the
  lyrics

**Together**

- Group Control: share a link or QR, up to 16 people see the same queue and
  steer the same playback, avatars and all - on a relay you deploy to **your
  own** Cloudflare account from inside the app
- The host decides what the guests may do: add songs, control the playback,
  and whether the guests hear the music or follow it silently
- Guests can play the room on another device of theirs (play here), and the
  host can hand the room over from the phone
- Device control from a phone: the Android app (FasTUBE Metro) linked once
  mirrors this computer's queue, song and playhead, and steers it. The phone
  is listed under Play on, and can carry the sound
- Spotify playlist transfer, Last.fm and ListenBrainz scrobbling, Discord rich
  presence

**Desktop**

- One copy of the app, whatever launches it: a link or a second start hands
  over to the copy already running
- System-wide shortcuts (Shift+Up pauses, Shift+Left/Right change track), with
  a switch to hand the keys back to other apps
- A volume slider that always shows on the player bar, shrinking as the
  window narrows
- Tray, mini player, media keys, 20 languages, auto-updates, portable mode

## Installation

Windows x64. The [releases](https://github.com/PixelAsh6/FasTUBE/releases) page
has the current setup; the in-app updater keeps it current after that.

Run `fastube-setup-<version>.exe`. It installs to your user programs folder,
puts shortcuts down, registers the `fastube://` link that Group Control invites
use, and stays removable from Add/Remove Programs.

If the updater hits GitHub's rate limit (403s on a shared IP), a personal
access token in the `YTM_GITHUB_TOKEN` environment variable lifts it.

## Usage

| To... | Do this |
|---|---|
| Sign in | The profile button in the sidebar's foot |
| Start a group | Player bar > devices > Create Group; share the link or QR |
| Join one | Open the invite's `fastube://` link, or paste the room code |
| Put your relay up | Settings > Account > Cloudflare relay; needs a Workers-deploy token |
| Link a phone | With the relay up: the phone's FasTUBE > devices > Device control, with the relay address and the id from Settings > Account > Device control |
| Move to Spotify (or back) | Playlist > the share menu > transfer |
| Download songs | The Download button on any playlist or album |
| Scrobble | Settings > Services > Last.fm / ListenBrainz |
| Change the theme | Settings > Appearance; or import one as JSON |
| Sound shaping | Settings > Playback: EQ, crossfeed, tempo, crossfade |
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

### Device control from a phone

FasTUBE Metro, the Android companion app, links to this computer over the same
relay, once. From then on it mirrors the computer's queue, song and playhead,
and every control on the phone is a request to the computer, so the two never
play different songs; it finds the computer again by itself after a drop or a
restart. The linked phone shows up under Play on, on the computer: picked
there, the computer plays on silently and the phone carries the sound, until
an output is picked on either side. It leaves that list when its app is closed.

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
