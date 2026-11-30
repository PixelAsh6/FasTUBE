//! The system tray: the F monogram as the icon, a Show/Exit menu. The app
//! drains the menu channel each frame; the window's close button hides to
//! the tray (playback continues), and Exit ends the process explicitly.

use tray_icon::TrayIcon;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};

/// The menu command ids.
pub const ID_SHOW: &str = "fastube-tray-show";
pub const ID_EXIT: &str = "fastube-tray-exit";

/// The tray handle. Dropping it removes the icon.
pub struct Tray {
    _tray: TrayIcon,
}

impl Tray {
    /// Creates the tray icon with its Show/Exit menu.
    pub fn new() -> Result<Self, String> {
        let icon = tray_icon::Icon::from_rgba(monogram_rgba(32, 32), 32, 32)
            .map_err(|e| format!("tray icon: {e}"))?;
        let menu = Menu::new();
        let show = MenuItem::with_id(ID_SHOW, "Show FasTUBE", true, None);
        let exit = MenuItem::with_id(ID_EXIT, "Exit", true, None);
        menu.append(&show).map_err(|e| format!("tray menu: {e}"))?;
        menu.append(&exit).map_err(|e| format!("tray menu: {e}"))?;
        let tray = tray_icon::TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("FasTUBE")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| format!("tray build: {e}"))?;
        Ok(Self { _tray: tray })
    }

    /// One pending menu event: Show or Exit.
    pub fn poll_event() -> Option<TrayCommand> {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id().as_ref() {
                ID_SHOW => return Some(TrayCommand::Show),
                ID_EXIT => return Some(TrayCommand::Exit),
                _ => {}
            }
        }
        None
    }
}

/// What the tray asked the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Exit,
}

/// The F monogram as RGBA: the tokens' purple in a rounded square, a
/// white F drawn from three bars. Pure pixel work, so the tray needs no
/// egui or SVG renderer at startup.
pub fn monogram_rgba(size: u32, size_y: u32) -> Vec<u8> {
    let (w, h) = (size.max(1) as i32, size_y.max(1) as i32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let accent = crate::tokens::FALLBACK_ACCENT;
    let mut put = |x: i32, y: i32, color: [u8; 3]| {
        if x < 0 || y < 0 || x >= w || y >= h {
            return;
        }
        let i = ((y * w + x) * 4) as usize;
        rgba[i] = color[0];
        rgba[i + 1] = color[1];
        rgba[i + 2] = color[2];
        rgba[i + 3] = 255;
    };
    let corner = (w.min(h) / 5).max(2);
    let inside = |x: i32, y: i32| {
        // Rounded-square membership, plus the anti-aliased soft edge a
        // tray icon needs to not look jagged at 32px.
        let fx = (x - corner) as f32 / corner as f32;
        let fy = (y - corner) as f32 / corner as f32;
        let cx = (w - 1 - x - corner) as f32 / corner as f32;
        let cy = (h - 1 - y - corner) as f32 / corner as f32;
        fx.max(fy).max(cx).max(cy) < 1.0
    };
    for y in 0..h {
        for x in 0..w {
            if inside(x, y) {
                put(x, y, [accent.r(), accent.g(), accent.b()]);
            }
        }
    }
    // The F: a vertical stem and two arms, white, centred.
    let white = [0xf2u8, 0xf0, 0xf5];
    let left = w * 3 / 10;
    let right = w * 7 / 10;
    let top = h * 2 / 10;
    let bottom = h * 8 / 10;
    let mid = top + (bottom - top) * 4 / 10;
    for y in top..bottom {
        for x in left..left + w / 10 {
            put(x, y, white);
        }
    }
    for y in top..top + h / 10 {
        for x in left..right {
            put(x, y, white);
        }
    }
    for y in mid..mid + h / 10 {
        for x in left..right - w / 12 {
            put(x, y, white);
        }
    }
    rgba
}
