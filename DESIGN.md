# FasTUBE design

The design system, for anyone porting the app or making a theme for it. The
system itself is **ytm-rs's** - grapedjuice designed the app FasTUBE forks,
and every token below is that design, documented. FasTUBE's changes ride on
it rather than replace it.

FasTUBE looks are JSON files: `windows/assets/themes/presets/*.json`, bundled
into the binary at build time and importable from Settings > Appearance. A
theme is one [`Preset`]; this file walks its sections as the token reference.

## One accent, sampled from the music

A theme names an accent three ways: `"cover"` (sampled from the album art),
`"system"` (the Windows accent colour, else the art's), or a fixed `#rrggbb`.
The sampled pair comes from the cover's dominant colours: top two
hue-distinct vivid colours, a grey cover falling back to a lightened accent.
Nearly everything colored takes the accent; backgrounds tint toward it.

## Background

`background` paints behind everything, and a theme picks its mode:

- `accent_gradient`: the accent, darkened, as a slow gradient
- `solid`: one `#rrggbb` under a `scrim` when the art wants attention
- art modes: blurred and moving with the album cover, the visualizer
  behind the player bar, video stills on sung lines

## Chrome

The frame the pages sit in - everything the theme answers for at the window
level: the player bar's height, radius and margin (it floats, pill-shaped
past half its height), where the progress line sits and its colour,
the sidebar's treatment (`glass` or solid), page background behaviour.

## Glass

Surfaces that show the page blurred through them. A theme can frost each one
independently: `top_bar`, the floating `bar`, `menu`, `search` and its
`search_drop`, `toast`, `dialog`, tabs, switches, the card's play button, the
now playing title card. Each is `[blur, alpha, tint]` or nothing (solid
fallback). Blur runs through a shader when the platform has it, with a
painted fallback everywhere else.

## Radii and spacing

Cards `card_radius` (default 8), thumbnails `thumb_radius` (5), panels 14,
the search box and its dropdown near-pill (21). The player bar's radius is
its own. Page gutter and list row height are fixed by the layout, not themed.

## Text

Inter (SIL OFL 1.1), subset to regular / semibold / extra bold - those three
weights are the whole voice: regular for content, semibold for titles and
buttons, extra bold only for the now playing headline. Sizes come off the
theme (`now_playing.title_px` 28 and `artist_px` 17 in the classic preset);
everything else keys off egui's scaled body size. `text_dim` is the theme's
quiet text colour.

## Lyrics

`lyrics` styles the karaoke view: line size in rem, the transition timings
(opacity ~0.2 s, blur ~0.35 s), the active-line treatment, per-word or
per-line fill, romanization and translation sizing as a fraction of the
line (`deco_scale`), and the weight override. Lines sweep and blur between
states; instrumental breaks shrink and dim.

## Covers

`cover`: corner radius (12), the drop shadow's strength and blur, the zoom
on hover, and the shape (circle for artists, squircle for everything else).

## Making a theme

Copy any bundled preset and edit: `id` must be unique, `name` shows in
Settings, `creators` and `blurb` credit and describe. Every field above is
live - reload through Settings > Appearance > import. `windows/src/preset.rs`
is the schema (each struct documents its fields), and the defaults in code
are the classic preset's.

[`Preset`]: windows/src/preset.rs
