//! Placing our windows in physical desktop pixels.
//!
//! egui/winit position windows in points, and with monitors at different scaling
//! (e.g. a laptop at 150 % next to a monitor at 100 %) a point means something
//! different on each one. The capture overlay spans every monitor and a pin must
//! appear exactly where it was captured, so on Windows we place them in pixels.

use eframe::egui;

/// A window of ours, as Windows knows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hwnd(isize);

impl Hwnd {
    /// The native window being created.
    pub fn of(cc: &eframe::CreationContext) -> Option<Hwnd> {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(h) => Some(Hwnd(h.hwnd.get())),
                _ => None,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = cc;
            None
        }
    }

    /// Move (and with `size`, resize) the window; pixels, top-left of its frame.
    pub fn place(self, x: i32, y: i32, size: Option<(i32, i32)>) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            };
            let (w, h) = size.unwrap_or((0, 0));
            let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
            if size.is_none() {
                flags |= SWP_NOSIZE;
            }
            SetWindowPos(self.0 as _, std::ptr::null_mut(), x, y, w, h, flags);
        }
        #[cfg(not(windows))]
        let _ = (x, y, size);
    }

    /// Left, top, width, height in pixels.
    pub fn rect(self) -> Option<[i32; 4]> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::RECT;
            use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
            let mut r: RECT = std::mem::zeroed();
            (GetWindowRect(self.0 as _, &mut r) != 0)
                .then_some([r.left, r.top, r.right - r.left, r.bottom - r.top])
        }
        #[cfg(not(windows))]
        None
    }

    /// Windows fades/zooms new windows in; the overlay must replace the screen at once.
    pub fn no_open_animation(self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
            };
            let on: i32 = 1;
            DwmSetWindowAttribute(
                self.0 as _,
                DWMWA_TRANSITIONS_FORCEDISABLED as _,
                &on as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

/// Keeps a window at a pixel rectangle while it settles: moving onto a monitor
/// with other scaling makes Windows (and winit) resize it once.
pub struct Placement {
    hwnd: Hwnd,
    rect: [i32; 4],
    checks: u32,
}

impl Placement {
    pub fn new(hwnd: Hwnd, rect: [i32; 4]) -> Self {
        hwnd.place(rect[0], rect[1], Some((rect[2], rect[3])));
        Placement { hwnd, rect, checks: 0 }
    }

    /// Call each frame; puts the window back if it moved during the first frames.
    pub fn frame(&mut self, ctx: &egui::Context) {
        if self.checks >= 20 {
            return;
        }
        self.checks += 1;
        if self.hwnd.rect().is_some_and(|r| r != self.rect) {
            let [x, y, w, h] = self.rect;
            self.hwnd.place(x, y, Some((w, h)));
        }
        ctx.request_repaint();
    }
}
