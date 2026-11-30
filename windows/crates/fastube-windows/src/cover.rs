//! Cover-art store: textures keyed by video id, fed by the jobs thread
//! (Msg::Artwork), painted by the cover painter. A bounded map drops the
//! oldest covers when the budget is exceeded. Ported from TubeFast.

use egui::TextureHandle;
use std::collections::HashMap;

use crate::icons::Icon;
use crate::theme::Palette;

/// Textures kept alive before the oldest is dropped.
const BUDGET: usize = 512;

#[derive(Default)]
pub struct CoverStore {
    map: HashMap<String, TextureHandle>,
    /// The dominant colour the artwork job extracted, by id (the dynamic
    /// accent feeds from here when the track turns current, whenever the
    /// art landed - before or after the click).
    accents: HashMap<String, [u8; 3]>,
    /// Oldest first, for eviction.
    order: Vec<String>,
    /// Requests already in flight, so a page does not re-fetch every frame.
    pending: std::collections::HashSet<String>,
}

impl CoverStore {
    pub fn insert(
        &mut self,
        ctx: &egui::Context,
        video_id: String,
        image: egui::ColorImage,
        accent: [u8; 3],
    ) {
        let texture = ctx.load_texture(video_id.clone(), image, egui::TextureOptions::LINEAR);
        if !self.map.contains_key(&video_id) {
            self.order.push(video_id.clone());
        }
        self.map.insert(video_id.clone(), texture);
        self.accents.insert(video_id.clone(), accent);
        self.pending.remove(&video_id);
        while self.order.len() > BUDGET {
            let oldest = self.order.remove(0);
            self.map.remove(&oldest);
            self.accents.remove(&oldest);
        }
    }

    pub fn get(&self, video_id: &str) -> Option<&TextureHandle> {
        self.map.get(video_id)
    }

    /// Whether the artwork for `video_id` is already stored: callers
    /// check this before queueing a fetch, so a resolve never
    /// re-downloads art the store holds.
    pub fn has(&self, video_id: &str) -> bool {
        self.map.contains_key(video_id)
    }

    /// The dominant colour extracted for this artwork, when its cover
    /// landed.
    pub fn accent_of(&self, video_id: &str) -> Option<[u8; 3]> {
        self.accents.get(video_id).copied()
    }

    pub fn is_pending(&self, video_id: &str) -> bool {
        self.pending.contains(video_id)
    }

    /// Marks a fetch in flight unless one already is.
    pub fn mark_pending(&mut self, video_id: &str) -> bool {
        self.pending.insert(video_id.to_owned())
    }

    pub fn clear_pending(&mut self, video_id: &str) {
        self.pending.remove(video_id);
    }
}

/// Paints a cover in `rect`: the stored texture if we have it, otherwise
/// the placeholder (surface fill + centred fallback icon).
pub fn paint_cover(
    ui: &egui::Ui,
    palette: &Palette,
    covers: &CoverStore,
    video_id: Option<&str>,
    rect: egui::Rect,
    radius: f32,
    fallback: Icon,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let corner = egui::CornerRadius::same(radius.min(127.0) as u8);
    let texture = video_id.and_then(|id| covers.get(id));
    match texture {
        Some(texture) => {
            egui::Image::new(egui::load::SizedTexture::new(texture.id(), rect.size()))
                .corner_radius(corner)
                .paint_at(ui, rect);
        }
        None => {
            let painter = ui.painter();
            painter.rect_filled(rect, corner, palette.surface_hover);
            let icon_size = (rect.width() * 0.42).clamp(12.0, 64.0);
            crate::theme::paint_icon(ui, fallback, rect, icon_size, palette.dim);
        }
    }
}

/// The art cache directory: `<data>/FasTUBE-rework/cache/art`.
pub fn art_dir() -> std::path::PathBuf {
    crate::state::settings::data_dir()
        .map(|d| d.join("cache").join("art"))
        .unwrap_or_else(std::env::temp_dir)
}

/// Deletes the disk art cache (the settings page's cache-management
/// button). Textures already in memory keep showing until the session
/// ends; later fetches refill the directory on demand.
pub fn clear_art_dir() {
    if let Err(e) = std::fs::remove_dir_all(art_dir())
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("art cache clear failed: {e}");
    }
}
