# FasTUBE for Android + Wear OS - how to do it

A brief for an agent picking up the phone app and its watch companion. It says what
the work is, where it stands, what to do next, and what must not be broken.

**This file is the entry point.** Read it, then the two documents it names.

| Document | What it holds |
|---|---|
| `~/.claude/plans/ok-so-im-trying-humming-stonebraker.md` | The approved plan: every phase, what each must deliver, the exit criteria |
| `D:\Dev\FasTUBE\.claude\bitchord-surgery-map.md` | The code-level map: which files to cut, which to keep, in what order |
| `TODO.md` (section "Android + Wear OS stage") | The phase checklist with what is done |

## What this is

The Windows app (`windows/`) is a fork of [grapedjuice/ytm-rs](https://github.com/grapedjuice/ytm-rs):
Rust + egui, done and released as v1.0.0.

The phone app is the same route: a fork of
[kushagrasinghx/BitChord](https://github.com/kushagrasinghx/BitChord) v1.10 (Kotlin 2.3.20,
Jetpack Compose, GPL-3.0), reshaped into FasTUBE. The watch app is BitChord's Wear OS
module, which becomes its own project.

Both live in the repo:

```
android/    the phone app (app/), plus the Gradle root
wear-os/    the watch app, its own Gradle project
```

The Windows app and the phone app are one product: same look, same Group Control rooms
(they join each other), same brand.

## Where it stands (2026-12-05)

Done:

- **Phase 0** - toolchain on this machine: JDK 17 at `C:\Apps\EclipseAdoptium.Temurin.17.JDK`,
  SDK Platform 37.0, build-tools 34/35/36, NDK 27.2.12479018, CMake 3.22.1, emulator +
  API 36 google_apis image. The AVD `Fastube_Phone` still needs creating.
- **Phase 1** - BitChord v1.10 imported (5 chunk commits, tree hashes verified against
  upstream), the watch module split into `wear-os/` (commit 75f332ce), the folder split
  done (`settings.gradle.kts` includes `:app` + `:wearos`, `:tv` dropped).
- **Phase 1.4** - first green build: `assembleDevDebug` for phone and watch both succeed
  (8m50s). Baseline tests: 1340 run, 17 failures, all pre-existing upstream gaps
  (`LocaleStringsTest` locale completeness), 1 skipped.
- **Phase 2 cut 4a** - BitChord's own "Listen Together" cut out (commit ac0034bb): 21 files
  deleted, ~70 `PlaybackService` sites and the seams out, 2428 orphaned string keys out
  across all locales. Gates green: 1268 unit tests with only the 17 pre-existing failures,
  shared 133 + sharedUi 114 green, both APKs build. `QrCode.kt` + zxing are KEPT for the
  FasTUBE Group Control QR in Phase 5.

The branch is `feat/android` (in `D:\Dev\FasTUBE`, a separate worktree - do not touch the
Windows worktree `D:\Dev\Fastube final version\FasTUBE`). Reference upstream:
`android/upstream-v1.10` = 75f332ce.

## What to do next

**Phase 2, cut 4e: likes.** Follow the surgery map's "Cut 4e" section exactly - it lists
the files, the seams and the string keys. Same contract as 4a:

- Cut on stock identifiers. The rename runs LAST, over the reduced tree.
- After the cut: unit tests run, the shared modules' tests are green, both APKs build.
  The 17 `LocaleStringsTest` failures are the baseline - no new ones.
- `tools/upstream-rename.py` exists for the final rename (see "Cut 4b sources" in the map
  for how upstream fixes get ported). Do not rename before the cuts are done.

Then 4b sources, 4c discord, 4d drive, 4f presence, fonts + icons (Inter + Lucide), and
the rename last.

**Phase 3** - emulator smoke (no sign-in while auto mode is on).
**Phase 4** - a restyle branch toward the Windows look, then the user's verdict.
**Phase 5** - Group Control: port the Windows jam protocol to Kotlin (host, listener,
remote). The Windows side is the reference: `windows/src/jam.rs` (the wire), `windows/src/ui/jam.rs`
(the UI), `server/` (the relay). The QR stays from 4a.
**Phase 6** - the watch library browser (playlists, albums, artists): new work, the watch
has 4 routes and no browser.
**Phase 7** - real devices (auto mode OFF; note the phone model + Android version).
**Phase 8** - release: keystore + secrets (see `android/keystore.properties.example`), CI
android jobs, the Automix models rehosted, README.

## Rules that hold everywhere

- **No heart, no like button** anywhere - phone, notification, widgets, watch, TV. The
  backend rating call stays (the Spotify import needs it). Android Auto's liked-songs
  browse tree stays: that is playlist sync, not a button.
- **No BitChord upstream endpoints**: its updater, Automix model downloads, presence ping,
  add-on attestation and party server are all repointed or removed. The party server goes
  entirely (BitChord's protocol is replaced by ours).
- **Apple SF Pro fonts and SF Symbols icons are out**: Inter + Lucide instead.
- **Keep the GPL-3.0 licence** and the upstream credit. FasTUBE is GPL-3.0 like the Windows
  side, and both credit BitChord and ytm-rs.
- **Conventional commits**, PixelAsh6 identity, no AI attribution lines, no em-dashes.
- **The gates before every push**: the unit tests green (no new failures beyond the 17),
  both APKs building, and the shared-module tests (shared 133 + sharedUi 114). The
  Android build is slow (8m50s for both APKs) - plan for it, do not start it twice.
- **Secrets never in the repo**: `keystore.properties` is gitignored, the example file
  holds placeholders only.

## The Windows side, for parity

The phone app must look and behave like the Windows one. These are the reference points:

| What | Where |
|---|---|
| The look, the themes, the colours | `windows/src/preset.rs`, `windows/assets/themes/` |
| The player bar, the queue drawer, the lyrics pane | `windows/src/ui/shell.rs`, `windows/src/ui/nowplaying.rs` |
| Group Control (the protocol) | `windows/src/jam.rs` |
| Group Control (the UI) | `windows/src/ui/jam.rs` |
| The relay (Cloudflare Worker) | `server/` - one Durable Object per room |

The relay is shared: an Android client joins the same rooms as a Windows one, over the
same worker, with the same wire format. Changes to the wire happen on both sides.

## Gotchas already paid for

- The Gradle wrapper is 8.11.1; `android/local.properties` is gitignored and holds `sdk.dir`.
- `native/ffmpeg/build.sh` and `native/onnxruntime/build.sh` still point at two
  `REPO` paths upstream of the FasTUBE root: only matters when regenerating
  `libffmpegJNI.so` or the onnx AAR, and then they need `/android` appended.
- The phone APK embeds the watch APK and installs it. Both must share the applicationId
  and the signing key.
- Sign-in is a WebView cookie capture (no OAuth client id) - that is why the fork works.
- The webview's Linux dependency is `libjavascriptcoregtk-4.1-dev` (it bit the Windows
  side's unix build probe too).
