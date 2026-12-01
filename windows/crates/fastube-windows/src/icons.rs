//! The interface's icon set: Lucide outlines (white strokes on
//! transparent), rasterized once per egui context with resvg and tinted
//! per use. The filled play/pause/skip variants are the same files
//! TubeFast shipped. The hearts are deliberately absent: FasTube has no
//! like button anywhere, add-to-playlist only.

use std::collections::HashMap;

/// Declares the icon enum: each variant carries its Lucide file name and
/// the SVG bytes embedded from `../assets/icons/`.
macro_rules! icons {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => $file:literal
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, PartialOrd, Ord)]
        $vis enum $name {
            $($(#[$variant_meta])* $variant,)*
        }

        impl $name {
            /// Every icon, in declaration order.
            $vis const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The Lucide file name (without extension).
            $vis const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $file,)*
                }
            }

            /// The icon's SVG, embedded from the assets directory.
            $vis const fn bytes(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(
                        concat!("../assets/icons/", $file, ".svg")
                    ),)*
                }
            }
        }
    };
}

icons! {
    /// Every icon the interface draws.
    pub enum Icon {
        Search => "search",
        Headphones => "headphones",
        RotateCw => "rotate-cw",
        House => "house",
        Compass => "compass",
        Library => "library",
        Settings => "settings",
        Play => "play",
        PlayFilled => "play-filled",
        Pause => "pause",
        PauseFilled => "pause-filled",
        SkipBack => "skip-back",
        SkipBackFilled => "skip-back-filled",
        SkipForward => "skip-forward",
        SkipForwardFilled => "skip-forward-filled",
        Shuffle => "shuffle",
        Repeat => "repeat",
        Repeat1 => "repeat-1",
        Volume => "volume",
        Volume1 => "volume-1",
        Volume2 => "volume-2",
        VolumeX => "volume-x",
        ListMusic => "list-music",
        Mic => "mic",
        Monitor => "monitor",
        Expand => "expand",
        Minimize => "minimize-2",
        Plus => "plus",
        CirclePlus => "circle-plus",
        Ellipsis => "ellipsis",
        X => "x",
        CircleX => "circle-x",
        ChevronLeft => "chevron-left",
        ChevronRight => "chevron-right",
        Music => "music",
        Loader => "loader-circle",
        User => "user",
        Menu => "menu",
        Clock => "clock",
    }
}

impl Icon {
    /// The tintable texture for this icon on `ctx`, rasterized on first
    /// use and cached in the context's memory (textures are per context,
    /// so the cache must be too). The SVGs draw white strokes, so egui's
    /// tint multiplication becomes the on-screen color.
    ///
    /// The render pass runs OUTSIDE egui's memory lock: `load_texture`
    /// reads context input, and calling it under `data_mut` would
    /// re-enter egui's memory RwLock and deadlock.
    fn texture(self, ctx: &egui::Context) -> egui::TextureHandle {
        let cache_id = egui::Id::unique("fastube-icons");
        let cached = ctx.data(|data| {
            data.get_temp::<IconCache>(cache_id)
                .and_then(|cache| cache.map.get(&self).cloned())
        });
        if let Some(texture) = cached {
            return texture;
        }
        let cache = Self::render_all(ctx);
        let texture = cache
            .map
            .get(&self)
            .cloned()
            .expect("the set renders every declared icon");
        ctx.data_mut(|data| data.insert_temp(cache_id, cache));
        texture
    }

    /// The icon at `size` points square, tinted `tint`, on `ctx`.
    pub fn image_in(
        self,
        ctx: &egui::Context,
        tint: egui::Color32,
        size: f32,
    ) -> egui::Image<'static> {
        let texture = self.texture(ctx);
        egui::Image::new(egui::load::SizedTexture::new(
            texture.id(),
            egui::Vec2::splat(size),
        ))
        .tint(tint)
    }

    /// Paints the icon centred in `rect`, sized `size`, tinted `tint`,
    /// without allocating space.
    pub fn paint_in(self, ui: &egui::Ui, rect: egui::Rect, size: f32, tint: egui::Color32) {
        let texture = self.texture(ui.ctx());
        egui::Image::new(egui::load::SizedTexture::new(
            texture.id(),
            egui::Vec2::splat(size),
        ))
        .tint(tint)
        .paint_at(
            ui,
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(size)),
        );
    }

    /// Renders every icon of the set once, into `ctx`.
    fn render_all(ctx: &egui::Context) -> IconCache {
        let mut map = HashMap::new();
        for icon in Self::ALL {
            let image = rasterize(icon.bytes(), ICON_TEX_SIZE);
            map.insert(
                *icon,
                ctx.load_texture(
                    format!("fastube-icon-{}", icon.name()),
                    image,
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        IconCache { map }
    }
}

/// The raster size every icon texture gets; LINEAR filtering scales it
/// down to the 14..36 point sizes the shell draws at.
const ICON_TEX_SIZE: u32 = 64;

/// Icon textures, held in egui's context memory (egui's memory wants
/// Clone; texture handles clone as cheap Arcs).
#[derive(Clone)]
struct IconCache {
    map: HashMap<Icon, egui::TextureHandle>,
}

/// Renders SVG bytes to a white-on-transparent egui image at `size` px.
/// Icons ship with `stroke="#ffffff"`, so tinting is a plain multiply.
pub fn rasterize(svg: &[u8], size: u32) -> egui::ColorImage {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default())
        .expect("embedded icon SVGs are static and valid");
    let svg_size = tree.size();
    let pixmap_size = size.max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixmap_size, pixmap_size)
        .expect("the icon pixmap size is fixed and nonzero");
    let scale = pixmap_size as f32 / svg_size.width().min(svg_size.height()).max(1.0);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny_skia stores premultiplied RGBA8; egui takes exactly that.
    egui::ColorImage::from_rgba_premultiplied(
        [pixmap.width() as usize, pixmap.height() as usize],
        pixmap.data(),
    )
}

/// Warms the icon cache (fonts and icons install together at startup).
pub fn install(ctx: &egui::Context) {
    let _ = Icon::Search.texture(ctx);
}
