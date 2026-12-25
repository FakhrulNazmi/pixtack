//! Grabbing the monitors and opening the editor window (also for a file or a tall image).

use super::*;

/// Where the mouse is, in the same desktop coordinates xcap uses.
pub(super) fn cursor_position() -> Option<(i32, i32)> {
    // device_query can panic without a display server; never let that stop a capture.
    std::panic::catch_unwind(|| {
        use device_query::{DeviceQuery, DeviceState};
        DeviceState::new().get_mouse().coords
    })
    .ok()
}

/// One monitor inside the capture.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Screen {
    /// Where it is in the capture image (pixels).
    pub(super) px: Rect,
    /// Its rectangle in xcap's desktop units (pixels on Windows, points on macOS).
    pub(super) units: [i32; 4],
    /// Desktop units to egui points on this monitor.
    pub(super) to_points: f32,
}

/// Every monitor, captured into one image laid out like the desktop.
pub(super) struct Capture {
    pub(super) shot: Shot,
    /// On-screen windows in capture pixels, front-most first.
    pub(super) windows: Vec<Rect>,
    /// The monitors in capture pixels (the gaps between them are dark).
    pub(super) screens: Vec<Screen>,
    /// The image's top-left in desktop units.
    pub(super) desktop: (i32, i32),
    /// Desktop units per capture pixel (1 on Windows; points per pixel on macOS).
    pub(super) unit: f32,
    /// The overlay window: x, y, width, height in desktop units.
    pub(super) area: [i32; 4],
    /// Where the mouse was at capture time, in capture pixels.
    pub(super) cursor: Option<Pos2>,
}

/// The dark shown where no monitor is (between monitors of different sizes).
pub(super) const GAP: [u8; 4] = [24, 24, 24, 255];

/// One monitor's capture, before joining.
pub(super) struct Part<'a> {
    pub(super) rgba: &'a [u8],
    pub(super) width: u32,
    pub(super) height: u32,
    /// Its rectangle in desktop units.
    pub(super) units: [i32; 4],
    pub(super) to_points: f32,
}

/// Lay the monitors' images out like the desktop, in one image (gaps are dark).
/// Also returns where each monitor ended up, and capture pixels per desktop unit.
pub(super) fn join_monitors(parts: &[Part]) -> (Shot, Vec<Screen>, f32) {
    // macOS reports monitors in points; its images are pixels.
    let ratio = parts
        .first()
        .map_or(1.0, |p| p.width as f32 / p.units[2].max(1) as f32);
    let left = parts.iter().map(|p| p.units[0]).min().unwrap_or(0);
    let top = parts.iter().map(|p| p.units[1]).min().unwrap_or(0);
    let right = parts
        .iter()
        .map(|p| p.units[0] + p.units[2])
        .max()
        .unwrap_or(0);
    let bottom = parts
        .iter()
        .map(|p| p.units[1] + p.units[3])
        .max()
        .unwrap_or(0);
    let to_px = |v: i32| (v as f32 * ratio).round() as i64;
    let (width, height) = (
        to_px(right - left).max(1) as u32,
        to_px(bottom - top).max(1) as u32,
    );

    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..width as usize * height as usize {
        rgba.extend_from_slice(&GAP);
    }
    let mut screens = Vec::new();
    for p in parts {
        let (ox, oy) = (to_px(p.units[0] - left), to_px(p.units[1] - top));
        let (iw, ih) = (p.width as i64, p.height as i64);
        let cw = iw.min(width as i64 - ox).max(0) as usize;
        for row in 0..ih.min(height as i64 - oy).max(0) {
            let src = (row * iw) as usize * 4;
            let dst = (((oy + row) * width as i64 + ox) * 4) as usize;
            rgba[dst..dst + cw * 4].copy_from_slice(&p.rgba[src..src + cw * 4]);
        }
        screens.push(Screen {
            px: Rect::from_min_size(pos2(ox as f32, oy as f32), vec2(iw as f32, ih as f32)),
            units: p.units,
            to_points: p.to_points,
        });
    }
    (
        Shot {
            width,
            height,
            rgba,
        },
        screens,
        ratio,
    )
}

/// Grab every monitor (on macOS only the one under `at` / the mouse), plus the
/// windows on them, *before* any window of ours appears.
pub(super) fn capture_screen(at: Option<(i32, i32)>) -> Result<Capture> {
    let point = at.or_else(cursor_position);
    let monitors = if cfg!(target_os = "macos") {
        let m = match point.and_then(|(x, y)| xcap::Monitor::from_point(x, y).ok()) {
            Some(m) => m,
            None => xcap::Monitor::from_point(0, 0)?,
        };
        vec![m]
    } else {
        xcap::Monitor::all()?
    };

    let mut grabs = Vec::new();
    for m in &monitors {
        let img = match m.capture_image() {
            Ok(img) => img,
            // A monitor that can't be captured (e.g. turning off) shouldn't stop the rest.
            Err(e) if monitors.len() > 1 => {
                crate::log::error!("skipping a monitor: {e}");
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let (w, h) = (img.width(), img.height());
        let units = [
            m.x().val().unwrap_or(0),
            m.y().val().unwrap_or(0),
            m.width().val().unwrap_or(w) as i32,
            m.height().val().unwrap_or(h) as i32,
        ];
        let scale: f32 = m.scale_factor().val().unwrap_or(1.0).max(0.1);
        grabs.push((img, units, scale));
    }
    if grabs.is_empty() {
        return Err(anyhow!("no monitor could be captured"));
    }

    let parts: Vec<Part> = grabs
        .iter()
        .map(|(img, units, scale)| Part {
            rgba: img.as_raw(),
            width: img.width(),
            height: img.height(),
            units: *units,
            to_points: if cfg!(target_os = "macos") {
                1.0
            } else {
                1.0 / scale
            },
        })
        .collect();
    let (shot, screens, ratio) = join_monitors(&parts);
    let unit = 1.0 / ratio;
    let left = screens.iter().map(|s| s.units[0]).min().unwrap_or(0);
    let top = screens.iter().map(|s| s.units[1]).min().unwrap_or(0);
    let right = screens
        .iter()
        .map(|s| s.units[0] + s.units[2])
        .max()
        .unwrap_or(0);
    let bottom = screens
        .iter()
        .map(|s| s.units[1] + s.units[3])
        .max()
        .unwrap_or(0);
    let (width, height) = (shot.width, shot.height);
    let bounds = Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32));

    let windows = xcap::Window::all()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|w| {
            if w.is_minimized().val().unwrap_or(false) {
                return None;
            }
            // Windows: skip windows you can't see, and use the visible frame,
            // not the invisible resize border around it.
            #[cfg(windows)]
            let (x, y, ww, wh) = {
                let id: u32 = w.id().val()?;
                let (l, t, r, b) = windows_filter::visible_frame(id).ok()?;
                (l, t, (r - l).max(0) as u32, (b - t).max(0) as u32)
            };
            #[cfg(not(windows))]
            let (x, y, ww, wh): (i32, i32, u32, u32) = (
                w.x().val()?,
                w.y().val()?,
                w.width().val()?,
                w.height().val()?,
            );
            let r = Rect::from_min_size(
                pos2((x - left) as f32 * ratio, (y - top) as f32 * ratio),
                vec2(ww as f32 * ratio, wh as f32 * ratio),
            )
            .intersect(bounds);
            (r.width() >= 40.0 && r.height() >= 40.0).then_some(r)
        })
        .collect();

    // Only a real mouse position: `at` is where a pin was, not the mouse.
    let cursor = point
        .filter(|_| at.is_none())
        .map(|(x, y)| pos2((x - left) as f32 * ratio, (y - top) as f32 * ratio));

    Ok(Capture {
        shot,
        windows,
        screens,
        desktop: (left, top),
        unit,
        area: [left, top, right - left, bottom - top],
        cursor,
    })
}

pub fn run() -> Result<()> {
    run_with(capture_screen(None)?, None, false)
}

/// Which windows are worth highlighting when hovering, and where they really are.
#[cfg(windows)]
mod windows_filter {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    /// The window's visible frame (left, top, right, bottom in screen pixels), or
    /// why it should be skipped.
    pub fn visible_frame(id: u32) -> Result<(i32, i32, i32, i32), &'static str> {
        let hwnd = id as usize as HWND;
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return Err("hidden");
            }
            // Cloaked: suspended Store apps, windows on other virtual desktops.
            let mut cloaked: u32 = 0;
            let size = std::mem::size_of::<u32>() as u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as _,
                &mut cloaked as *mut u32 as *mut _,
                size,
            ) == 0
                && cloaked != 0
            {
                return Err("cloaked");
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW != 0 {
                return Err("tool window");
            }
            if ex & WS_EX_TRANSPARENT != 0 {
                return Err("click-through overlay");
            }
            let mut r: RECT = std::mem::zeroed();
            let size = std::mem::size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as _,
                &mut r as *mut RECT as *mut _,
                size,
            ) != 0
            {
                return Err("no frame");
            }
            Ok((r.left, r.top, r.right, r.bottom))
        }
    }

    /// The monitors as xcap reports them:
    /// `cargo test --bin pixtack list_monitors -- --ignored --nocapture`
    #[test]
    #[ignore]
    pub(super) fn list_monitors() {
        for m in xcap::Monitor::all().unwrap() {
            let img = m.capture_image().map(|i| (i.width(), i.height()));
            println!(
                "{:?} at {:?},{:?} size {:?}x{:?} scale {:?} image {:?}",
                m.name(),
                m.x(),
                m.y(),
                m.width(),
                m.height(),
                m.scale_factor(),
                img.ok()
            );
        }
    }

    /// Every window on this PC and whether hovering would highlight it:
    /// `cargo test --bin pixtack list_windows -- --ignored --nocapture`
    #[test]
    #[ignore]
    pub(super) fn list_windows() {
        for w in xcap::Window::all().unwrap() {
            let id = w.id().unwrap();
            let title = w.title().unwrap_or_default();
            let app = w.app_name().unwrap_or_default();
            let verdict = match visible_frame(id) {
                Ok(f) => format!("KEEP {f:?}"),
                Err(why) => format!("skip ({why})"),
            };
            println!("{verdict:40} {app} | {title}");
        }
    }
}

/// Edit a pinned image: `pixtack edit <file.png> <x> <y>`, where x, y is the pin's
/// top-left in physical desktop pixels. The image is laid over a fresh capture of
/// that spot and pre-selected, so the editor opens straight into annotation.
pub fn run_edit(args: &[String]) -> Result<()> {
    let (Some(path), Some(x), Some(y)) = (args.first(), args.get(1), args.get(2)) else {
        return Err(anyhow!("usage: pixtack edit <image.png> <x> <y>"));
    };
    let (x, y): (i32, i32) = (x.parse()?, y.parse()?);
    let path = std::path::Path::new(path);
    let img = output::load_png(path)?;
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(output::PIN_PREFIX))
    {
        let _ = std::fs::remove_file(path);
    }

    // Give the pin window a moment to disappear before capturing.
    std::thread::sleep(std::time::Duration::from_millis(250));
    let mut cap = capture_screen(Some((x + 1, y + 1)))?;

    let px = |v: i32| (v as f32 / cap.unit).round() as i32;
    let (ox, oy) = (px(x - cap.desktop.0), px(y - cap.desktop.1));
    let (sw, sh) = (cap.shot.width as i32, cap.shot.height as i32);
    let fits = ox >= 0 && oy >= 0 && ox + img.width as i32 <= sw && oy + img.height as i32 <= sh;
    if !fits {
        // Too big for the screen (e.g. a scrolling capture): edit the image on its
        // own, shown at real size, and let the mouse wheel scroll through it.
        let (w, h) = (img.width as f32, img.height as f32);
        // Only on the monitor the pin was on.
        let here = pos2(ox as f32, oy as f32);
        if let Some(s) = cap.screens.iter().find(|s| s.px.expand(1.0).contains(here)) {
            cap.area = s.units;
        }
        cap.shot = img;
        cap.windows.clear();
        cap.screens.clear();
        return run_with(cap, Some([0.0, 0.0, w, h]), true);
    }

    // Paste the pinned image where the pin was.
    let (x0, y0) = (ox.max(0), oy.max(0));
    let (x1, y1) = (
        (ox + img.width as i32).min(sw),
        (oy + img.height as i32).min(sh),
    );
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return Err(anyhow!("the pin is not on a visible monitor"));
    }
    for row in y0..y1 {
        let src = (((row - oy) * img.width as i32 + (x0 - ox)) * 4) as usize;
        let dst = ((row * sw + x0) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        cap.shot.rgba[dst..dst + n].copy_from_slice(&img.rgba[src..src + n]);
    }
    run_with(
        cap,
        Some([x0 as f32, y0 as f32, x1 as f32, y1 as f32]),
        false,
    )
}

#[cfg(windows)]
pub(super) const EDITOR_MUTEX: &str = r"Local\pixtack-editor-open";

#[cfg(windows)]
pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The daemon sets this event when the pin hotkey is pressed while an editor is
/// open: the hotkey itself never reaches the editor's window.
#[cfg(windows)]
pub(super) const PIN_EVENT: &str = r"Local\pixtack-pin-request";

#[cfg(windows)]
pub(super) static PIN_REQUEST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Daemon side: ask the open editor to pin its selection.
pub fn request_pin() {
    #[cfg(windows)]
    set_event(PIN_EVENT);
}

/// Editor side: has the daemon asked us to pin since the last check?
#[cfg(windows)]
pub(super) fn pin_requested() -> bool {
    PIN_REQUEST.get().is_some_and(|&h| event_fired(h))
}

/// A named auto-reset event: each `set_event` is seen by one `event_fired`.
#[cfg(windows)]
pub(super) fn create_event(name: &str) -> usize {
    unsafe {
        windows_sys::Win32::System::Threading::CreateEventW(
            std::ptr::null(),
            0,
            0,
            wide(name).as_ptr(),
        ) as usize
    }
}

/// Set the named event, if some process created it.
#[cfg(windows)]
pub(super) fn set_event(name: &str) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent};
    const EVENT_MODIFY_STATE: u32 = 0x0002;
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
        if !h.is_null() {
            SetEvent(h);
            CloseHandle(h);
        }
    }
}

/// Was the event set since the last check? (Checking resets it.)
#[cfg(windows)]
pub(super) fn event_fired(h: usize) -> bool {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    unsafe { WaitForSingleObject(h as _, 0) == WAIT_OBJECT_0 }
}

/// Is an editor open in any pixtack process? (Lets the daemon leave the pin key to it.)
/// Windows only for now; elsewhere the daemon only knows about editors it started.
pub fn editor_is_open() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::OpenMutexW;
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let h = OpenMutexW(SYNCHRONIZE, 0, wide(EDITOR_MUTEX).as_ptr());
        if !h.is_null() {
            CloseHandle(h);
            return true;
        }
    }
    false
}

/// `preset`: a region (capture pixels) to select and start editing right away.
/// `tall`: the image isn't a screen capture but one to edit on its own (larger than
/// the screen); it's shown at real size on a dark background and scrolls.
pub(super) fn run_with(cap: Capture, preset: Option<[f32; 4]>, tall: bool) -> Result<()> {
    // Marks "an editor is open" until this process exits (Windows frees it then).
    #[cfg(windows)]
    let _marker = unsafe {
        windows_sys::Win32::System::Threading::CreateMutexW(
            std::ptr::null(),
            0,
            wide(EDITOR_MUTEX).as_ptr(),
        )
    };
    // Auto-reset: each request is seen once.
    #[cfg(windows)]
    PIN_REQUEST.get_or_init(|| create_event(PIN_EVENT));
    let outcome: Outcome = Arc::new(Mutex::new(None));
    let settings = Settings::load();
    let app_settings = settings.clone();

    // Window position and size in points, as egui wants them. On Windows the window
    // is then put at the exact pixels (see `win`), since with monitors at different
    // scaling no single point size fits them all.
    let to_points = cap.screens.first().map_or(1.0, |s| s.to_points);
    let [ax, ay, aw, ah] = cap.area;
    let origin = pos2(ax as f32, ay as f32) * to_points;
    let size = vec2(aw as f32, ah as f32) * to_points;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pixtack")
            .with_icon(crate::icon::window_icon())
            // Cover every monitor. `with_fullscreen(true)` is not applied at creation
            // on Windows, which left a small 400x300 window. One pixel taller than the
            // desktop: a window exactly a monitor's size is switched to exclusive
            // fullscreen by the graphics driver, which blinks the screen on opening.
            .with_inner_size(size + vec2(0.0, 1.0))
            .with_clamp_size_to_monitor_size(false)
            .with_position(origin)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop),
        ..Default::default()
    };

    let app_outcome = outcome.clone();
    eframe::run_native(
        "pixtack",
        options,
        Box::new(move |cc| {
            let mut editor = Editor::new(cap.shot, cap.windows, app_outcome);
            if let Some(hwnd) = crate::win::Hwnd::of(cc) {
                hwnd.no_open_animation();
                // It spans monitors; a scaling change must not resize it.
                hwnd.keep_size_on_dpi_change();
                editor.placement = Some(crate::win::Placement::new(hwnd, [ax, ay, aw, ah + 1]));
            }
            editor.screens = cap.screens;
            editor.desktop = cap.desktop;
            editor.unit = cap.unit;
            editor.preset = preset;
            editor.tall = tall.then_some(0.0);
            editor.start_cursor = cap.cursor;
            if app_settings.remember_tool {
                editor.remember = true;
                if let Some(state) = State::load() {
                    editor.restore(&state);
                }
            }
            editor.settings = app_settings;
            Ok(Box::new(editor))
        }),
    )
    .map_err(|e| anyhow!("window error: {e}"))?;

    // The overlay is gone now, so dialogs/clipboard won't fight with it.
    let result = outcome.lock().unwrap().take();
    // The capture goes where it was meant to first, then into the history.
    match result {
        Some(Done::Image(Action::Copy, img)) => {
            output::copy_to_clipboard(&img)?;
            crate::history::record(&img, &settings);
        }
        Some(Done::Image(Action::Save, img)) => {
            output::save(&img, &settings)?;
            crate::history::record(&img, &settings);
        }
        Some(Done::Image(Action::Pin, img)) => {
            output::spawn_pin(&img, None)?;
            crate::history::record(&img, &settings);
        }
        Some(Done::Pin(img, at)) => {
            output::spawn_pin(&img, Some(at))?;
            crate::history::record(&img, &settings);
        }
        Some(Done::Text(text)) => output::copy_text(&text)?,
        Some(Done::Scroll(job)) => job.spawn()?,
        // Scroll is always turned into Done::Scroll before the overlay closes.
        Some(Done::Image(Action::Scroll | Action::Ocr | Action::Qr, _)) => {}
        None => {}
    }
    Ok(())
}
