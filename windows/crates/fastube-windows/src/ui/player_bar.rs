//! The now-playing bar along the bottom of the window. Ported from
//! TubeFast's player bar (itself a Spotifast port), re-anchored on the
//! tokens and the M4.5 spec: a darker surface with the art tint bleeding
//! through, the transport centred (the center seek slider and its labels
//! are gone; the one seek strip docks directly above this bar), the
//! combined `1:14 / 2:27` time label in the right cluster, the volume
//! percent always visible, and the exclusive queue/lyrics drawer pair.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, UiBuilder, Vec2, pos2, vec2};

use crate::app::FastubeApp;
use crate::icons::Icon;
use crate::state::player::Repeat;
use crate::state::settings::Drawer;
use crate::theme;
use crate::tokens::TOKENS;
use crate::ui::components::slider::{SliderEvent, thin_slider};
use crate::util::format_duration_ms;

/// How much of the playing art's tint the bar's fill carries.
const TINT_STRENGTH: f32 = 0.12;
/// How long the bar takes to cross over to a new song's tint.
const TINT_FADE_SECONDS: f32 = 0.45;
/// The transport's button widths: icon buttons occupy icon size + 12; the
/// disc is 36.
const TRANSPORT_WIDTHS: [f32; 5] = [29.0, 30.0, 36.0, 30.0, 29.0];
const TRANSPORT_GAP: f32 = 10.0;

/// Stable widget ids: `Id::unique` mints a fresh id every pass, which
/// breaks egui's memory for drag previews, stored values, and value
/// animations. `Id::new` is deprecated in egui 0.37; `NULL.with(salt)`
/// is the stable constructor.
fn volume_slider_id() -> egui::Id {
    egui::Id::NULL.with("fastube-volume-slider")
}

fn volume_preview_id() -> egui::Id {
    egui::Id::NULL.with("fastube-volume-preview")
}

fn volume_restore_id() -> egui::Id {
    egui::Id::NULL.with("fastube-volume-restore")
}

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui) {
    let palette = app.palette();
    let tint = playing_art_tint(app);
    // The theme's bar surface: clearly darker than the content, with the
    // art tint bleeding through at low strength.
    let fill = eased_fill(ui.ctx(), palette.bar_surface, tint);
    egui::Panel::bottom("player-bar")
        .exact_size(TOKENS.layout.player_bar_height)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(16, 0)),
        )
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let width = rect.width();
            let side = (width * 0.3).clamp(180.0, 420.0);
            let cy = rect.center().y;
            let left = Rect::from_min_max(rect.min, pos2(rect.left() + side, rect.bottom()));
            let center = Rect::from_min_max(
                pos2(rect.left() + side, rect.top()),
                pos2(rect.right() - side, rect.bottom()),
            );

            // Each region is placed in an explicit band centred on the
            // bar's midline: egui's cross-axis centring is unreliable
            // across nested layouts of mixed heights.
            now_playing_block(app, ui, left);
            transport(app, ui, center);
            // The right cluster keeps the room its fixed children need
            // (five buttons, the percent, the combined time label), even
            // at the window's minimum width.
            let right_side = side.max(304.0);
            let right_band = Rect::from_min_size(
                pos2(rect.right() - right_side, cy - 15.0),
                vec2(right_side, 30.0),
            );
            let mut right_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(right_band)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            let transport_right = center.center().x + transport_width() / 2.0;
            extras(app, &mut right_ui, transport_right);
        });
}

/// The playing track's softened colour for the bar fill, once its artwork
/// landed in the store (the accent carries the extracted colour).
fn playing_art_tint(app: &FastubeApp) -> Option<Color32> {
    let id = app.current_video_id()?;
    app.covers.get(&id).map(|_| {
        let accent = app.accent();
        let [r, g, b, _] = accent.to_srgba_unmultiplied();
        let palette = app.palette();
        palette.tint_from_art([r, g, b])
    })
}

/// Ease the final fill's RGB toward the art tint. Untinted states keep the
/// base colour.
fn eased_fill(ctx: &egui::Context, base: Color32, tint: Option<Color32>) -> Color32 {
    let target = tint.map_or(base, |tint| theme::blend(base, tint, TINT_STRENGTH));
    // Color32 stores premultiplied RGB, so interpolate unmultiplied channels.
    let [r, g, b, _] = target.to_srgba_unmultiplied();
    let channel = |axis: &'static str, value: u8| {
        ctx.animate_value_with_time(
            egui::Id::NULL.with("fastube-player-bar-tint").with(axis),
            f32::from(value),
            TINT_FADE_SECONDS,
        )
        .round() as u8
    };
    let eased = [channel("r", r), channel("g", g), channel("b", b)];
    if eased == [r, g, b] {
        target
    } else {
        Color32::from_rgba_unmultiplied(eased[0], eased[1], eased[2], target.a())
    }
}

fn now_playing_block(app: &mut FastubeApp, ui: &mut egui::Ui, region: Rect) {
    let palette = app.palette();
    let cy = region.center().y;
    let cover_rect = Rect::from_min_size(pos2(region.left() + 4.0, cy - 28.0), Vec2::splat(56.0));

    let current = app.playback.current_track().cloned();
    let Some(track) = current else {
        // Nothing playing: a placeholder cover and two quiet lines.
        crate::cover::paint_cover(
            ui,
            &palette,
            &app.covers,
            None,
            cover_rect,
            f32::from(TOKENS.radius.card),
            Icon::Music,
        );
        let text_left = cover_rect.right() + 12.0;
        let text_rect = Rect::from_min_size(
            pos2(text_left, cy - 17.0),
            vec2((region.right() - text_left - 8.0).max(40.0), 34.0),
        );
        let mut text_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        text_ui.spacing_mut().item_spacing.y = 2.0;
        theme::text(
            &mut text_ui,
            "Nothing playing",
            theme::medium(14.0),
            palette.secondary,
        );
        theme::text(
            &mut text_ui,
            "Search a song to start",
            theme::regular(12.0),
            palette.dim,
        );
        return;
    };

    // The playing track's cover, its clickable title/artist lines, and the
    // add-to-playlist / more buttons (the dialogs are M5).
    crate::cover::paint_cover(
        ui,
        &palette,
        &app.covers,
        Some(track.video_id.as_str()),
        cover_rect,
        f32::from(TOKENS.radius.card),
        Icon::Music,
    );
    let text_left = cover_rect.right() + 12.0;
    let text_width = (region.right() - text_left - 4.0 * (18.0 + theme::ICON_BUTTON_PAD)).max(40.0);
    let text_rect = Rect::from_min_size(pos2(text_left, cy - 17.0), vec2(text_width, 34.0));
    let mut text_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    text_ui.spacing_mut().item_spacing.y = 2.0;
    theme::link(
        &mut text_ui,
        &track.title,
        theme::medium(14.0),
        palette.text,
    );
    theme::text(
        &mut text_ui,
        &track.author,
        theme::regular(12.0),
        palette.secondary,
    );
    let buttons_rect = Rect::from_min_max(
        pos2(text_rect.right() + 2.0, cy - 15.0),
        pos2(region.right() - 2.0, cy + 15.0),
    );
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .max_rect(buttons_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = 2.0;
    theme::icon_button(
        &mut buttons,
        Icon::Plus,
        16.0,
        palette.secondary,
        palette.text,
        "Add to playlist (coming in M5)",
    );
    theme::icon_button(
        &mut buttons,
        Icon::Ellipsis,
        16.0,
        palette.secondary,
        palette.text,
        "More",
    );
}

/// The transport's buttons from Shuffle to Repeat, centred in the bar.
/// The seek slider and its time labels are gone (the M4.5 spec): the one
/// seek strip docks directly above this bar, so the transport sits on
/// the bar's midline.
fn transport_width() -> f32 {
    TRANSPORT_WIDTHS.iter().sum::<f32>() + TRANSPORT_GAP * 4.0
}

fn transport(app: &mut FastubeApp, ui: &mut egui::Ui, region: Rect) {
    let palette = app.palette();
    let cy = region.center().y;
    let current = app.playback.current_track().cloned();
    let current_id = current.as_ref().map(|t| t.video_id.clone());
    let status = app.player.as_ref().map(|p| p.status());
    let enabled = current.is_some();
    let loading = current_id.as_deref().is_some_and(|id| app.is_resolving(id));
    let playing = status.as_ref().is_some_and(|s| s.playing && !loading);
    let shuffle = app.playback.shuffle;
    let repeat = app.playback.repeat;
    let dim = if enabled {
        palette.secondary
    } else {
        palette.dim
    };

    let widths = TRANSPORT_WIDTHS;
    let mut x = region.center().x - transport_width() / 2.0;
    let mut slot = |width: f32| {
        let rect = Rect::from_center_size(pos2(x + width / 2.0, cy), vec2(width, 36.0));
        x += width + TRANSPORT_GAP;
        rect
    };
    let centered = |ui: &mut egui::Ui, rect: Rect| {
        ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        )
    };

    let shuffle_color = if shuffle { palette.accent } else { dim };
    let mut cell = centered(ui, slot(widths[0]));
    let shuffle_button = theme::icon_button(
        &mut cell,
        Icon::Shuffle,
        17.0,
        shuffle_color,
        if shuffle {
            palette.accent_hover
        } else {
            palette.text
        },
        "Shuffle",
    );
    if shuffle_button.clicked() {
        app.playback.toggle_shuffle();
    }

    let mut cell = centered(ui, slot(widths[1]));
    if theme::icon_button(
        &mut cell,
        Icon::SkipBackFilled,
        18.0,
        dim,
        palette.text,
        "Previous",
    )
    .clicked()
        && let Some(previous) = app.playback.previous_index()
    {
        app.playback.current = Some(previous);
        app.start_current();
    }

    let disc = slot(widths[2]);
    if loading {
        let mut cell = centered(ui, disc);
        theme::circle_spinner(&mut cell, 36.0, palette.surface, palette.accent, "Loading");
    } else {
        let icon = if playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        };
        let mut cell = centered(ui, disc);
        let tip = if playing { "Pause" } else { "Play" };
        if theme::circle_button(
            &mut cell,
            icon,
            36.0,
            palette.accent,
            palette.accent_hover,
            palette.on_accent,
            tip,
        )
        .clicked()
        {
            // A drained sink replays the current track from zero.
            let restart = app
                .player
                .as_ref()
                .is_some_and(|p| p.drained() && !p.status().playing);
            if current_id.is_some() {
                if restart {
                    app.start_current();
                } else if let Some(player) = &mut app.player {
                    player.toggle();
                }
            } else {
                // Nothing queued: the first visible search row plays.
                let first = app.visible_songs().into_iter().next();
                if let Some(track) = first {
                    app.play_track(track);
                }
            }
        }
    }

    let mut cell = centered(ui, slot(widths[3]));
    if theme::icon_button(
        &mut cell,
        Icon::SkipForwardFilled,
        18.0,
        dim,
        palette.text,
        "Next",
    )
    .clicked()
        && let Some(current) = app.playback.current
        && let Some(next) = app.playback.advance_from(Some(current))
    {
        app.playback.current = Some(next);
        app.start_current();
    }

    let (repeat_icon, repeat_color, tip) = match repeat {
        Repeat::Off => (Icon::Repeat, dim, "Repeat"),
        Repeat::All => (Icon::Repeat, palette.accent, "Repeat on"),
        Repeat::One => (Icon::Repeat1, palette.accent, "Repeat one"),
    };
    let mut cell = centered(ui, slot(widths[4]));
    if theme::icon_button(
        &mut cell,
        repeat_icon,
        17.0,
        repeat_color,
        if repeat == Repeat::Off {
            palette.text
        } else {
            palette.accent_hover
        },
        tip,
    )
    .clicked()
    {
        app.playback.repeat = match app.playback.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }
}

/// Whether the drawer toggles have room beside the rest, keeping clear of
/// the transport.
fn extras(app: &mut FastubeApp, ui: &mut egui::Ui, transport_right: f32) {
    let palette = app.palette();
    ui.spacing_mut().item_spacing.x = 4.0;
    let shown = match ui.data(|data| data.get_temp::<f32>(volume_preview_id())) {
        Some(fraction) => (fraction * 100.0).round() as u8,
        None => (app.settings.get().volume * 100.0).round() as u8,
    };
    // The volume slider shrinks at narrow widths so nothing reaches the
    // transport; the percent label stays visible regardless (spec: it is
    // always there).
    let room = ui.max_rect().right() - transport_right;
    let btn = 18.0 + theme::ICON_BUTTON_PAD + 4.0;
    let label = 34.0;
    // The combined time label joins the cluster when there is room for
    // it; at the window's narrowest the five buttons, the percent, and
    // the slider win, and the label yields (it must never overlap the
    // transport).
    let time_label = 72.0;
    let fixed = btn * 5.0 + label + time_label + 5.0 * 4.0;
    let show_time = room >= fixed;
    let fixed_without_time = btn * 5.0 + label + 5.0 * 4.0;
    let volume_width =
        (room - fixed_without_time - if show_time { time_label } else { 0.0 }).clamp(24.0, 84.0);
    let muted = shown == 0;
    // Lyrics + queue: the exclusive drawer pair.
    let drawer = app.settings.get().drawer;
    if theme::icon_button(
        ui,
        Icon::Expand,
        18.0,
        palette.secondary,
        palette.text,
        "Full screen (coming in M6)",
    )
    .clicked()
    {
        // No-op in M4 (the fullscreen player is M6).
    }
    let queue_open = drawer == Drawer::Queue;
    if theme::icon_button(
        ui,
        Icon::ListMusic,
        18.0,
        if queue_open {
            palette.accent
        } else {
            palette.secondary
        },
        palette.text,
        "Queue",
    )
    .clicked()
    {
        app.settings.set(|s| {
            s.drawer = if s.drawer == Drawer::Queue {
                Drawer::None
            } else {
                Drawer::Queue
            };
        });
    }
    let lyrics_open = drawer == Drawer::Lyrics;
    if theme::icon_button(
        ui,
        Icon::Mic,
        18.0,
        if lyrics_open {
            palette.accent
        } else {
            palette.secondary
        },
        palette.text,
        "Lyrics (coming in M6)",
    )
    .clicked()
    {
        app.settings.set(|s| {
            s.drawer = if s.drawer == Drawer::Lyrics {
                Drawer::None
            } else {
                Drawer::Lyrics
            };
        });
    }
    theme::icon_button(
        ui,
        Icon::Monitor,
        18.0,
        palette.secondary,
        palette.text,
        "Devices (coming in M7)",
    );
    // The live percentage, right of the volume slider's slot: painted
    // first here so it ends up to the RIGHT of the slider (the row runs
    // right to left).
    theme::text(
        ui,
        format!("{shown}%"),
        theme::regular(11.5),
        palette.secondary,
    );
    match thin_slider(
        ui,
        &palette,
        volume_slider_id(),
        "Volume (%)",
        f32::from(shown) / 100.0,
        volume_width,
        Some(0.05),
    ) {
        SliderEvent::Dragging(value) => {
            ui.data_mut(|data| data.insert_temp(volume_preview_id(), value));
            if let Some(player) = &mut app.player {
                player.set_volume(value.clamp(0.0, 1.0));
            }
        }
        SliderEvent::Committed(value) => {
            ui.data_mut(|data| data.remove::<f32>(volume_preview_id()));
            let percent = value.clamp(0.0, 1.0);
            if let Some(player) = &mut app.player {
                player.set_volume(percent);
            }
            app.settings.set(|settings| settings.volume = percent);
        }
        SliderEvent::None => {}
    }
    let volume_icon = match shown {
        0 => Icon::VolumeX,
        1..=33 => Icon::Volume,
        34..=66 => Icon::Volume1,
        _ => Icon::Volume2,
    };
    if theme::icon_button(
        ui,
        volume_icon,
        18.0,
        palette.secondary,
        palette.text,
        if muted { "Unmute" } else { "Mute" },
    )
    .clicked()
        && let Some(player) = &mut app.player
    {
        if muted {
            let restore = ui
                .data(|data| data.get_temp::<f32>(volume_restore_id()))
                .unwrap_or(0.8);
            player.set_volume(restore);
            app.settings.set(|settings| settings.volume = restore);
        } else {
            ui.data_mut(|data| data.insert_temp(volume_restore_id(), app.settings.get().volume));
            player.set_volume(0.0);
            app.settings.set(|settings| settings.volume = 0.0);
        }
    }
    // The combined time label, left of the volume slider (the ytm-rs
    // position): `1:14 / 2:27`, elapsed over total. Inter's figures sit
    // on a fixed tabular grid, so the numbers do not wobble.
    let status = app.player.as_ref().map(|p| p.status());
    let position_ms = status
        .as_ref()
        .map(|s| s.position.as_millis() as u32)
        .unwrap_or(0);
    let duration_ms = status
        .as_ref()
        .and_then(|s| s.duration)
        .map(|d| d.as_millis() as u32)
        .unwrap_or(
            app.playback
                .current_track()
                .map_or(0, |t| (t.duration_secs * 1000) as u32),
        );
    let time_color = if app.playback.current_track().is_some() {
        palette.secondary
    } else {
        palette.dim
    };
    if show_time {
        theme::text(
            ui,
            format!(
                "{} / {}",
                format_duration_ms(position_ms),
                format_duration_ms(duration_ms)
            ),
            theme::regular(12.0),
            time_color,
        );
    }
}
