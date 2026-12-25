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

// So a native dialog (Save as) can be owned by one of our windows: an unowned
// dialog opens behind an always-on-top pin.
#[cfg(windows)]
impl raw_window_handle::HasWindowHandle for Hwnd {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let hwnd = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::Win32WindowHandle::new(hwnd);
        // SAFETY: the window outlives the dialog, which is modal to it.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }
}

#[cfg(windows)]
impl raw_window_handle::HasDisplayHandle for Hwnd {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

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
            (GetWindowRect(self.0 as _, &mut r) != 0).then_some([
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
            ])
        }
        #[cfg(not(windows))]
        None
    }

    /// Keep the window's pixel size when it moves onto a monitor with other scaling.
    ///
    /// Windows asks the app to rescale (WM_GETDPISCALEDSIZE, WM_DPICHANGED) and winit
    /// does. A pin or the overlay shows a screenshot pixel for pixel, so rescaling only
    /// blurs it, and resizing it back while it's dragged across the edge made it
    /// flicker. Answering "same size" and skipping the change keeps it as it is; egui
    /// keeps drawing at the scaling the window opened with.
    pub fn keep_size_on_dpi_change(self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::Shell::SetWindowSubclass;
            SetWindowSubclass(self.0 as _, Some(keep_size_proc), 1, 0);
        }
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

    /// A native right-click menu at the mouse; `None` items are separators.
    /// Returns the index of the item picked. Windows draws it as its own popup, so
    /// unlike an egui menu it isn't cut off by a small window (a zoomed-out pin).
    /// `None` when nothing was picked, or off Windows.
    pub fn popup_menu(self, items: &[Option<&str>]) -> Option<usize> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW,
                SetForegroundWindow, TrackPopupMenu, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY,
                TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
            };
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            for (i, item) in items.iter().enumerate() {
                match item {
                    // Ids start at 1: 0 means "nothing picked".
                    Some(text) => {
                        let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
                        AppendMenuW(menu, MF_STRING, i + 1, w.as_ptr());
                    }
                    None => {
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    }
                }
            }
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without this, clicking elsewhere wouldn't close the menu.
            SetForegroundWindow(self.0 as _);
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                at.x,
                at.y,
                0,
                self.0 as _,
                std::ptr::null(),
            );
            PostMessageW(self.0 as _, WM_NULL, 0, 0);
            DestroyMenu(menu);
            (picked > 0).then(|| picked as usize - 1)
        }
        #[cfg(not(windows))]
        {
            let _ = items;
            None
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn keep_size_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::Foundation::{RECT, SIZE};
    use windows_sys::Win32::UI::Shell::DefSubclassProc;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    const WM_DPICHANGED: u32 = 0x02E0;
    const WM_GETDPISCALEDSIZE: u32 = 0x02E4;
    match msg {
        WM_GETDPISCALEDSIZE => {
            // The size for the new scaling: the same as now.
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut r) != 0 && lparam != 0 {
                let size = lparam as *mut SIZE;
                (*size).cx = r.right - r.left;
                (*size).cy = r.bottom - r.top;
                return 1;
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => 0, // handled: don't rescale
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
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
        Placement {
            hwnd,
            rect,
            checks: 0,
        }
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
