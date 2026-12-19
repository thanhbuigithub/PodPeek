//! The icon in the system tray. A left or right click opens the card.

use std::sync::OnceLock;

use windows::core::{w, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::canvas::{Canvas, Color, Graphics, Rect, Shape, Surface};

/// Sent to the window when the mouse does something on the icon.
pub const CALLBACK: u32 = WM_APP + 1;

/// The message Explorer sends to every window when it has (re)started.
pub fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

#[derive(Clone, PartialEq)]
pub struct Look {
    pub connected: bool,
    pub dark_taskbar: bool,
    pub tip: String,
}

pub struct Tray {
    window: HWND,
    icon: HICON,
    shown: Option<Look>,
}

impl Tray {
    pub fn new(window: HWND) -> Tray {
        Tray { window, icon: HICON::default(), shown: None }
    }

    /// Adds or updates the icon. Explorer may not be ready right after sign-in, so call this again later if needed.
    pub fn show(&mut self, graphics: &Graphics, look: Look) {
        if self.shown.as_ref() == Some(&look) {
            return;
        }
        let Ok(icon) = draw_icon(graphics, &look) else { return };
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = icon;
        let room = data.szTip.len() - 1;
        for (slot, unit) in data.szTip[..room].iter_mut().zip(look.tip.encode_utf16()) {
            *slot = unit;
        }
        unsafe {
            // Windows can say that the icon is gone, or that adding it failed, while it is still there. Adding it
            // again fails then.
            if Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() || Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                self.shown = Some(look);
            }
            let _ = DestroyIcon(self.icon);
        }
        self.icon = icon;
    }

    /// Explorer restarted, so the icon has to be shown again.
    pub fn forget(&mut self) {
        self.shown = None;
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.window, uID: 1, ..Default::default() }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            let _ = DestroyIcon(self.icon);
        }
    }
}

fn draw_icon(graphics: &Graphics, look: &Look) -> Result<HICON> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let mut surface = Surface::new(graphics)?;
    surface.draw(graphics, size, size, size as f32 / 16.0, |c| draw_earbud(c, look))?;
    unsafe {
        // The alpha channel decides what is visible, but Windows still wants a mask.
        let blank = vec![0u8; (size * size) as usize];
        let mask = CreateBitmap(size, size, 1, 1, Some(blank.as_ptr().cast()));
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: surface.bitmap(),
            ..Default::default()
        });
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Solid with a green dot while connected, dimmed otherwise. The frame is 16 x 16.
fn draw_earbud(c: &mut Canvas, look: &Look) {
    let base = if look.dark_taskbar { Color(0xFFFFFFFF) } else { Color(0xFF1C1C1E) };
    let color = if look.connected { base } else { base.with_alpha(0.59) };
    c.fill(Shape::Ellipse { x: 7.2, y: 4.8, rx: 4.64, ry: 4.16 }, color);
    c.fill(Shape::rounded(Rect::new(8.0, 5.12, 3.52, 10.24), 1.76), color);
    if look.connected {
        c.fill(Shape::circle(3.04, 12.64, 2.72), Color(0xFF30D158));
    }
}
