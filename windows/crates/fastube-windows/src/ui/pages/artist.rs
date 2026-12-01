//! The artist page: the full-width banner (the artist art maximized and
//! center-cropped to fill, never stretched, lightly blurred with a dark
//! overlay; the name and the subscriber line overlaid at the bottom
//! left) over the controls row (the round play disc + the Shuffle pill,
//! the hero's language), the Top songs rows and the discography shelves
//! (Albums, Singles) as card strips, then the About paragraph. The
//! banner's high-res art arrives as BannerArt; until then the stored
//! 224 cover stands in - a missing image never stretches, it falls back
//! to a flat wash.

use egui::{Rect, Vec2, pos2, vec2};

use fastube_core::models::Track;

use crate::app::{FastubeApp, LoadedPage, PageKind};
use crate::icons::Icon;
use crate::state::nav::Route;
use crate::state::player::PlayOrigin;
use crate::theme::{self, Palette};
use crate::ui::components::card_strip::shelf_strip;
use crate::ui::components::track_row::{handle_clicks, show_add_for, track_row};

use super::album::row_model;

/// The banner band's height.
const BANNER_HEIGHT: f32 = 240.0;
/// The banner's dark overlay (the spec's dark wash; the blur itself is
/// baked into the texture at fetch time).
const BANNER_OVERLAY: u8 = 96;
/// The controls row's play disc (the hero's diameter).
const DISC: f32 = 52.0;

pub fn show(app: &mut FastubeApp, ui: &mut egui::Ui, palette: &Palette) {
    let Route::Artist(id) = app.nav.route.clone() else {
        return;
    };
    app.ensure_page(&id, PageKind::Artist);
    let Some(LoadedPage::Artist(page)) = app.pages.get(&id).cloned() else {
        super::page_states::loading_or_missing(app, ui, palette, &id, "artist");
        return;
    };

    let origin = PlayOrigin::Artist(page.channel_id.clone());
    // The audience line: the subscriber count first (the spec's wording),
    // the monthly audience when the page words only that.
    let audience = page
        .subscriber_count
        .clone()
        .or_else(|| page.monthly_listeners.clone())
        .unwrap_or_default();

    draw_banner(app, ui, palette, &page.channel_id, &page.name, &audience);

    // The controls row under the banner: the round live play/pause disc
    // (no pill, no written Play/Pause text) with the Shuffle pill. The
    // disc spins only while its own collection's first track resolves
    // (the keep-playing swap).
    let playing = app
        .player
        .as_ref()
        .is_some_and(|player| player.status().playing);
    let is_target = app.playback.origin == origin;
    let busy = is_target
        && app
            .current_video_id()
            .is_some_and(|current| app.is_resolving(&current));
    let disc_rect = Rect::from_min_size(
        pos2(ui.cursor().left(), ui.cursor().top()),
        Vec2::splat(DISC),
    );
    let mut disc = ui.new_child(egui::UiBuilder::new().max_rect(disc_rect).layout(
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
    ));
    let play = if busy {
        theme::circle_spinner(
            &mut disc,
            DISC,
            palette.accent,
            palette.on_accent,
            "Loading",
        )
    } else {
        let icon = if is_target && playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        };
        let tip = if is_target && playing {
            "Pause"
        } else {
            "Play"
        };
        theme::circle_button(
            &mut disc,
            icon,
            DISC,
            palette.accent,
            palette.accent_hover,
            palette.on_accent,
            tip,
        )
    };
    ui.add_space(DISC);
    // The Shuffle pill sits beside the disc, sized to its label's worst
    // case (the pill paints centered in its slot).
    let pill_rect = Rect::from_min_max(
        pos2(disc_rect.right() + 14.0, disc_rect.center().y - 15.0),
        pos2(
            disc_rect.right() + 14.0 + 120.0,
            disc_rect.center().y + 15.0,
        ),
    );
    let mut pill = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(pill_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let shuffle = theme::pill_button(&mut pill, palette, "Shuffle", false);
    if play.clicked() {
        if is_target && playing {
            app.toggle_current_playback();
        } else {
            app.play_collection(origin.clone(), page.top_tracks.clone());
        }
    }
    if shuffle.clicked() {
        app.play_collection_shuffled(origin, page.top_tracks.clone());
    }

    ui.add_space(14.0);
    if !page.top_tracks.is_empty() {
        theme::section_title(ui, palette, "Top songs");
        ui.add_space(6.0);
        let show_add = show_add_for(app);
        for track in top_tracks(&page) {
            let clicks = track_row(
                ui,
                palette,
                &app.covers,
                row_model(app, &track, None, show_add),
            );
            handle_clicks(app, palette, clicks, &track);
            ui.add_space(2.0);
        }
        ui.add_space(12.0);
    }
    for shelf in &page.shelves {
        shelf_strip(app, ui, palette, &shelf.title, &shelf.items);
    }
    if let Some(about) = &page.about {
        ui.add_space(6.0);
        theme::section_title(ui, palette, "About");
        ui.add_space(4.0);
        theme::subtle(ui, palette, &ellipsize(about, 280));
    }
}

/// The banner band: the artist art maximized and center-cropped to
/// fill (scale-to-fill through a centered uv window - never stretched),
/// the dark overlay, and the name plus the subscriber line overlaid at
/// the bottom left. The blurred high-res texture is preferred; the
/// stored 224 cover stands in; no art at all paints a flat ambient wash
/// with the same overlay.
fn draw_banner(
    app: &mut FastubeApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    channel_id: &str,
    name: &str,
    audience: &str,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, BANNER_HEIGHT), egui::Sense::hover());
    let texture = app
        .banners
        .get(channel_id)
        .map(|texture| (texture.id(), texture.size()))
        .or_else(|| {
            app.covers
                .get(channel_id)
                .map(|texture| (texture.id(), texture.size()))
        });
    let tint_rgb = theme::ambient_tint_rgb(palette);
    match texture {
        Some((texture_id, size)) => {
            // Scale-to-fill: the uv window spans the texture's full x
            // range and its centered y band at the rect's aspect over
            // the texture's own, so the art covers the band and the
            // crop is centered (never stretched).
            let [tex_w, tex_h] = size;
            let texture_aspect = tex_w as f32 / (tex_h.max(1) as f32);
            let fraction = (rect.height() / rect.width().max(1.0) / texture_aspect).clamp(0.0, 1.0);
            let inset = (1.0 - fraction) / 2.0;
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, inset), egui::pos2(1.0, 1.0 - inset));
            egui::Image::new(egui::load::SizedTexture::new(texture_id, rect.size()))
                .uv(uv)
                .paint_at(ui, rect);
        }
        None => {
            // No art yet: the ambient wash stands in, the same glass the
            // heroes use.
            theme::paint_rounded_vertical_gradient(
                ui,
                rect,
                0.0,
                theme::ambient_gradient_stop(tint_rgb, 0.5, 70),
                theme::ambient_gradient_stop(tint_rgb, 0.14, 34),
            );
        }
    }
    ui.painter()
        .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(BANNER_OVERLAY));

    // The overlaid identity, bottom left.
    let text_left = rect.left() + 24.0;
    let name_bottom = rect.bottom() - 20.0;
    ui.painter().text(
        egui::pos2(text_left, name_bottom - 20.0),
        egui::Align2::LEFT_BOTTOM,
        name,
        theme::bold(30.0),
        palette.text,
    );
    if !audience.is_empty() {
        ui.painter().text(
            egui::pos2(text_left, name_bottom),
            egui::Align2::LEFT_BOTTOM,
            audience,
            theme::regular(13.0),
            palette.text.gamma_multiply(0.8),
        );
    }
}

/// The top tracks borrowed for the rows (the clone keeps the borrow
/// checker happy while `app` feeds them; a top-songs shelf is a few
/// dozen small rows).
fn top_tracks(page: &fastube_core::models::ArtistPage) -> Vec<Track> {
    page.top_tracks.clone()
}

/// Long about text folds to a paragraph-sized preview.
fn ellipsize(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max_chars).collect();
    format!("{cut}...")
}
