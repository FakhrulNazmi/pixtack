//! The full-screen capture overlay: select a region, adjust it, annotate,
//! then copy / save / pin.

use crate::output::{self, Shot};
use crate::raster;
use crate::settings::{Settings, State};
use anyhow::{anyhow, Result};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Rect, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use std::sync::{Arc, Mutex};

const ACCENT: Color32 = Color32::from_rgb(0, 174, 255);
const HANDLE_RADIUS: f32 = 6.0; // bend dot on lines/arrows
const GRIP: f32 = 4.0; // half-size of the selection's resize squares
// Text sizes: the size setting 1–12 gives 13–200 pt (see `text_size_for`),
// and dragging a text's corner grips stays in the same range.
const TEXT_MIN: f32 = 13.0;
const TEXT_MAX: f32 = 200.0;
/// Up to this setting text grows 3 pt per step (13–28 pt); above it, faster.
const TEXT_KNEE: f32 = 6.0;
// Tall-image mode margins (points): above the image, below it (bottom toolbar),
// and on each side (icon column).
const TALL_TOP: f32 = 16.0;
const TALL_BOTTOM: f32 = 64.0;
const TALL_SIDE: f32 = 70.0;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select, // drag inside the region to move it
    Rect,   // rectangle or ellipse (`Editor::ellipse`)
    Line,
    Arrow,
    Pen,
    Marker,
    Eraser,
    Text,
    Mosaic,
    Blur,
    Step, // numbered circles: 1, 2, 3…
}

impl Tool {
    const ALL: [Tool; 11] = [
        Tool::Select,
        Tool::Rect,
        Tool::Line,
        Tool::Arrow,
        Tool::Pen,
        Tool::Marker,
        Tool::Eraser,
        Tool::Text,
        Tool::Mosaic,
        Tool::Blur,
        Tool::Step,
    ];

    /// The name stored in `state.toml`.
    fn name(self) -> &'static str {
        match self {
            Tool::Select => "Move",
            Tool::Rect => "Rect",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Pen => "Pen",
            Tool::Marker => "Marker",
            Tool::Eraser => "Eraser",
            Tool::Text => "Text",
            Tool::Mosaic => "Mosaic",
            Tool::Blur => "Blur",
            Tool::Step => "Step",
        }
    }

    fn from_name(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// Remember the tool, color and size for the next capture (if the setting is on).
impl Drop for Editor {
    fn drop(&mut self) {
        if self.remember {
            if let Err(e) = self.state().save() {
                crate::log::error!("could not remember the editor's tool: {e}");
            }
        }
    }
}

/// The eraser's brush is this many times the size setting (1–12 → 4–48 pt).
const ERASER_SCALE: f32 = 4.0;

/// How a text mark stands out from the screenshot behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum TextStyle {
    Plain,
    /// A thin outline in the contrasting color (black or white).
    Outline,
    /// A box in the contrasting color behind the text.
    Box,
}

impl TextStyle {
    const ALL: [TextStyle; 3] = [TextStyle::Plain, TextStyle::Outline, TextStyle::Box];

    /// The name stored in `state.toml`.
    fn name(self) -> &'static str {
        match self {
            TextStyle::Plain => "Plain",
            TextStyle::Outline => "Outline",
            TextStyle::Box => "Box",
        }
    }

    fn from_name(name: &str) -> Option<TextStyle> {
        TextStyle::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// Black for light colors, white for dark ones: the text outline / box color.
fn contrast(c: Color32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    if luma > 150.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Outline thickness and box padding for text of `size`.
fn outline_width(size: f32) -> f32 {
    (size / 16.0).max(1.0)
}
fn box_padding(size: f32) -> Vec2 {
    vec2(size * 0.3, size * 0.12)
}

/// Directions of the outline copies drawn around text.
const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
const OUTLINE_DIRS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (D, D),
    (-D, D),
    (D, -D),
    (-D, -D),
];

/// A closed ellipse outline inside `r`, as points.
fn ellipse_points(r: Rect) -> Vec<Pos2> {
    const N: usize = 72;
    let (c, h) = (r.center(), r.size() / 2.0);
    (0..=N)
        .map(|k| {
            let a = k as f32 / N as f32 * std::f32::consts::TAU;
            c + vec2(a.cos() * h.x, a.sin() * h.y)
        })
        .collect()
}

/// Shift while drawing: `b` moved so a→b is a square's diagonal (`square`) or a
/// line at a multiple of 45°, kept inside `sel`.
fn constrain(a: Pos2, b: Pos2, square: bool, sel: Rect) -> Pos2 {
    let d = b - a;
    let v = if square {
        let side = d.x.abs().max(d.y.abs());
        vec2(side * d.x.signum(), side * d.y.signum())
    } else {
        let step = std::f32::consts::FRAC_PI_4;
        let angle = (d.y.atan2(d.x) / step).round() * step;
        vec2(angle.cos(), angle.sin()) * d.length()
    };
    // Shrink (keeping the shape) until the end is inside the selection.
    let mut t: f32 = 1.0;
    for (v, lo, hi, a) in [(v.x, sel.min.x, sel.max.x, a.x), (v.y, sel.min.y, sel.max.y, a.y)] {
        if v > 0.0 {
            t = t.min((hi - a) / v);
        } else if v < 0.0 {
            t = t.min((lo - a) / v);
        }
    }
    a + v * t.max(0.0)
}

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Mosaic,
    Blur,
}

#[derive(Clone, PartialEq)]
enum Mark {
    /// A rectangle, or the ellipse inside it; an outline or filled solid.
    Rect {
        a: Pos2,
        b: Pos2,
        color: Color32,
        width: f32,
        ellipse: bool,
        filled: bool,
    },
    /// A line or arrow from `a` to `b` that passes through `mid`.
    /// Dragging `mid` off-centre bends it into a smooth curve.
    Line {
        a: Pos2,
        b: Pos2,
        mid: Pos2,
        arrow: bool,
        color: Color32,
        width: f32,
    },
    Pen {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Text {
        pos: Pos2,
        text: String,
        color: Color32,
        size: f32,
        style: TextStyle,
    },
    /// Mosaic / blur are baked into the pixels (see `rebuild_effects`).
    Effect {
        a: Pos2,
        b: Pos2,
        kind: Effect,
        strength: f32,
    },
    /// An eraser stroke: wipes out the marks drawn before it, showing the
    /// screenshot underneath (mosaic/blur included, so those stay).
    Erase {
        points: Vec<Pos2>,
        width: f32,
    },
    /// The eraser in Area mode: wipes everything earlier inside the rectangle.
    EraseArea {
        a: Pos2,
        b: Pos2,
    },
    /// A numbered step: a filled circle of radius `size` with `n` in it.
    Step {
        pos: Pos2,
        n: u32,
        color: Color32,
        size: f32,
    },
}

/// Text size for the size setting `w` (1–12): 3 pt per step up to 28 pt,
/// then growing by the same factor per step so 12 reaches `TEXT_MAX`.
fn text_size_for(w: f32) -> f32 {
    let knee = 10.0 + TEXT_KNEE * 3.0;
    if w <= TEXT_KNEE {
        10.0 + w * 3.0
    } else {
        knee * (TEXT_MAX / knee).powf((w - TEXT_KNEE) / (12.0 - TEXT_KNEE))
    }
}

/// The size setting for text of `size` pt (inverse of `text_size_for`).
fn width_for_text(size: f32) -> f32 {
    let knee = 10.0 + TEXT_KNEE * 3.0;
    let w = if size <= knee {
        (size - 10.0) / 3.0
    } else {
        TEXT_KNEE + (12.0 - TEXT_KNEE) * (size / knee).ln() / (TEXT_MAX / knee).ln()
    };
    w.clamp(1.0, 12.0)
}

/// A step circle's radius for the size setting (1–12 → 10–32 pt).
fn step_radius(width: f32) -> f32 {
    8.0 + width * 2.0
}

/// Which sides of the selection a resize grip moves.
#[derive(Clone, Copy)]
struct Edges {
    l: bool,
    r: bool,
    t: bool,
    b: bool,
}

#[derive(Clone, Copy)]
enum Drag {
    None,
    Draw,
    Bend(usize),
    /// Moving an existing mark; `last` is the pointer position of the previous frame.
    MoveMark { index: usize, last: Pos2 },
    /// Dragging a grip of the picked rectangle / ellipse / mosaic / blur box.
    ResizeMark { index: usize, edges: Edges },
    /// Dragging a corner of the picked text: scales its font size, the
    /// opposite corner (`anchor`) stays put. `start` is its area when grabbed.
    ResizeText { index: usize, anchor: Pos2, start: Rect, start_size: f32, start_pos: Pos2 },
    /// Dragging one end of the picked line / arrow (`b` end if true).
    LineEnd { index: usize, b_end: bool },
    Resize(Edges),
    Move { start: Rect, from: Pos2 },
    /// Shift+drag with the Move tool: pick every mark the rectangle touches.
    PickArea { from: Pos2, to: Pos2 },
}

struct Typing {
    pos: Pos2,
    text: String,
    id: u64,
    want_focus: bool,
    /// Editing an existing text mark (its removal already went into the history).
    reedit: bool,
}

struct Keys {
    esc: bool,
    enter: bool,
    copy: bool,
    save: bool,
    pin: bool,
    ocr: bool,
    undo: bool,
    redo: bool,
    arrows: Vec2,
    resize: bool,
    big: bool,
    pick: bool, // plain C: copy the color under the cursor
    delete: bool,
    shift: bool,
    alt: bool,
    select_all: bool,
    duplicate: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Copy,
    Save,
    Pin,
    Scroll,
    Ocr, // handled inside the editor, never turned into a Done
}

/// What to do once the overlay has closed.
enum Done {
    Image(Action, Shot),
    /// The image and its top-left on the desktop (pixels on Windows).
    Pin(Shot, (i32, i32)),
    Scroll(crate::scroll::Job),
    Text(String), // a picked color
}

type Outcome = Arc<Mutex<Option<Done>>>;

/// xcap's getters return plain values in some versions and `Result`s in
/// others; this accepts either so the code builds against both.
trait Val<T> {
    fn val(self) -> Option<T>;
}
macro_rules! impl_val {
    ($($t:ty),*) => {$(
        impl Val<$t> for $t {
            fn val(self) -> Option<$t> { Some(self) }
        }
        impl<E> Val<$t> for std::result::Result<$t, E> {
            fn val(self) -> Option<$t> { self.ok() }
        }
    )*};
}
impl_val!(i32, u32, f32, bool);

/// Magnified pixels stay crisp; normal 1:1 display is unaffected.
fn effect_strength(kind: Effect, width: f32) -> f32 {
    match kind {
        Effect::Mosaic => 4.0 + width * 2.0,
        Effect::Blur => 3.0 + width * 1.5,
    }
}

fn tex_options() -> TextureOptions {
    TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Linear,
        ..Default::default()
    }
}

/// Pixel bounds (x0, y0, x1, y1) covering both, either may be missing.
fn union_px(
    a: Option<(u32, u32, u32, u32)>,
    b: Option<(u32, u32, u32, u32)>,
) -> Option<(u32, u32, u32, u32)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, b) => a.or(b),
    }
}

/// Pixel bounds of an eraser stroke (a little generous), clamped to the image.
fn stroke_bounds(pts: &[[f32; 2]], width: f32, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let r = (width / 2.0).max(0.5) + 1.0;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    if pts.is_empty() {
        return (0, 0, 0, 0);
    }
    let clamp = |v: f32, lim: u32| (v.max(0.0) as u32).min(lim);
    (
        clamp((x0 - r).floor(), w),
        clamp((y0 - r).floor(), h),
        clamp((x1 + r).ceil() + 1.0, w),
        clamp((y1 + r).ceil() + 1.0, h),
    )
}

/// The pixels in [x0, x1) × [y0, y1) as an image, for a partial texture upload.
fn region(shot: &Shot, x0: u32, y0: u32, x1: u32, y1: u32) -> egui::ColorImage {
    let (w, row) = (shot.width as usize, (x1 - x0) as usize * 4);
    let mut rgba = Vec::with_capacity(row * (y1 - y0) as usize);
    for y in y0 as usize..y1 as usize {
        let from = (y * w + x0 as usize) * 4;
        rgba.extend_from_slice(&shot.rgba[from..from + row]);
    }
    egui::ColorImage::from_rgba_unmultiplied([(x1 - x0) as usize, (y1 - y0) as usize], &rgba)
}

/// Where the mouse is, in the same desktop coordinates xcap uses.
fn cursor_position() -> Option<(i32, i32)> {
    // device_query can panic without a display server; never let that stop a capture.
    std::panic::catch_unwind(|| {
        use device_query::{DeviceQuery, DeviceState};
        DeviceState::new().get_mouse().coords
    })
    .ok()
}

/// One monitor inside the capture.
#[derive(Clone, Debug, PartialEq)]
struct Screen {
    /// Where it is in the capture image (pixels).
    px: Rect,
    /// Its rectangle in xcap's desktop units (pixels on Windows, points on macOS).
    units: [i32; 4],
    /// Desktop units to egui points on this monitor.
    to_points: f32,
}

/// Every monitor, captured into one image laid out like the desktop.
struct Capture {
    shot: Shot,
    /// On-screen windows in capture pixels, front-most first.
    windows: Vec<Rect>,
    /// The monitors in capture pixels (the gaps between them are dark).
    screens: Vec<Screen>,
    /// The image's top-left in desktop units.
    desktop: (i32, i32),
    /// Desktop units per capture pixel (1 on Windows; points per pixel on macOS).
    unit: f32,
    /// The overlay window: x, y, width, height in desktop units.
    area: [i32; 4],
    /// Where the mouse was at capture time, in capture pixels.
    cursor: Option<Pos2>,
}

/// The dark shown where no monitor is (between monitors of different sizes).
const GAP: [u8; 4] = [24, 24, 24, 255];

/// One monitor's capture, before joining.
struct Part<'a> {
    rgba: &'a [u8],
    width: u32,
    height: u32,
    /// Its rectangle in desktop units.
    units: [i32; 4],
    to_points: f32,
}

/// Lay the monitors' images out like the desktop, in one image (gaps are dark).
/// Also returns where each monitor ended up, and capture pixels per desktop unit.
fn join_monitors(parts: &[Part]) -> (Shot, Vec<Screen>, f32) {
    // macOS reports monitors in points; its images are pixels.
    let ratio = parts.first().map_or(1.0, |p| p.width as f32 / p.units[2].max(1) as f32);
    let left = parts.iter().map(|p| p.units[0]).min().unwrap_or(0);
    let top = parts.iter().map(|p| p.units[1]).min().unwrap_or(0);
    let right = parts.iter().map(|p| p.units[0] + p.units[2]).max().unwrap_or(0);
    let bottom = parts.iter().map(|p| p.units[1] + p.units[3]).max().unwrap_or(0);
    let to_px = |v: i32| (v as f32 * ratio).round() as i64;
    let (width, height) = (to_px(right - left).max(1) as u32, to_px(bottom - top).max(1) as u32);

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
    (Shot { width, height, rgba }, screens, ratio)
}

/// Grab every monitor (on macOS only the one under `at` / the mouse), plus the
/// windows on them, *before* any window of ours appears.
fn capture_screen(at: Option<(i32, i32)>) -> Result<Capture> {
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
            to_points: if cfg!(target_os = "macos") { 1.0 } else { 1.0 / scale },
        })
        .collect();
    let (shot, screens, ratio) = join_monitors(&parts);
    let unit = 1.0 / ratio;
    let left = screens.iter().map(|s| s.units[0]).min().unwrap_or(0);
    let top = screens.iter().map(|s| s.units[1]).min().unwrap_or(0);
    let right = screens.iter().map(|s| s.units[0] + s.units[2]).max().unwrap_or(0);
    let bottom = screens.iter().map(|s| s.units[1] + s.units[3]).max().unwrap_or(0);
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
            let (x, y, ww, wh): (i32, i32, u32, u32) =
                (w.x().val()?, w.y().val()?, w.width().val()?, w.height().val()?);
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
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as _, &mut cloaked as *mut u32 as *mut _, size) == 0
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
            if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as _, &mut r as *mut RECT as *mut _, size) != 0 {
                return Err("no frame");
            }
            Ok((r.left, r.top, r.right, r.bottom))
        }
    }

    /// The monitors as xcap reports them:
    /// `cargo test --bin pixtack list_monitors -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn list_monitors() {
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
    fn list_windows() {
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
    let (x1, y1) = ((ox + img.width as i32).min(sw), (oy + img.height as i32).min(sh));
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return Err(anyhow!("the pin is not on a visible monitor"));
    }
    for row in y0..y1 {
        let src = (((row - oy) * img.width as i32 + (x0 - ox)) * 4) as usize;
        let dst = ((row * sw + x0) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        cap.shot.rgba[dst..dst + n].copy_from_slice(&img.rgba[src..src + n]);
    }
    run_with(cap, Some([x0 as f32, y0 as f32, x1 as f32, y1 as f32]), false)
}

#[cfg(windows)]
const EDITOR_MUTEX: &str = r"Local\pixtack-editor-open";

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The daemon sets this event when the pin hotkey is pressed while an editor is
/// open: the hotkey itself never reaches the editor's window.
#[cfg(windows)]
const PIN_EVENT: &str = r"Local\pixtack-pin-request";

#[cfg(windows)]
static PIN_REQUEST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Daemon side: ask the open editor to pin its selection.
pub fn request_pin() {
    #[cfg(windows)]
    set_event(PIN_EVENT);
}

/// Editor side: has the daemon asked us to pin since the last check?
#[cfg(windows)]
fn pin_requested() -> bool {
    PIN_REQUEST.get().is_some_and(|&h| event_fired(h))
}

/// A named auto-reset event: each `set_event` is seen by one `event_fired`.
#[cfg(windows)]
fn create_event(name: &str) -> usize {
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
fn set_event(name: &str) {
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
fn event_fired(h: usize) -> bool {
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
fn run_with(cap: Capture, preset: Option<[f32; 4]>, tall: bool) -> Result<()> {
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
                editor.placement =
                    Some(crate::win::Placement::new(hwnd, [ax, ay, aw, ah + 1]));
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
    match result {
        Some(Done::Image(Action::Copy, img)) => output::copy_to_clipboard(&img)?,
        Some(Done::Image(Action::Save, img)) => output::save(&img, &settings)?,
        Some(Done::Image(Action::Pin, img)) => output::spawn_pin(&img, None)?,
        Some(Done::Pin(img, at)) => output::spawn_pin(&img, Some(at))?,
        Some(Done::Text(text)) => output::copy_text(&text)?,
        Some(Done::Scroll(job)) => job.spawn()?,
        // Scroll is always turned into Done::Scroll before the overlay closes.
        Some(Done::Image(Action::Scroll | Action::Ocr, _)) => {}
        None => {}
    }
    Ok(())
}

struct Editor {
    original: Shot, // untouched capture
    /// The capture with mosaic/blur applied; only exists while there are some.
    effected: Option<Shot>,
    /// Pixels the current mosaic/blur may have changed (x0, y0, x1, y1).
    effects_px: Option<(u32, u32, u32, u32)>,
    texture: Option<TextureHandle>,
    effects_dirty: bool,
    effects_built_at: f64, // when mosaic/blur were last re-applied (throttles live drags)
    outcome: Outcome,

    // Mapping from egui points to screenshot pixels.
    origin: Pos2,
    scale: f32,

    selection: Option<Rect>,
    editing: bool,

    tool: Tool,
    color: Color32,
    width: f32,
    marks: Vec<Mark>,
    /// Undo history: snapshots of `marks` before each change, and the redo side.
    history: Vec<Vec<Mark>>,
    future: Vec<Vec<Mark>>,
    /// The mark last clicked or moved (Delete removes it, arrow keys nudge it).
    picked: Option<usize>,
    /// More picked marks besides `picked` (Shift+click, Shift+drag, Ctrl+A);
    /// only counts while `picked` is set.
    group: Vec<usize>,
    /// Time of the last size/colour change to the picked mark; changes within
    /// a short burst (wheel notches, slider drag) share one undo step.
    restyled_at: f64,
    current: Option<Mark>,
    drag: Drag,
    typing: Option<Typing>,
    text_counter: u64,

    windows: Vec<Rect>, // in capture pixels, front-most first
    color_hex: bool,    // magnifier shows #RRGGBB (true) or RGB(r, g, b)
    prev_shift: bool,
    size_hint_until: f64,   // show the size indicator until this time
    /// The monitors, in capture pixels (none for a tall image).
    screens: Vec<Screen>,
    /// The capture's top-left in desktop units, and desktop units per capture pixel.
    desktop: (i32, i32),
    unit: f32,
    /// Keeps the overlay on its pixels while it opens (Windows).
    placement: Option<crate::win::Placement>,
    preset: Option<[f32; 4]>, // region (capture pixels) to select on the first frame
    /// The mouse position (capture pixels) until egui reports one (it only does after
    /// the mouse moves), so the window under it is highlighted from the first frame.
    start_cursor: Option<Pos2>,
    // F3 is a global hotkey of the daemon, so the key never reaches this window;
    // read the keyboard state directly instead.
    #[cfg_attr(windows, allow(dead_code))] // Windows gets pin requests from the daemon
    keyboard: Option<device_query::DeviceState>,
    #[cfg_attr(windows, allow(dead_code))]
    f3_down: bool,
    /// Tall-image mode: how far the image is scrolled up, in points.
    tall: Option<f32>,
    /// Eraser mode: drag a rectangle (true) or a round brush (false).
    eraser_area: bool,
    /// The Shape tool draws ellipses (true) or rectangles (false).
    ellipse: bool,
    /// The Shape tool draws filled shapes (true) or outlines (false).
    filled: bool,
    /// The style new text gets (and the picked text, when changed).
    text_style: TextStyle,
    /// Shift is held: draw squares, circles and 45° lines.
    shift_down: bool,
    /// The colour palette under the colour button is open (and its full picker).
    palette_open: bool,
    custom_open: bool,
    /// A press that closed the palette: ignored by the canvas until released.
    swallow_press: bool,
    /// The last few custom (non-preset) colours, newest first.
    recent_colors: Vec<Color32>,
    settings: Settings,
    /// Write the tool, color and size to `state.toml` on close.
    remember: bool,
    /// "Save without asking" running on a background thread.
    save_job: Option<std::sync::mpsc::Receiver<anyhow::Result<std::path::PathBuf>>>,
    /// OCR running on a background thread.
    ocr_job: Option<std::sync::mpsc::Receiver<anyhow::Result<crate::ocr::OcrText>>>,
    /// A short message over the selection ("Copied 3 lines"), and until when.
    notice: Option<(String, f64)>,
    /// Close the overlay at this time (after showing "Copied ...").
    close_at: Option<f64>,
}

impl Editor {
    fn new(shot: Shot, windows: Vec<Rect>, outcome: Outcome) -> Self {
        Self {
            original: shot,
            effected: None,
            effects_px: None,
            texture: None,
            effects_dirty: false,
            effects_built_at: f64::NEG_INFINITY,
            outcome,
            origin: Pos2::ZERO,
            scale: 1.0,
            selection: None,
            editing: false,
            tool: Tool::Select,
            color: Color32::from_rgb(255, 40, 40),
            width: 3.0,
            marks: Vec::new(),
            history: Vec::new(),
            future: Vec::new(),
            picked: None,
            group: Vec::new(),
            restyled_at: f64::NEG_INFINITY,
            current: None,
            drag: Drag::None,
            typing: None,
            text_counter: 0,
            windows,
            color_hex: true,
            prev_shift: false,
            screens: Vec::new(),
            desktop: (0, 0),
            unit: 1.0,
            placement: None,
            size_hint_until: 0.0,
            preset: None,
            start_cursor: None,
            // device_query can panic without a display server.
            keyboard: std::panic::catch_unwind(device_query::DeviceState::new).ok(),
            f3_down: true, // ignore an F3 that is already held when we open
            tall: None,
            eraser_area: false,
            ellipse: false,
            filled: false,
            text_style: TextStyle::Plain,
            shift_down: false,
            palette_open: false,
            custom_open: false,
            swallow_press: false,
            recent_colors: Vec::new(),
            settings: Settings::default(),
            remember: false,
            save_job: None,
            ocr_job: None,
            notice: None,
            close_at: None,
        }
    }

    /// Start with a remembered tool, color, size and eraser mode.
    fn restore(&mut self, st: &State) {
        if let Some(t) = Tool::from_name(&st.tool) {
            self.tool = t;
        }
        let [r, g, b, a] = st.color;
        self.color = Color32::from_rgba_unmultiplied(r, g, b, a);
        self.width = st.width;
        self.eraser_area = st.eraser_area;
        self.ellipse = st.ellipse;
        self.filled = st.filled;
        self.text_style = TextStyle::from_name(&st.text_style).unwrap_or(TextStyle::Plain);
        self.recent_colors = st
            .recent_colors
            .iter()
            .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
            .take(RECENT_COLORS)
            .collect();
    }

    fn state(&self) -> State {
        State {
            tool: self.tool.name().to_owned(),
            color: self.color.to_srgba_unmultiplied(),
            width: self.width,
            eraser_area: self.eraser_area,
            ellipse: self.ellipse,
            filled: self.filled,
            text_style: self.text_style.name().to_owned(),
            recent_colors: self.recent_colors.iter().map(|c| c.to_srgba_unmultiplied()).collect(),
        }
    }

    /// The palette under (or above) the colour button `btn` of toolbar `bar`.
    fn color_palette(&mut self, ctx: &egui::Context, bar: Rect, btn: Rect) {
        let screen = self.bar_screen(ctx);
        let height = if self.custom_open { 330.0 } else { 120.0 };
        let (pivot, at) = if bar.max.y + 4.0 + height < screen.max.y {
            (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
        } else {
            (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
        };
        let old = self.color;
        let mut close = false;
        let area = egui::Area::new(egui::Id::new("pixtack-color-palette"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for row in PRESET_COLORS.chunks(5) {
                        ui.horizontal(|ui| {
                            for &(name, [r, g, b]) in row {
                                let c = Color32::from_rgb(r, g, b);
                                if swatch(ui, c, self.color == c, name).clicked() {
                                    self.color = c;
                                    close = true;
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        for c in self.recent_colors.clone() {
                            if swatch(ui, c, self.color == c, "Recent custom color").clicked() {
                                self.color = c;
                                close = true;
                            }
                        }
                        let label = "Custom…";
                        if ui
                            .selectable_label(self.custom_open, label)
                            .on_hover_text("Pick any color")
                            .clicked()
                        {
                            self.custom_open = !self.custom_open;
                        }
                    });
                    if self.custom_open {
                        egui::widgets::color_picker::color_picker_color32(
                            ui,
                            &mut self.color,
                            egui::widgets::color_picker::Alpha::Opaque,
                        );
                    }
                });
            });
        // A press anywhere else (the canvas, another button) closes it.
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !btn.contains(p))
        });
        if outside {
            close = true;
            self.swallow_press = true;
        }
        if self.color != old {
            let now = ctx.input(|i| i.time);
            self.restyle_picked(now, false, true);
        }
        if close {
            self.close_palette();
        }
    }

    /// Draw ellipses or rectangles from now on; also turns the picked shape (one undo step).
    fn set_shape(&mut self, ellipse: bool) {
        self.ellipse = ellipse;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Rect { ellipse: e, .. } if *e != ellipse);
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if let Mark::Rect { ellipse: e, .. } = &mut self.marks[i] {
                    *e = ellipse;
                }
            }
        }
    }

    /// Draw filled shapes or outlines from now on; also changes the picked shape (one undo step).
    fn set_fill(&mut self, filled: bool) {
        self.filled = filled;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Rect { filled: f, .. } if *f != filled);
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if let Mark::Rect { filled: f, .. } = &mut self.marks[i] {
                    *f = filled;
                }
            }
        }
    }

    /// Use `style` for new text, and for the picked text mark (one undo step).
    fn set_text_style(&mut self, style: TextStyle) {
        self.text_style = style;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Text { style: s, .. } if *s != style);
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if let Mark::Text { style: s, .. } = &mut self.marks[i] {
                    *s = style;
                }
            }
        }
    }

    /// Close the colour palette; a custom colour picked in it joins the recent ones.
    fn close_palette(&mut self) {
        self.palette_open = false;
        self.custom_open = false;
        let c = self.color;
        let preset = PRESET_COLORS.iter().any(|&(_, [r, g, b])| c == Color32::from_rgb(r, g, b));
        if !preset {
            self.recent_colors.retain(|&r| r != c);
            self.recent_colors.insert(0, c);
            self.recent_colors.truncate(RECENT_COLORS);
        }
    }

    /// Move everything that is stored in screen points (selection, marks, text
    /// being typed) by `d`, so it stays attached to the image when it scrolls.
    fn pan(&mut self, d: Vec2) {
        let shift_mark = |m: &mut Mark| translate_mark(m, d);
        self.marks.iter_mut().for_each(shift_mark);
        self.history.iter_mut().flatten().for_each(shift_mark);
        self.future.iter_mut().flatten().for_each(shift_mark);
        if let Drag::MoveMark { last, .. } = &mut self.drag {
            *last += d;
        }
        if let Some(m) = self.current.as_mut() {
            shift_mark(m);
        }
        if let Some(t) = self.typing.as_mut() {
            t.pos += d;
        }
        if let Some(sel) = self.selection.as_mut() {
            *sel = sel.translate(d);
        }
        if let Drag::Move { start, .. } = &mut self.drag {
            *start = start.translate(d);
        }
    }

    /// True once per F3 press, even when another program swallowed the key event.
    /// Did the pin hotkey fire while it was swallowed by the daemon's global hotkey?
    fn poll_f3(&mut self, ctx: &egui::Context) -> bool {
        // No window event arrives for a swallowed key, so keep checking.
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        #[cfg(windows)]
        {
            pin_requested()
        }
        // Elsewhere: watch F3 on the keyboard directly.
        #[cfg(not(windows))]
        {
            use device_query::{DeviceQuery, Keycode};
            let Some(kb) = &self.keyboard else {
                return false;
            };
            let down = kb.get_keys().contains(&Keycode::F3);
            let pressed = down && !self.f3_down;
            self.f3_down = down;
            pressed
        }
    }

    /// Image pixels per point in tall mode: 1:1 physical pixels, or narrower
    /// if the image is wider than the screen (leaving room for the icon column).
    fn tall_scale(&self, ctx: &egui::Context) -> f32 {
        let room = (ctx.screen_rect().width() - 2.0 * TALL_SIDE).max(100.0);
        ctx.pixels_per_point().max(self.shot().width as f32 / room)
    }

    fn text_size(&self) -> f32 {
        text_size_for(self.width)
    }

    fn finish(&mut self, ctx: &egui::Context, action: Option<Action>) {
        if matches!(action, Some(Action::Save)) && self.settings.save_without_asking {
            return self.start_quick_save(ctx);
        }
        self.commit_text();
        if self.effects_dirty {
            self.rebuild_effects(ctx);
        }
        if let (Some(action), Some(sel)) = (action, self.selection) {
            let (x0, y0, x1, y1) = self.px_rect(sel);
            let done = match action {
                Action::Scroll => Done::Scroll(self.scroll_job(ctx, [x0, y0, x1, y1])),
                Action::Pin => {
                    // Where the selection sits on the desktop, in desktop units.
                    let d = |v: u32| (v as f32 * self.unit).round() as i32;
                    let at = (self.desktop.0 + d(x0), self.desktop.1 + d(y0));
                    Done::Pin(self.render(), at)
                }
                _ => Done::Image(action, self.render()),
            };
            *self.outcome.lock().unwrap() = Some(done);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Scrolling capture of `px` (capture pixels): on the monitor holding most of it.
    fn scroll_job(&self, ctx: &egui::Context, px: [u32; 4]) -> crate::scroll::Job {
        let r = Rect::from_min_max(pos2(px[0] as f32, px[1] as f32), pos2(px[2] as f32, px[3] as f32));
        let area = |s: &Screen| s.px.intersect(r).area().max(0.0);
        let Some(s) = self.screens.iter().max_by(|a, b| area(a).total_cmp(&area(b))) else {
            // No monitors known (tests): the whole image is the screen.
            let screen = ctx.screen_rect();
            let at = self.origin + r.min.to_vec2() / self.scale;
            return crate::scroll::Job {
                monitor: self.desktop,
                px,
                area: [at.x, at.y, r.width() / self.scale, r.height() / self.scale],
                screen: [screen.min.x, screen.min.y, screen.width(), screen.height()],
            };
        };
        let r = r.intersect(s.px);
        let rel = r.min - s.px.min;
        let [ux, uy, uw, uh] = s.units;
        // Capture pixels to this monitor's own points.
        let pts = |v: f32| v * self.unit * s.to_points;
        crate::scroll::Job {
            monitor: (ux, uy),
            px: [rel.x as u32, rel.y as u32, (rel.x + r.width()) as u32, (rel.y + r.height()) as u32],
            area: [
                ux as f32 * s.to_points + pts(rel.x),
                uy as f32 * s.to_points + pts(rel.y),
                pts(r.width()),
                pts(r.height()),
            ],
            screen: [
                ux as f32 * s.to_points,
                uy as f32 * s.to_points,
                uw as f32 * s.to_points,
                uh as f32 * s.to_points,
            ],
        }
    }

    /// The monitor (in points) that holds `p`, or the whole overlay.
    fn screen_at(&self, ctx: &egui::Context, p: Pos2) -> Rect {
        let (s, o) = (self.scale, self.origin);
        let pts = |r: Rect| Rect::from_min_max(o + r.min.to_vec2() / s, o + r.max.to_vec2() / s);
        self.screens
            .iter()
            .map(|m| pts(m.px))
            .min_by(|a, b| a.distance_to_pos(p).total_cmp(&b.distance_to_pos(p)))
            .unwrap_or_else(|| ctx.screen_rect())
    }

    /// Where toolbars go: the monitor holding the selection's centre.
    fn bar_screen(&self, ctx: &egui::Context) -> Rect {
        match self.selection {
            Some(sel) => self.screen_at(ctx, sel.center()),
            None => ctx.screen_rect(),
        }
    }

    /// The monitor under `p` (points), when there is one.
    fn monitor_at(&self, p: Pos2) -> Option<Rect> {
        let (s, o) = (self.scale, self.origin);
        self.screens
            .iter()
            .map(|m| Rect::from_min_max(o + m.px.min.to_vec2() / s, o + m.px.max.to_vec2() / s))
            .find(|r| r.contains(p))
    }

    /// Push the current size into the mark being drawn, so scrolling mid-stroke works.
    fn apply_width_to_current(&mut self) {
        let w = self.width;
        match self.current.as_mut() {
            Some(Mark::Rect { width, .. }) | Some(Mark::Line { width, .. }) => *width = w,
            // The marker is the translucent pen and is drawn 4x wider.
            Some(Mark::Pen { width, color, .. }) => {
                *width = if color.a() < 255 { w * 4.0 } else { w }
            }
            Some(Mark::Effect { kind, strength, .. }) => *strength = effect_strength(*kind, w),
            Some(Mark::Erase { width, .. }) => *width = w * ERASER_SCALE,
            Some(Mark::Step { size, .. }) => *size = step_radius(w),
            _ => {}
        }
    }

    /// Little preview next to the cursor while the size is being changed.
    fn draw_size_hint(&self, ctx: &egui::Context, hover: Pos2) {
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("pixtack-size-hint"),
        ));
        let (diameter, label) = match self.tool {
            Tool::Text => (self.text_size(), format!("{:.0} pt", self.text_size())),
            Tool::Marker => (self.width * 4.0, format!("{:.1}", self.width)),
            Tool::Step => (step_radius(self.width) * 2.0, format!("{:.1}", self.width)),
            Tool::Eraser => (self.width * ERASER_SCALE, format!("{:.1}", self.width)),
            Tool::Mosaic | Tool::Blur => (
                self.width * 2.0 + 6.0,
                format!("strength {:.1}", self.width),
            ),
            _ => (self.width, format!("{:.1}", self.width)),
        };
        let c = hover + vec2(diameter / 2.0 + 22.0, -diameter / 2.0 - 14.0);
        let dot = if matches!(self.tool, Tool::Mosaic | Tool::Blur | Tool::Text | Tool::Eraser) {
            Color32::from_gray(230)
        } else {
            self.color
        };
        p.circle(
            c,
            diameter / 2.0 + 2.0,
            Color32::from_black_alpha(160),
            Stroke::NONE,
        );
        p.circle_filled(c, (diameter / 2.0).max(1.0), dot);
        let at = c + vec2(diameter / 2.0 + 8.0, 0.0);
        let font = FontId::proportional(12.0);
        p.text(
            at + vec2(1.0, 1.0),
            Align2::LEFT_CENTER,
            &label,
            font.clone(),
            Color32::BLACK,
        );
        p.text(at, Align2::LEFT_CENTER, &label, font, Color32::WHITE);
    }

    // ---------- save without asking ----------

    /// Save into the settings' folder on a background thread; `poll_ocr`
    /// shows "Saved to …" and closes.
    fn start_quick_save(&mut self, ctx: &egui::Context) {
        if self.save_job.is_some() || self.close_at.is_some() || self.selection.is_none() {
            return;
        }
        self.commit_text();
        if self.effects_dirty {
            self.rebuild_effects(ctx);
        }
        let (img, settings) = (self.render(), self.settings.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(output::save_to_folder(&img, &settings));
            ctx.request_repaint();
        });
        self.save_job = Some(rx);
        self.notice = Some(("Saving…".to_owned(), f64::INFINITY));
    }

    // ---------- OCR ----------

    /// Read the text in the selection (as it looks now, marks included) on a
    /// background thread; `poll_ocr` picks up the result.
    fn start_ocr(&mut self, ctx: &egui::Context) {
        if self.ocr_job.is_some() || self.close_at.is_some() || self.selection.is_none() {
            return;
        }
        self.commit_text();
        if self.effects_dirty {
            self.rebuild_effects(ctx);
        }
        let img = self.render();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::ocr::recognize(&img));
            ctx.request_repaint();
        });
        self.ocr_job = Some(rx);
        self.notice = Some(("Reading text…".to_owned(), f64::INFINITY));
    }

    fn poll_ocr(&mut self, ctx: &egui::Context, now: f64) {
        use std::sync::mpsc::TryRecvError;
        if let Some(rx) = &self.save_job {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(path)) => {
                    self.save_job = None;
                    let folder = path
                        .parent()
                        .and_then(|d| d.file_name())
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    self.notice = Some((format!("Saved to {folder}"), now + 0.8));
                    self.close_at = Some(now + 0.8);
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    // Couldn't write there (no permission, disk full...): ask instead.
                    if let Ok(Err(e)) = rx.try_recv() {
                        crate::log::error!("could not save into the folder: {e:#}");
                    }
                    self.save_job = None;
                    self.notice = None;
                    self.settings.save_without_asking = false;
                    self.finish(ctx, Some(Action::Save));
                    return;
                }
            }
        }
        if let Some(rx) = &self.ocr_job {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(anyhow!("OCR stopped unexpectedly")),
                Ok(r) => r,
            };
            self.ocr_job = None;
            match result {
                Ok(t) if t.lines > 0 => {
                    // Copied once the overlay has closed, like a picked color.
                    self.notice = Some((t.summary(), now + 0.7));
                    self.close_at = Some(now + 0.7);
                    *self.outcome.lock().unwrap() = Some(Done::Text(t.text));
                }
                Ok(t) => self.notice = Some((t.summary(), now + 1.5)),
                Err(e) => {
                    crate::log::error!("OCR failed: {e:#}");
                    self.notice = Some((e.to_string(), now + 4.0));
                }
            }
        }
        if let Some(t) = self.close_at {
            if now >= t {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some((_, until)) = &self.notice {
            if now >= *until {
                self.notice = None;
            } else if until.is_finite() {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            }
        }
    }

    /// The OCR message, centred on the selection.
    fn draw_notice(&self, ctx: &egui::Context) {
        let Some((msg, _)) = &self.notice else { return };
        let at = self.selection.map_or(ctx.screen_rect().center(), |r| r.center());
        egui::Area::new(egui::Id::new("pixtack-notice"))
            .order(egui::Order::Tooltip)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(egui::RichText::new(msg).size(15.0).strong());
                });
            });
    }

    fn finish_color(&mut self, ctx: &egui::Context, text: String) {
        *self.outcome.lock().unwrap() = Some(Done::Text(text));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // ---------- window detection & color picking ----------

    /// The front-most window under `p` (in egui points), if any.
    fn window_at(&self, p: Pos2) -> Option<Rect> {
        let (s, o) = (self.scale, self.origin);
        self.windows
            .iter()
            .map(|r| Rect::from_min_max(o + r.min.to_vec2() / s, o + r.max.to_vec2() / s))
            .find(|r| r.contains(p))
    }

    /// Capture pixel under a point, clamped to the image.
    fn pixel_at(&self, p: Pos2) -> (u32, u32) {
        let x = ((p.x - self.origin.x) * self.scale).floor().max(0.0) as u32;
        let y = ((p.y - self.origin.y) * self.scale).floor().max(0.0) as u32;
        (x.min(self.shot().width - 1), y.min(self.shot().height - 1))
    }

    fn color_text(&self, x: u32, y: u32) -> String {
        let i = ((y * self.shot().width + x) * 4) as usize;
        let [r, g, b] = [
            self.shot().rgba[i],
            self.shot().rgba[i + 1],
            self.shot().rgba[i + 2],
        ];
        if self.color_hex {
            format!("#{r:02X}{g:02X}{b:02X}")
        } else {
            format!("RGB({r}, {g}, {b})")
        }
    }

    /// The magnifier next to the cursor: zoomed pixels, position and color.
    fn draw_magnifier(&self, ctx: &egui::Context, tex_id: egui::TextureId, hover: Pos2) {
        const N: i64 = 15; // pixels across (odd, so there's a centre pixel)
        const CELL: f32 = 8.0;
        let size = N as f32 * CELL;
        let info_h = 54.0;
        let screen = self.screen_at(ctx, hover);

        let (px, py) = self.pixel_at(hover);
        let (w, h) = (self.shot().width as f32, self.shot().height as f32);
        let half = (N / 2) as f32;
        let uv = Rect::from_min_max(
            pos2((px as f32 - half) / w, (py as f32 - half) / h),
            pos2((px as f32 + half + 1.0) / w, (py as f32 + half + 1.0) / h),
        );

        let mut at = hover + vec2(20.0, 20.0);
        if at.x + size > screen.max.x {
            at.x = hover.x - 20.0 - size;
        }
        if at.y + size + info_h > screen.max.y {
            at.y = hover.y - 20.0 - size - info_h;
        }
        let mag = Rect::from_min_size(at, vec2(size, size));
        let info = Rect::from_min_size(pos2(at.x, mag.max.y), vec2(size, info_h));

        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("pixtack-magnifier"),
        ));
        p.rect_filled(
            mag.union(info).expand(1.0),
            0.0,
            Color32::from_black_alpha(220),
        );
        p.image(tex_id, mag, uv, Color32::WHITE);

        // Crosshair through the centre pixel.
        let tint = Color32::from_rgba_unmultiplied(0, 174, 255, 70);
        let c0 = at + vec2(half * CELL, half * CELL);
        p.rect_filled(
            Rect::from_min_size(pos2(mag.min.x, c0.y), vec2(size, CELL)),
            0.0,
            tint,
        );
        p.rect_filled(
            Rect::from_min_size(pos2(c0.x, mag.min.y), vec2(CELL, size)),
            0.0,
            tint,
        );
        p.rect_stroke(
            Rect::from_min_size(c0, vec2(CELL, CELL)),
            0.0,
            Stroke::new(1.0_f32, Color32::WHITE),
        );
        p.rect_stroke(mag, 0.0, Stroke::new(1.0_f32, ACCENT));

        let i = ((py * self.shot().width + px) * 4) as usize;
        let swatch = Color32::from_rgb(
            self.shot().rgba[i],
            self.shot().rgba[i + 1],
            self.shot().rgba[i + 2],
        );
        let font = FontId::proportional(12.0);
        let line = |n: f32| pos2(info.min.x + 6.0, info.min.y + 4.0 + n * 16.0);
        p.text(
            line(0.0),
            Align2::LEFT_TOP,
            format!("({px}, {py})"),
            font.clone(),
            Color32::WHITE,
        );
        let sw = Rect::from_min_size(line(1.0) + vec2(0.0, 1.0), vec2(12.0, 12.0));
        p.rect_filled(sw, 2.0, swatch);
        p.rect_stroke(sw, 2.0, Stroke::new(1.0_f32, Color32::WHITE));
        p.text(
            line(1.0) + vec2(18.0, 0.0),
            Align2::LEFT_TOP,
            self.color_text(px, py),
            font.clone(),
            Color32::WHITE,
        );
        p.text(
            line(2.0),
            Align2::LEFT_TOP,
            "C copy  ·  Shift HEX/RGB",
            font,
            Color32::from_gray(170),
        );
    }

    // ---------- history ----------

    /// Remember the marks as they are now, before changing them.
    fn snapshot(&mut self) {
        self.history.push(self.marks.clone());
        self.future.clear();
    }

    /// Drop the last snapshot if nothing actually changed since it (e.g. a click
    /// on a mark without moving it).
    fn drop_snapshot_if_unchanged(&mut self) {
        if self.history.last() == Some(&self.marks) {
            self.history.pop();
        }
    }

    fn push_mark(&mut self, m: Mark) {
        self.snapshot();
        if matches!(m, Mark::Effect { .. }) || (is_erase(Some(&m)) && self.has_effects()) {
            self.effects_dirty = true;
        }
        self.marks.push(m);
    }

    fn has_effects(&self) -> bool {
        self.marks.iter().any(|m| matches!(m, Mark::Effect { .. }))
    }

    fn undo(&mut self) {
        if let Some(prev) = self.history.pop() {
            let cur = std::mem::replace(&mut self.marks, prev);
            self.future.push(cur);
            self.after_history_jump();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            let cur = std::mem::replace(&mut self.marks, next);
            self.history.push(cur);
            self.after_history_jump();
        }
    }

    fn after_history_jump(&mut self) {
        self.unpick();
        // Mosaic/blur live in the pixels, so rebuild them if there are any.
        let has_effect = |ms: &[Mark]| ms.iter().any(|m| matches!(m, Mark::Effect { .. }));
        if has_effect(&self.marks)
            || self.history.last().is_some_and(|m| has_effect(m))
            || self.future.last().is_some_and(|m| has_effect(m))
        {
            self.effects_dirty = true;
        }
    }

    fn delete_picked(&mut self) {
        let picks = self.picks();
        self.unpick();
        if picks.is_empty() {
            return;
        }
        self.snapshot();
        for i in picks.into_iter().rev() {
            if matches!(self.marks.remove(i), Mark::Effect { .. }) {
                self.effects_dirty = true;
            }
        }
    }

    /// All picked marks, in drawing order (none unless `picked` is set).
    fn picks(&self) -> Vec<usize> {
        let Some(p) = self.picked.filter(|&i| i < self.marks.len()) else { return Vec::new() };
        let mut v: Vec<usize> =
            self.group.iter().copied().filter(|&i| i < self.marks.len()).collect();
        v.push(p);
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The picked mark when exactly one is picked (it gets resize grips).
    fn single_pick(&self) -> Option<usize> {
        let picks = self.picks();
        (picks.len() == 1).then(|| picks[0])
    }

    fn unpick(&mut self) {
        self.picked = None;
        self.group.clear();
    }

    /// Shift+click: add mark `i` to the picks, or take it out if it's in.
    fn toggle_pick(&mut self, i: usize) {
        let mut picks = self.picks();
        if let Some(k) = picks.iter().position(|&j| j == i) {
            picks.remove(k);
            self.unpick();
            if let Some(last) = picks.pop() {
                self.pick(last);
                self.group = picks;
            }
        } else {
            self.pick(i); // its size and colour go to the toolbar
            self.group = picks;
        }
    }

    /// Pick all of `marks` (the last one fills the toolbar), or none.
    fn pick_all(&mut self, mut marks: Vec<usize>) {
        self.unpick();
        if let Some(last) = marks.pop() {
            self.pick(last);
            self.group = marks;
        }
    }

    /// Ctrl+D: copies of the picked marks, a little down and right, picked instead.
    fn duplicate_picked(&mut self) {
        let picks = self.picks();
        if picks.is_empty() {
            return;
        }
        self.snapshot();
        let start = self.marks.len();
        let mut next = self.next_step();
        for i in picks {
            let mut m = self.marks[i].clone();
            translate_mark(&mut m, vec2(16.0, 16.0));
            if let Mark::Step { n, .. } = &mut m {
                (*n, next) = (next, next + 1); // a copied step is the next step
            }
            self.effects_dirty |= matches!(m, Mark::Effect { .. });
            self.marks.push(m);
        }
        self.pick_all((start..self.marks.len()).collect());
    }

    /// Pick mark `i` (only it) and load its size and colour into the toolbar.
    fn pick(&mut self, i: usize) {
        self.group.clear();
        self.picked = Some(i);
        let Some(m) = self.marks.get(i) else { return };
        let (width, color) = match m {
            Mark::Rect { width, color, .. } | Mark::Line { width, color, .. } => (*width, *color),
            Mark::Pen { width, color, .. } if color.a() < 255 => {
                // Marker: drawn 4x wider and translucent.
                let [r, g, b, _] = color.to_srgba_unmultiplied();
                (width / 4.0, Color32::from_rgb(r, g, b))
            }
            Mark::Pen { width, color, .. } => (*width, *color),
            Mark::Text { size, color, .. } => (width_for_text(*size), *color),
            Mark::Effect { kind, strength, .. } => {
                let w = match kind {
                    Effect::Mosaic => (strength - 4.0) / 2.0,
                    Effect::Blur => (strength - 3.0) / 1.5,
                }; // inverse of effect_strength
                (w, self.color)
            }
            Mark::Erase { width, .. } => (width / ERASER_SCALE, self.color),
            Mark::EraseArea { .. } => (self.width, self.color),
            Mark::Step { size, color, .. } => ((size - 8.0) / 2.0, *color), // inverse of step_radius
        };
        self.width = width.clamp(1.0, 12.0);
        self.color = color;
    }

    /// Apply the toolbar's size and/or colour to the picked marks.
    fn restyle_picked(&mut self, now: f64, size: bool, color: bool) {
        let picks = self.picks();
        if picks.is_empty() {
            return;
        }
        if now - self.restyled_at > 0.6 {
            self.snapshot();
        }
        self.restyled_at = now;
        for i in picks {
            self.restyle_mark(i, size, color);
        }
        self.drop_snapshot_if_unchanged();
    }

    fn restyle_mark(&mut self, i: usize, size: bool, color: bool) {
        let (w, c, text_size) = (self.width, self.color, self.text_size());
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        match &mut self.marks[i] {
            Mark::Rect { width, color: mc, .. } | Mark::Line { width, color: mc, .. } => {
                if size {
                    *width = w;
                }
                if color {
                    *mc = c;
                }
            }
            Mark::Pen { width, color: mc, .. } => {
                let marker = mc.a() < 255;
                if size {
                    *width = if marker { w * 4.0 } else { w };
                }
                if color {
                    *mc = if marker { Color32::from_rgba_unmultiplied(r, g, b, 100) } else { c };
                }
            }
            Mark::Text { size: ts, color: mc, .. } => {
                if size {
                    *ts = text_size;
                }
                if color {
                    *mc = c;
                }
            }
            Mark::Effect { kind, strength, .. } => {
                if size {
                    *strength = effect_strength(*kind, w);
                    self.effects_dirty = true;
                }
            }
            Mark::Erase { width, .. } => {
                if size {
                    *width = w * ERASER_SCALE;
                }
            }
            Mark::EraseArea { .. } => {}
            Mark::Step { size: st, color: mc, .. } => {
                if size {
                    *st = step_radius(w);
                }
                if color {
                    *mc = c;
                }
            }
        }
    }

    /// Topmost mark under `p`, if any.
    fn hit_mark(&self, ctx: &egui::Context, p: Pos2) -> Option<usize> {
        self.marks.iter().rposition(|m| mark_hit(ctx, m, p))
    }

    /// Open an existing text mark for editing again.
    fn reedit_text(&mut self, i: usize) {
        self.snapshot();
        if let Mark::Text {
            pos,
            text,
            color,
            size,
            style,
        } = self.marks.remove(i)
        {
            self.color = color;
            self.text_style = style;
            self.width = width_for_text(size);
            self.text_counter += 1;
            self.typing = Some(Typing {
                pos,
                text,
                id: self.text_counter,
                want_focus: true,
                reedit: true,
            });
        }
        self.unpick();
    }

    // ---------- text ----------

    fn start_text(&mut self, p: Pos2) {
        self.text_counter += 1;
        self.typing = Some(Typing {
            pos: p,
            text: String::new(),
            id: self.text_counter,
            want_focus: true,
            reedit: false,
        });
    }

    fn commit_text(&mut self) {
        if let Some(t) = self.typing.take() {
            if !t.text.trim().is_empty() {
                let (color, size, style) = (self.color, self.text_size(), self.text_style);
                let mark = Mark::Text {
                    pos: t.pos,
                    text: t.text,
                    color,
                    size,
                    style,
                };
                if t.reedit {
                    self.marks.push(mark); // already in the history
                } else {
                    self.push_mark(mark);
                }
                self.pick(self.marks.len() - 1);
            }
        }
    }

    // ---------- coordinates & effects ----------

    /// A rect in egui points → clamped pixel bounds (x0, y0, x1, y1) on the full capture.
    fn px_rect(&self, r: Rect) -> (u32, u32, u32, u32) {
        let (s, o) = (self.scale, self.origin);
        let px = |v: f32, lim: u32| (v.round().max(0.0) as u32).min(lim);
        let (w, h) = (self.shot().width, self.shot().height);
        (
            px((r.min.x - o.x) * s, w),
            px((r.min.y - o.y) * s, h),
            px((r.max.x - o.x) * s, w),
            px((r.max.y - o.y) * s, h),
        )
    }

    /// What the editor shows: the capture with mosaic/blur applied.
    fn shot(&self) -> &Shot {
        self.effected.as_ref().unwrap_or(&self.original)
    }

    /// Re-apply every mosaic/blur and upload the pixels that changed.
    fn rebuild_effects(&mut self, ctx: &egui::Context) {
        // In drawing order, so an eraser stroke wipes the mosaic/blur drawn
        // before it (back to the original pixels) but not the ones after it.
        enum Job {
            Effect((u32, u32, u32, u32), Effect, f32),
            Brush(Vec<[f32; 2]>, f32),
            Area((u32, u32, u32, u32)),
        }
        let (o, s) = (self.origin, self.scale);
        let to_px = |p: &Pos2| [(p.x - o.x) * s, (p.y - o.y) * s];
        let jobs: Vec<Job> = self
            .marks
            .iter()
            .chain(self.current.as_ref().filter(|m| is_erase(Some(*m))))
            .filter_map(|m| match m {
                Mark::Effect {
                    a,
                    b,
                    kind,
                    strength,
                } => Some(Job::Effect(self.px_rect(Rect::from_two_pos(*a, *b)), *kind, *strength)),
                Mark::Erase { points, width } => {
                    Some(Job::Brush(points.iter().map(to_px).collect(), width * s))
                }
                Mark::EraseArea { a, b } => Some(Job::Area(self.px_rect(Rect::from_two_pos(*a, *b)))),
                _ => None,
            })
            .collect();

        // Only pixels the jobs touch now, or touched last time, can change.
        let (w, h) = (self.original.width, self.original.height);
        let mut now = None;
        let mut any_effect = false;
        for job in &jobs {
            let r = match job {
                Job::Effect(r, ..) => {
                    any_effect = true;
                    *r
                }
                Job::Area(r) => *r,
                Job::Brush(pts, bw) => stroke_bounds(pts, *bw, w, h),
            };
            now = union_px(now, Some(r));
        }
        let dirty = union_px(now, self.effects_px.take());
        self.effects_px = if any_effect { now } else { None };

        if !any_effect {
            self.effected = None; // no second copy while it would equal the original
        } else {
            let original = &self.original;
            let shot = self.effected.get_or_insert_with(|| original.clone());
            if let Some((x0, y0, x1, y1)) = dirty {
                raster::restore_rect(shot, original, x0, y0, x1, y1);
            }
            let mut applied = false;
            for job in jobs {
                match job {
                    Job::Effect((x0, y0, x1, y1), kind, strength) => {
                        applied = true;
                        let amount = (strength * s).round().max(1.0);
                        match kind {
                            Effect::Mosaic => raster::pixelate(shot, x0, y0, x1, y1, amount as u32),
                            Effect::Blur => raster::blur(shot, x0, y0, x1, y1, amount as usize),
                        }
                    }
                    // Nothing to wipe until some mosaic/blur exists.
                    Job::Brush(pts, bw) if applied => {
                        raster::restore_polyline(shot, original, &pts, bw)
                    }
                    Job::Area((x0, y0, x1, y1)) if applied => {
                        raster::restore_rect(shot, original, x0, y0, x1, y1)
                    }
                    _ => {}
                }
            }
        }

        let shot = self.effected.as_ref().unwrap_or(&self.original);
        match (self.texture.as_mut(), dirty) {
            (None, _) => {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [shot.width as usize, shot.height as usize],
                    &shot.rgba,
                );
                self.texture = Some(ctx.load_texture("screenshot", img, tex_options()));
            }
            (Some(t), Some((x0, y0, x1, y1))) if x1 > x0 && y1 > y0 => {
                t.set_partial([x0 as usize, y0 as usize], region(shot, x0, y0, x1, y1), tex_options())
            }
            _ => {}
        }
        self.effects_dirty = false;
    }

    // ---------- drawing ----------

    fn new_mark(&self, p: Pos2) -> Option<Mark> {
        let (color, width) = (self.color, self.width);
        Some(match self.tool {
            Tool::Select | Tool::Text => return None,
            Tool::Rect => Mark::Rect {
                a: p,
                b: p,
                color,
                width,
                ellipse: self.ellipse,
                filled: self.filled,
            },
            Tool::Line | Tool::Arrow => Mark::Line {
                a: p,
                b: p,
                mid: p,
                arrow: self.tool == Tool::Arrow,
                color,
                width,
            },
            Tool::Pen => Mark::Pen {
                points: vec![p],
                color,
                width,
            },
            Tool::Marker => {
                let [r, g, b, _] = color.to_srgba_unmultiplied();
                Mark::Pen {
                    points: vec![p],
                    color: Color32::from_rgba_unmultiplied(r, g, b, 100),
                    width: width * 4.0,
                }
            }
            Tool::Eraser if self.eraser_area => Mark::EraseArea { a: p, b: p },
            Tool::Eraser => Mark::Erase {
                points: vec![p],
                width: width * ERASER_SCALE,
            },
            Tool::Mosaic => Mark::Effect {
                a: p,
                b: p,
                kind: Effect::Mosaic,
                strength: effect_strength(Effect::Mosaic, width),
            },
            Tool::Blur => Mark::Effect {
                a: p,
                b: p,
                kind: Effect::Blur,
                strength: effect_strength(Effect::Blur, width),
            },
            Tool::Step => Mark::Step {
                pos: p,
                n: self.next_step(),
                color,
                size: step_radius(width),
            },
        })
    }

    /// The number the next step circle gets: one more than the highest so far.
    fn next_step(&self) -> u32 {
        let top = self.marks.iter().filter_map(|m| match m {
            Mark::Step { n, .. } => Some(*n),
            _ => None,
        });
        top.max().unwrap_or(0) + 1
    }

    fn bend_handle_at(&self, p: Pos2) -> Option<usize> {
        self.marks.iter().rposition(
            |m| matches!(m, Mark::Line { mid, .. } if mid.distance(p) <= HANDLE_RADIUS + 4.0),
        )
    }

    /// A resize grip of the picked box-shaped mark under `p`, if any.
    fn mark_grip_at(&self, p: Pos2) -> Option<(usize, Edges)> {
        let i = self.single_pick()?;
        let r = self.marks.get(i).and_then(mark_box)?;
        grip_at(r, p).map(|e| (i, e))
    }

    /// An end handle of the picked line / arrow under `p`: (index, is the `b` end).
    fn line_end_at(&self, p: Pos2) -> Option<(usize, bool)> {
        let i = self.single_pick()?;
        let Some(Mark::Line { a, b, .. }) = self.marks.get(i) else { return None };
        let near = |q: &Pos2| q.distance(p) <= HANDLE_RADIUS + 4.0;
        // The `b` end first: it was drawn last, and wins when the line is tiny.
        [(b, true), (a, false)].into_iter().find(|(q, _)| near(q)).map(|(_, e)| (i, e))
    }

    /// The picked text's area, if the picked mark is text.
    fn picked_text_bounds(&self, ctx: &egui::Context) -> Option<(usize, Rect)> {
        let i = self.single_pick()?;
        match self.marks.get(i)? {
            Mark::Text { pos, text, size, style, .. } => {
                Some((i, text_bounds(ctx, *pos, text, *size, *style)))
            }
            _ => None,
        }
    }

    /// A corner grip of the picked text under `p`: (index, its area, the opposite corner).
    fn text_grip_at(&self, ctx: &egui::Context, p: Pos2) -> Option<(usize, Rect, Pos2)> {
        let (i, r) = self.picked_text_bounds(ctx)?;
        let near = |g: Pos2| (g.x - p.x).abs() <= GRIP + 4.0 && (g.y - p.y).abs() <= GRIP + 4.0;
        // The grips are drawn just outside the text; the scaling uses its real corners.
        let j = text_corners(r.expand(4.0)).into_iter().position(near)?;
        let g = text_corners(r)[j];
        Some((i, r, r.center() + (r.center() - g)))
    }

    fn begin_drag(&mut self, ctx: &egui::Context, sel: Rect, o: Pos2) -> Drag {
        if self.tool != Tool::Eraser {
            if let Some((index, edges)) = self.mark_grip_at(o) {
                self.snapshot();
                return Drag::ResizeMark { index, edges };
            }
            if let Some((index, start, anchor)) = self.text_grip_at(ctx, o) {
                if let Some(Mark::Text { size, pos, .. }) = self.marks.get(index) {
                    let (start_size, start_pos) = (*size, *pos);
                    self.snapshot();
                    return Drag::ResizeText { index, anchor, start, start_size, start_pos };
                }
            }
            if let Some((index, b_end)) = self.line_end_at(o) {
                self.snapshot();
                return Drag::LineEnd { index, b_end };
            }
        }
        if let Some(e) = grip_at(sel, o) {
            return Drag::Resize(e);
        }
        // The eraser wipes over marks instead of grabbing them.
        let grab = self.tool != Tool::Eraser;
        if let Some(i) = self.bend_handle_at(o).filter(|_| grab) {
            self.snapshot();
            return Drag::Bend(i);
        }
        // Pressing on an existing mark (with any other tool) moves it, and the
        // other picked marks with it. Shift adds it to the picks first.
        if let Some(i) = self.hit_mark(ctx, o).filter(|_| grab && sel.contains(o)) {
            self.snapshot();
            if !self.picks().contains(&i) {
                if self.shift_down {
                    self.toggle_pick(i);
                } else {
                    self.pick(i);
                }
            }
            return Drag::MoveMark { index: i, last: o };
        }
        if self.tool == Tool::Select && self.shift_down && sel.contains(o) {
            return Drag::PickArea { from: o, to: o };
        }
        self.unpick();
        if self.tool == Tool::Select {
            return if sel.contains(o) {
                Drag::Move {
                    start: sel,
                    from: o,
                }
            } else {
                Drag::None
            };
        }
        match self.new_mark(o.clamp(sel.min, sel.max)) {
            Some(m) => {
                self.current = Some(m);
                Drag::Draw
            }
            None => Drag::None,
        }
    }

    fn continue_drag(&mut self, p: Pos2, screen: Rect) {
        let Some(sel) = self.selection else { return };
        match self.drag {
            Drag::None => {}
            Drag::Resize(mut e) => {
                let r = resize_rect(sel, &mut e, p.clamp(screen.min, screen.max));
                self.drag = Drag::Resize(e);
                self.selection = Some(r);
            }
            Drag::ResizeMark { index, mut edges } => {
                let mut p = p.clamp(sel.min, sel.max);
                let shift = self.shift_down;
                let Some(m) = self.marks.get_mut(index) else { return };
                let Some(r) = mark_box(m) else { return };
                // Shift on a corner grip: keep it a square / circle.
                if shift && (edges.l || edges.r) && (edges.t || edges.b) {
                    let anchor = pos2(
                        if edges.l { r.max.x } else { r.min.x },
                        if edges.t { r.max.y } else { r.min.y },
                    );
                    p = constrain(anchor, p, true, sel);
                }
                let r = resize_rect(r, &mut edges, p);
                if let Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } = m {
                    (*a, *b) = (r.min, r.max);
                }
                if matches!(m, Mark::Effect { .. }) {
                    self.effects_dirty = true; // follow the mouse (throttled in update)
                }
                self.drag = Drag::ResizeMark { index, edges };
            }
            Drag::ResizeText { index, anchor, start, start_size, start_pos } => {
                let p = p.clamp(sel.min, sel.max);
                // How far along the anchor → grabbed-corner diagonal the pointer is.
                let corner = start.center() + (start.center() - anchor);
                let diag = corner - anchor;
                let k = (p - anchor).dot(diag) / diag.length_sq().max(1.0);
                let size = (start_size * k).clamp(TEXT_MIN, TEXT_MAX);
                let k = size / start_size;
                let w = start.size() * k;
                let min = pos2(
                    if diag.x > 0.0 { anchor.x } else { anchor.x - w.x },
                    if diag.y > 0.0 { anchor.y } else { anchor.y - w.y },
                );
                if let Some(Mark::Text { pos, size: ts, .. }) = self.marks.get_mut(index) {
                    *ts = size;
                    *pos = min + (start_pos - start.min) * k;
                }
            }
            Drag::LineEnd { index, b_end } => {
                let p = p.clamp(sel.min, sel.max);
                let shift = self.shift_down;
                if let Some(Mark::Line { a, b, mid, .. }) = self.marks.get_mut(index) {
                    // Keep the bend: the middle dot keeps its offset from the midpoint.
                    let bend = *mid - a.lerp(*b, 0.5);
                    let other = if b_end { *a } else { *b };
                    let p = if shift { constrain(other, p, false, sel) } else { p };
                    if b_end {
                        *b = p;
                    } else {
                        *a = p;
                    }
                    *mid = a.lerp(*b, 0.5) + bend;
                }
            }
            Drag::Move { start, from } => {
                let r = start.translate(p - from);
                self.selection = Some(keep_inside(r, screen));
            }
            Drag::Bend(i) => {
                if let Some(Mark::Line { mid, .. }) = self.marks.get_mut(i) {
                    *mid = p.clamp(sel.min, sel.max);
                }
            }
            Drag::MoveMark { index, last } => {
                let p = p.clamp(sel.min, sel.max);
                let mut moving = self.picks();
                if !moving.contains(&index) {
                    moving = vec![index];
                }
                for i in moving {
                    if let Some(m) = self.marks.get_mut(i) {
                        translate_mark(m, p - last);
                        if matches!(m, Mark::Effect { .. }) && p != last {
                            self.effects_dirty = true; // follow the mouse (throttled in update)
                        }
                    }
                }
                self.drag = Drag::MoveMark { index, last: p };
            }
            Drag::PickArea { from, .. } => {
                self.drag = Drag::PickArea { from, to: p.clamp(sel.min, sel.max) };
            }
            Drag::Draw => {
                let p = p.clamp(sel.min, sel.max);
                let shift = self.shift_down;
                match self.current.as_mut() {
                    Some(Mark::Rect { a, b, .. }) => {
                        *b = if shift { constrain(*a, p, true, sel) } else { p };
                    }
                    Some(Mark::Effect { b, .. }) | Some(Mark::EraseArea { b, .. }) => *b = p,
                    Some(Mark::Step { pos, .. }) => *pos = p, // dragged into place
                    Some(Mark::Line { a, b, mid, .. }) => {
                        let p = if shift { constrain(*a, p, false, sel) } else { p };
                        *b = p;
                        *mid = a.lerp(p, 0.5); // straight while drawing
                    }
                    Some(Mark::Pen { points, .. }) | Some(Mark::Erase { points, .. })
                        if points.last().is_none_or(|l| l.distance(p) > 1.0) =>
                    {
                        points.push(p);
                    }
                    _ => {}
                }
                if is_erase(self.current.as_ref()) && self.has_effects() {
                    self.effects_dirty = true; // show mosaic/blur being erased
                }
            }
        }
    }

    /// End of a Shift+drag rectangle: add every mark it touches to the picks.
    fn finish_pick_area(&mut self, ctx: &egui::Context) {
        let Drag::PickArea { from, to } = self.drag else { return };
        let area = Rect::from_two_pos(from, to);
        let mut picks = self.picks();
        for (i, m) in self.marks.iter().enumerate() {
            if !is_erase(Some(m)) && mark_bounds(ctx, m).intersects(area) && !picks.contains(&i) {
                picks.push(i);
            }
        }
        self.pick_all(picks);
        self.drag = Drag::None;
    }

    fn end_drag(&mut self) {
        if let Drag::ResizeText { index, .. } = self.drag {
            self.pick(index); // show the new size in the toolbar
        }
        if let Drag::MoveMark { index, .. }
        | Drag::ResizeMark { index, .. }
        | Drag::ResizeText { index, .. }
        | Drag::LineEnd { index, .. }
        | Drag::Bend(index) = self.drag
        {
            self.drop_snapshot_if_unchanged();
            let moved = self.picks().into_iter().chain([index]);
            if moved.into_iter().any(|i| matches!(self.marks.get(i), Some(Mark::Effect { .. }))) {
                self.effects_dirty = true; // re-apply the mosaic/blur at its new spot
            }
        }
        if let Drag::Draw = self.drag {
            if let Some(m) = self.current.take() {
                let tiny = match &m {
                    Mark::Rect { a, b, .. }
                    | Mark::Effect { a, b, .. }
                    | Mark::EraseArea { a, b } => {
                        let r = Rect::from_two_pos(*a, *b);
                        r.width() < 2.0 || r.height() < 2.0
                    }
                    _ => false,
                };
                if !tiny {
                    // An eraser stroke can't be seen, so don't select it.
                    let pickable = !is_erase(Some(&m));
                    self.push_mark(m);
                    self.unpick();
                    if pickable {
                        self.pick(self.marks.len() - 1);
                    }
                }
            }
        }
        self.drag = Drag::None;
    }

    fn cursor(&self, ctx: &egui::Context, sel: Rect, hover: Pos2) -> CursorIcon {
        match self.drag {
            Drag::Resize(e) | Drag::ResizeMark { edges: e, .. } => return edge_cursor(e),
            Drag::ResizeText { anchor, start, .. } => return corner_cursor(start, anchor),
            Drag::Move { .. } | Drag::Bend(_) | Drag::MoveMark { .. } | Drag::LineEnd { .. } => {
                return CursorIcon::Grabbing
            }
            Drag::Draw | Drag::PickArea { .. } => return CursorIcon::Crosshair,
            Drag::None => {}
        }
        if self.tool != Tool::Eraser {
            if let Some((_, e)) = self.mark_grip_at(hover) {
                return edge_cursor(e);
            }
            if let Some((_, r, anchor)) = self.text_grip_at(ctx, hover) {
                return corner_cursor(r, anchor);
            }
            if self.line_end_at(hover).is_some() {
                return CursorIcon::Grab;
            }
        }
        if let Some(e) = grip_at(sel, hover) {
            return edge_cursor(e);
        }
        if self.tool == Tool::Eraser && sel.contains(hover) {
            return CursorIcon::Crosshair; // plus the brush circle
        }
        if self.bend_handle_at(hover).is_some() {
            return CursorIcon::Grab;
        }
        if sel.contains(hover) && self.hit_mark(ctx, hover).is_some() {
            return CursorIcon::Move;
        }
        if !sel.contains(hover) {
            return CursorIcon::Default;
        }
        match self.tool {
            Tool::Select => CursorIcon::Move,
            Tool::Text => CursorIcon::Text,
            _ => CursorIcon::Crosshair,
        }
    }

    /// Crop the selection and burn the annotations into real pixels.
    fn render(&self) -> Shot {
        let sel = self.selection.expect("render needs a selection");
        let (s, o) = (self.scale, self.origin);
        let (x0, y0, x1, y1) = self.px_rect(sel);
        let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
        let (x0, y0) = (x0.min(self.shot().width - w), y0.min(self.shot().height - h));

        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let row = (w * 4) as usize;
        for y in 0..h as usize {
            let src = ((y0 as usize + y) * self.shot().width as usize + x0 as usize) * 4;
            rgba[y * row..(y + 1) * row].copy_from_slice(&self.shot().rgba[src..src + row]);
        }
        let mut out = Shot {
            width: w,
            height: h,
            rgba,
        };

        // Same font egui shows on screen, so exported text matches.
        let fonts = egui::FontDefinitions::default();
        let font_bytes: Option<&[u8]> = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .and_then(|names| names.first())
            .and_then(|name| fonts.font_data.get(name))
            .map(|data| &data.font[..]);
        let font = font_bytes.and_then(|b| ab_glyph::FontRef::try_from_slice(b).ok());

        let to_px = |p: Pos2| [(p.x - o.x) * s - x0 as f32, (p.y - o.y) * s - y0 as f32];
        // What the eraser brings back: the screenshot with mosaic/blur, no marks.
        let base = self.marks.iter().any(|m| is_erase(Some(m))).then(|| out.clone());
        for mark in &self.marks {
            match mark {
                Mark::Rect { a, b, color, filled: true, ellipse, .. } => {
                    let r = Rect::from_two_pos(*a, *b);
                    let ([x0, y0], [x1, y1]) = (to_px(r.min), to_px(r.max));
                    let c = color.to_srgba_unmultiplied();
                    if *ellipse {
                        raster::fill_ellipse(&mut out, x0, y0, x1, y1, c);
                    } else {
                        let px = |v: f32| v.round().max(0.0) as u32;
                        raster::fill_rect(&mut out, px(x0), px(y0), px(x1), px(y1), c);
                    }
                }
                Mark::Rect { a, b, color, width, ellipse, .. } => {
                    let r = Rect::from_two_pos(*a, *b);
                    let pts: Vec<[f32; 2]> = if *ellipse {
                        ellipse_points(r).into_iter().map(to_px).collect()
                    } else {
                        [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()]
                            .map(to_px)
                            .to_vec()
                    };
                    raster::stroke_polyline(
                        &mut out,
                        &pts,
                        width * s,
                        color.to_srgba_unmultiplied(),
                    );
                }
                Mark::Line {
                    a,
                    b,
                    mid,
                    arrow,
                    color,
                    width,
                } => {
                    let c = color.to_srgba_unmultiplied();
                    let pts: Vec<[f32; 2]> =
                        curve_points(*a, *b, *mid).into_iter().map(to_px).collect();
                    raster::stroke_polyline(&mut out, &pts, width * s, c);
                    if *arrow {
                        let [h1, h2] = arrow_head(control_point(*a, *b, *mid), *b, *width);
                        raster::stroke_polyline(
                            &mut out,
                            &[to_px(h1), to_px(*b), to_px(h2)],
                            width * s,
                            c,
                        );
                    }
                }
                Mark::Pen {
                    points,
                    color,
                    width,
                } => {
                    let pts: Vec<[f32; 2]> = points.iter().copied().map(to_px).collect();
                    raster::stroke_polyline(
                        &mut out,
                        &pts,
                        width * s,
                        color.to_srgba_unmultiplied(),
                    );
                }
                Mark::Text {
                    pos,
                    text,
                    color,
                    size,
                    style,
                } => {
                    if let Some(font) = &font {
                        let [x, y] = to_px(*pos);
                        let px = size * s;
                        let back = contrast(*color).to_srgba_unmultiplied();
                        match style {
                            TextStyle::Plain => {}
                            TextStyle::Outline => {
                                let o = outline_width(*size) * s;
                                for (dx, dy) in OUTLINE_DIRS {
                                    raster::draw_text(
                                        &mut out, font, text, x + dx * o, y + dy * o, px, back,
                                    );
                                }
                            }
                            TextStyle::Box => {
                                let (w, h) = raster::text_size(font, text, px);
                                let pad = box_padding(*size) * s;
                                let r = |v: f32| v.round().max(0.0) as u32;
                                raster::fill_rect(
                                    &mut out,
                                    r(x - pad.x),
                                    r(y - pad.y),
                                    r(x + w + pad.x),
                                    r(y + h + pad.y),
                                    back,
                                );
                            }
                        }
                        raster::draw_text(
                            &mut out,
                            font,
                            text,
                            x,
                            y,
                            px,
                            color.to_srgba_unmultiplied(),
                        );
                    }
                }
                Mark::Step { pos, n, color, size } => {
                    let [x, y] = to_px(*pos);
                    let r = size * s;
                    raster::fill_ellipse(&mut out, x - r, y - r, x + r, y + r, color.to_srgba_unmultiplied());
                    let ring = Rect::from_center_size(*pos, Vec2::splat(size * 2.0));
                    let pts: Vec<[f32; 2]> = ellipse_points(ring).into_iter().map(to_px).collect();
                    raster::stroke_polyline(&mut out, &pts, step_ring(*size) * s, [255; 4]);
                    if let Some(font) = &font {
                        let (text, px) = (n.to_string(), step_font(*size) * s);
                        let (w, h) = raster::text_size(font, &text, px);
                        let c = contrast(*color).to_srgba_unmultiplied();
                        raster::draw_text(&mut out, font, &text, x - w / 2.0, y - h / 2.0, px, c);
                    }
                }
                Mark::Effect { .. } => {} // already baked into self.shot
                Mark::Erase { points, width } => {
                    let pts: Vec<[f32; 2]> = points.iter().copied().map(to_px).collect();
                    if let Some(base) = &base {
                        raster::restore_polyline(&mut out, base, &pts, width * s);
                    }
                }
                Mark::EraseArea { a, b } => {
                    let (p, q) = (to_px(*a), to_px(*b));
                    let px = |v: f32| v.round().max(0.0) as u32;
                    if let Some(base) = &base {
                        raster::restore_rect(
                            &mut out,
                            base,
                            px(p[0].min(q[0])),
                            px(p[1].min(q[1])),
                            px(p[0].max(q[0])),
                            px(p[1].max(q[1])),
                        );
                    }
                }
            }
        }
        out
    }
}

// ---------- geometry helpers ----------

/// The 8 resize grips: corners and edge midpoints.
fn grips(sel: Rect) -> [(Pos2, Edges); 8] {
    let e = |l, r, t, b| Edges { l, r, t, b };
    let c = sel.center();
    [
        (sel.left_top(), e(true, false, true, false)),
        (pos2(c.x, sel.min.y), e(false, false, true, false)),
        (sel.right_top(), e(false, true, true, false)),
        (pos2(sel.max.x, c.y), e(false, true, false, false)),
        (sel.right_bottom(), e(false, true, false, true)),
        (pos2(c.x, sel.max.y), e(false, false, false, true)),
        (sel.left_bottom(), e(true, false, false, true)),
        (pos2(sel.min.x, c.y), e(true, false, false, false)),
    ]
}

/// The rectangle of a mark that can be resized with grips.
fn mark_box(m: &Mark) -> Option<Rect> {
    match m {
        Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } => Some(Rect::from_two_pos(*a, *b)),
        _ => None,
    }
}

/// Move the sides of `r` held by `e` to `p`. Dragging past the opposite
/// side flips which side is held.
fn resize_rect(r: Rect, e: &mut Edges, p: Pos2) -> Rect {
    let mut r = r;
    if e.l {
        r.min.x = p.x;
    }
    if e.r {
        r.max.x = p.x;
    }
    if e.t {
        r.min.y = p.y;
    }
    if e.b {
        r.max.y = p.y;
    }
    if r.min.x > r.max.x {
        std::mem::swap(&mut e.l, &mut e.r);
    }
    if r.min.y > r.max.y {
        std::mem::swap(&mut e.t, &mut e.b);
    }
    Rect::from_two_pos(r.min, r.max)
}

fn grip_at(sel: Rect, p: Pos2) -> Option<Edges> {
    grips(sel)
        .into_iter()
        .find(|(g, _)| (g.x - p.x).abs() <= GRIP + 4.0 && (g.y - p.y).abs() <= GRIP + 4.0)
        .map(|(_, e)| e)
}

/// The 4 corners of a text's area (text resizes from its corners only).
fn text_corners(r: Rect) -> [Pos2; 4] {
    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
}

/// Diagonal resize cursor for the corner of `r` opposite `anchor`.
fn corner_cursor(r: Rect, anchor: Pos2) -> CursorIcon {
    let d = r.center() - anchor;
    if (d.x > 0.0) == (d.y > 0.0) {
        CursorIcon::ResizeNwSe
    } else {
        CursorIcon::ResizeNeSw
    }
}

fn edge_cursor(e: Edges) -> CursorIcon {
    match (e.l || e.r, e.t || e.b) {
        (true, true) if (e.l && e.t) || (e.r && e.b) => CursorIcon::ResizeNwSe,
        (true, true) => CursorIcon::ResizeNeSw,
        (true, false) => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::ResizeVertical,
    }
}

/// Shift `r` so it lies within `screen` (keeping its size).
fn keep_inside(r: Rect, screen: Rect) -> Rect {
    let mut d = Vec2::ZERO;
    if r.min.x < screen.min.x {
        d.x = screen.min.x - r.min.x;
    } else if r.max.x > screen.max.x {
        d.x = screen.max.x - r.max.x;
    }
    if r.min.y < screen.min.y {
        d.y = screen.min.y - r.min.y;
    } else if r.max.y > screen.max.y {
        d.y = screen.max.y - r.max.y;
    }
    r.translate(d)
}

/// The quadratic Bézier control point that makes the curve pass through
/// `mid` at its halfway point, so the bend handle sits right on the line.
fn control_point(a: Pos2, b: Pos2, mid: Pos2) -> Pos2 {
    pos2(
        2.0 * mid.x - 0.5 * (a.x + b.x),
        2.0 * mid.y - 0.5 * (a.y + b.y),
    )
}

/// Sample the curve a → b (through `mid`) as a polyline.
fn curve_points(a: Pos2, b: Pos2, mid: Pos2) -> Vec<Pos2> {
    let c = control_point(a, b, mid);
    let straight = (mid - a.lerp(b, 0.5)).length() < 0.5;
    let n = if straight { 1 } else { 48 };
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            pos2(
                u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
            )
        })
        .collect()
}

/// Arrowhead at `b`; `a` is the direction it comes from
/// (for a curve, its control point, so the head follows the bend).
fn arrow_head(a: Pos2, b: Pos2, width: f32) -> [Pos2; 2] {
    let d = b - a;
    if d.length() < 0.5 {
        return [b, b];
    }
    let dir = d.normalized();
    let perp = vec2(-dir.y, dir.x);
    let len = (width * 4.0).max(12.0);
    [
        b - dir * len + perp * len * 0.5,
        b - dir * len - perp * len * 0.5,
    ]
}

fn translate_mark(m: &mut Mark, d: Vec2) {
    match m {
        Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } | Mark::EraseArea { a, b } => {
            *a += d;
            *b += d;
        }
        Mark::Line { a, b, mid, .. } => {
            *a += d;
            *b += d;
            *mid += d;
        }
        Mark::Pen { points, .. } | Mark::Erase { points, .. } => {
            points.iter_mut().for_each(|p| *p += d)
        }
        Mark::Text { pos, .. } | Mark::Step { pos, .. } => *pos += d,
    }
}

fn text_rect(ctx: &egui::Context, pos: Pos2, text: &str, size: f32) -> Rect {
    let galley =
        ctx.fonts(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE));
    Rect::from_min_size(pos, galley.size())
}

/// The text's area including its outline or box.
fn text_bounds(ctx: &egui::Context, pos: Pos2, text: &str, size: f32, style: TextStyle) -> Rect {
    let r = text_rect(ctx, pos, text, size);
    match style {
        TextStyle::Plain => r,
        TextStyle::Outline => r.expand(outline_width(size)),
        TextStyle::Box => r.expand2(box_padding(size)),
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

fn dist_to_polyline(p: Pos2, pts: &[Pos2]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [only] => p.distance(*only),
        _ => pts
            .windows(2)
            .map(|w| dist_to_segment(p, w[0], w[1]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// Is `p` on the mark? Strokes get a few points of slack so thin lines are easy to grab.
fn mark_hit(ctx: &egui::Context, m: &Mark, p: Pos2) -> bool {
    const SLACK: f32 = 5.0;
    match m {
        Mark::Rect { a, b, filled: true, ellipse, .. } => {
            // Solid: anywhere inside counts.
            let r = Rect::from_two_pos(*a, *b).expand(SLACK);
            if *ellipse {
                let d = (p - r.center()) / (r.size() / 2.0).max(vec2(1.0, 1.0));
                d.length() <= 1.0
            } else {
                r.contains(p)
            }
        }
        Mark::Rect { a, b, width, ellipse: true, .. } => {
            // Only the outline counts, like a rectangle's border.
            dist_to_polyline(p, &ellipse_points(Rect::from_two_pos(*a, *b))) <= width / 2.0 + SLACK
        }
        Mark::Rect { a, b, width, .. } => {
            // Hollow: only the border counts, so marks inside it stay reachable.
            let r = Rect::from_two_pos(*a, *b);
            let tol = width / 2.0 + SLACK;
            r.expand(tol).contains(p) && !r.shrink(tol).contains(p)
        }
        Mark::Line { a, b, mid, width, .. } => {
            dist_to_polyline(p, &curve_points(*a, *b, *mid)) <= width / 2.0 + SLACK
        }
        Mark::Pen { points, width, .. } => dist_to_polyline(p, points) <= width / 2.0 + SLACK,
        Mark::Text { pos, text, size, style, .. } => {
            text_bounds(ctx, *pos, text, *size, *style).expand(3.0).contains(p)
        }
        Mark::Effect { a, b, .. } => Rect::from_two_pos(*a, *b).contains(p),
        Mark::Step { pos, size, .. } => pos.distance(p) <= size + SLACK,
        Mark::Erase { .. } | Mark::EraseArea { .. } => false, // invisible: can't be grabbed
    }
}

/// An eraser stroke as a textured mesh: the screenshot itself, drawn in the
/// shape of a round brush following `points` (radius `r`).
fn erase_mesh(points: &[Pos2], r: f32, (tex, full): Underlay) -> egui::Mesh {
    let mut mesh = egui::Mesh::with_texture(tex);
    let uv = |p: Pos2| pos2((p.x - full.min.x) / full.width(), (p.y - full.min.y) / full.height());
    let mut fan = |pts: &[Pos2]| {
        let base = mesh.vertices.len() as u32;
        for &p in pts {
            mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: uv(p), color: Color32::WHITE });
        }
        for i in 1..pts.len() as u32 - 1 {
            mesh.add_triangle(base, base + i, base + i + 1);
        }
    };
    const SIDES: usize = 20;
    for &c in points {
        let dab: Vec<Pos2> = (0..SIDES)
            .map(|k| {
                let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        fan(&dab);
    }
    for seg in points.windows(2) {
        let d = seg[1] - seg[0];
        if d.length() > 1e-3 {
            let n = vec2(-d.y, d.x).normalized() * r;
            fan(&[seg[0] + n, seg[1] + n, seg[1] - n, seg[0] - n]);
        }
    }
    mesh
}

/// Bounding box of a mark, for the selection outline.
fn mark_bounds(ctx: &egui::Context, m: &Mark) -> Rect {
    let around = |pts: &[Pos2], width: f32| {
        let mut r = Rect::NOTHING;
        pts.iter().for_each(|p| r.extend_with(*p));
        r.expand(width / 2.0)
    };
    match m {
        Mark::Rect { a, b, width, .. } => Rect::from_two_pos(*a, *b).expand(width / 2.0),
        Mark::Line { a, b, mid, width, .. } => around(&curve_points(*a, *b, *mid), *width),
        Mark::Pen { points, width, .. } => around(points, *width),
        Mark::Text { pos, text, size, style, .. } => text_bounds(ctx, *pos, text, *size, *style),
        Mark::Effect { a, b, .. } => Rect::from_two_pos(*a, *b),
        Mark::Erase { points, width } => around(points, *width),
        Mark::EraseArea { a, b } => Rect::from_two_pos(*a, *b),
        Mark::Step { pos, size, .. } => Rect::from_center_size(*pos, Vec2::splat(size * 2.0)),
    }
}

/// A step circle's white ring and its number's font size, for radius `size`.
fn step_ring(size: f32) -> f32 {
    (size * 0.12).max(1.5)
}
fn step_font(size: f32) -> f32 {
    size * 1.15
}

fn is_erase(m: Option<&Mark>) -> bool {
    matches!(m, Some(Mark::Erase { .. } | Mark::EraseArea { .. }))
}

/// The screenshot's texture and where it's drawn, so the eraser can paint it back.
type Underlay = (egui::TextureId, Rect);

fn paint_mark(p: &Painter, mark: &Mark, under: Underlay) {
    match mark {
        Mark::Step { pos, n, color, size } => {
            p.circle(*pos, *size, *color, Stroke::new(step_ring(*size), Color32::WHITE));
            let font = FontId::proportional(step_font(*size));
            p.text(*pos, Align2::CENTER_CENTER, n.to_string(), font, contrast(*color));
        }
        Mark::Erase { points, width } => {
            p.add(erase_mesh(points, width / 2.0, under));
        }
        Mark::EraseArea { a, b } => {
            let (tex, full) = under;
            let r = Rect::from_two_pos(*a, *b);
            let uv = |q: Pos2| {
                pos2((q.x - full.min.x) / full.width(), (q.y - full.min.y) / full.height())
            };
            p.image(tex, r, Rect::from_min_max(uv(r.min), uv(r.max)), Color32::WHITE);
        }
        Mark::Rect { a, b, color, filled: true, ellipse, .. } => {
            let r = Rect::from_two_pos(*a, *b);
            if *ellipse {
                p.add(egui::Shape::convex_polygon(ellipse_points(r), *color, Stroke::NONE));
            } else {
                p.rect_filled(r, 0.0, *color);
            }
        }
        Mark::Rect { a, b, color, width, ellipse, .. } => {
            let r = Rect::from_two_pos(*a, *b);
            if *ellipse {
                p.add(egui::Shape::line(ellipse_points(r), Stroke::new(*width, *color)));
            } else {
                p.rect_stroke(r, 0.0, Stroke::new(*width, *color));
            }
        }
        Mark::Line {
            a,
            b,
            mid,
            arrow,
            color,
            width,
        } => {
            let st = Stroke::new(*width, *color);
            p.add(egui::Shape::line(curve_points(*a, *b, *mid), st));
            if *arrow {
                for h in arrow_head(control_point(*a, *b, *mid), *b, *width) {
                    p.line_segment([h, *b], st);
                }
            }
        }
        Mark::Pen {
            points,
            color,
            width,
        } => {
            p.add(egui::Shape::line(
                points.clone(),
                Stroke::new(*width, *color),
            ));
        }
        Mark::Text {
            pos,
            text,
            color,
            size,
            style,
        } => {
            let font = FontId::proportional(*size);
            let back = contrast(*color);
            match style {
                TextStyle::Plain => {}
                TextStyle::Outline => {
                    let o = outline_width(*size);
                    for (dx, dy) in OUTLINE_DIRS {
                        p.text(*pos + vec2(dx, dy) * o, Align2::LEFT_TOP, text, font.clone(), back);
                    }
                }
                TextStyle::Box => {
                    let r = text_rect(p.ctx(), *pos, text, *size).expand2(box_padding(*size));
                    p.rect_filled(r, 0.0, back);
                }
            }
            p.text(*pos, Align2::LEFT_TOP, text, font, *color);
        }
        Mark::Effect { a, b, .. } => {
            // Only shown while dragging; the real effect is in the pixels.
            let r = Rect::from_two_pos(*a, *b);
            let pts = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            p.extend(egui::Shape::dashed_line(
                &pts,
                Stroke::new(1.5_f32, Color32::WHITE),
                6.0,
                4.0,
            ));
        }
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl Editor {
    /// One frame of the editor (separate from `update` so tests can drive it).
    fn frame(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dragging = !matches!(self.drag, Drag::None);
        if self.texture.is_none()
            || (self.effects_dirty && (!dragging || now - self.effects_built_at >= 0.04))
        {
            self.rebuild_effects(ctx);
            self.effects_built_at = now;
        }
        if self.effects_dirty {
            ctx.request_repaint(); // a throttled rebuild is still pending
        }
        let tex_id = self.texture.as_ref().unwrap().id();
        if let Some(p) = &mut self.placement {
            p.frame(ctx);
        }
        let whole = ctx.screen_rect();
        // Toolbars stay on the monitor of the selection.
        let screen = self.bar_screen(ctx);
        self.poll_ocr(ctx, now);

        // ---- keyboard ----
        let typing = self.typing.is_some();
        let f3_global = self.poll_f3(ctx);
        let pin_key = self.settings.pin_hotkey.clone();
        let mut keys = ctx.input(|i| {
            let cmd = i.modifiers.command || i.modifiers.ctrl;
            let mut arrows = Vec2::ZERO;
            if i.key_pressed(Key::ArrowLeft) {
                arrows.x -= 1.0;
            }
            if i.key_pressed(Key::ArrowRight) {
                arrows.x += 1.0;
            }
            if i.key_pressed(Key::ArrowUp) {
                arrows.y -= 1.0;
            }
            if i.key_pressed(Key::ArrowDown) {
                arrows.y += 1.0;
            }
            Keys {
                esc: i.key_pressed(Key::Escape),
                enter: i.key_pressed(Key::Enter),
                // egui turns Ctrl+C into a Copy event, so check both.
                copy: (cmd && i.key_pressed(Key::C))
                    || i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                save: cmd && i.key_pressed(Key::S),
                // Reaches the window when no daemon holds it as a global hotkey.
                pin: pin_key.pressed_in(i),
                ocr: cmd && i.key_pressed(Key::T),
                undo: cmd && !i.modifiers.shift && i.key_pressed(Key::Z),
                redo: cmd
                    && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z))),
                arrows,
                resize: cmd,
                big: i.modifiers.shift,
                pick: !cmd && i.key_pressed(Key::C),
                delete: i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                shift: i.modifiers.shift,
                alt: i.modifiers.alt,
                select_all: cmd && i.key_pressed(Key::A),
                duplicate: cmd && i.key_pressed(Key::D),
            }
        });

        keys.pin |= f3_global;

        // Magnifier: always while choosing a region; hold Alt to show it while editing.
        let hover_pos = ctx.input(|i| i.pointer.hover_pos());
        if hover_pos.is_some() {
            self.start_cursor = None; // the real pointer from now on
        }
        // The overlay is drawn pixel for pixel, so capture pixels / pixels-per-point.
        let ppp = ctx.pixels_per_point();
        let hover_pos = hover_pos.or(self.start_cursor.map(|c| c / ppp));
        let magnifier = !typing && (!self.editing || keys.alt) && hover_pos.is_some();
        if magnifier {
            if keys.shift && !self.prev_shift {
                self.color_hex = !self.color_hex;
            }
            if keys.pick {
                let (x, y) = self.pixel_at(hover_pos.unwrap());
                let text = self.color_text(x, y);
                return self.finish_color(ctx, text);
            }
        }
        self.prev_shift = keys.shift;
        self.shift_down = keys.shift;

        if typing {
            // While typing, keys go to the text box; Esc just finishes the text.
            if keys.esc {
                self.commit_text();
            }
        } else if keys.esc && self.palette_open {
            self.close_palette();
        } else {
            // Esc with shapes picked only unpicks them; the next Esc cancels.
            if keys.esc && self.editing && !self.picks().is_empty() {
                self.unpick();
            } else if keys.esc {
                return self.finish(ctx, None);
            }
            if self.editing {
                if keys.enter || keys.copy {
                    return self.finish(ctx, Some(Action::Copy));
                }
                if keys.save {
                    return self.finish(ctx, Some(Action::Save));
                }
                if keys.pin {
                    return self.finish(ctx, Some(Action::Pin));
                }
                if keys.ocr && crate::ocr::AVAILABLE {
                    self.start_ocr(ctx);
                }
                if keys.undo {
                    self.undo();
                }
                if keys.redo {
                    self.redo();
                }
                if keys.delete {
                    self.delete_picked();
                }
                if keys.select_all {
                    let all = (0..self.marks.len()).filter(|&i| !is_erase(self.marks.get(i)));
                    self.pick_all(all.collect());
                }
                if keys.duplicate {
                    self.duplicate_picked();
                }
                let picks = self.picks();
                let picked = self.single_pick();
                if let (false, true, false) = (picks.is_empty(), keys.arrows != Vec2::ZERO, keys.resize) {
                    // Picked marks: arrow keys nudge them instead of the region.
                    let px = if keys.big { 10.0 } else { 1.0 };
                    self.snapshot();
                    for i in picks {
                        translate_mark(&mut self.marks[i], keys.arrows * (px / self.scale));
                        if matches!(self.marks[i], Mark::Effect { .. }) {
                            self.effects_dirty = true;
                        }
                    }
                } else if let Some((i, r)) = picked
                    .filter(|_| keys.resize && keys.arrows != Vec2::ZERO)
                    .and_then(|i| mark_box(&self.marks[i]).map(|r| (i, r)))
                {
                    // A picked box: Ctrl + arrows resize it (its right / bottom edge).
                    let px = if keys.big { 10.0 } else { 1.0 };
                    let d = keys.arrows * (px / self.scale);
                    let max = (r.max + d).max(r.min + vec2(1.0, 1.0) / self.scale);
                    self.snapshot();
                    if let Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } = &mut self.marks[i] {
                        (*a, *b) = (r.min, max);
                    }
                    if matches!(self.marks[i], Mark::Effect { .. }) {
                        self.effects_dirty = true;
                    }
                } else if let (Some(sel), true) = (self.selection, keys.arrows != Vec2::ZERO) {
                    // Arrow keys: move 1px (Shift: 10px). With Ctrl/Cmd: resize instead.
                    let px = if keys.big { 10.0 } else { 1.0 };
                    let d = keys.arrows * (px / self.scale);
                    let r = if keys.resize {
                        let min_size = vec2(1.0, 1.0) / self.scale;
                        Rect::from_min_max(sel.min, (sel.max + d).max(sel.min + min_size))
                            .intersect(whole)
                    } else {
                        keep_inside(sel.translate(d), whole)
                    };
                    self.selection = Some(r);
                }
            }
        }

        // ---- scroll wheel: change size / strength of the current tool ----
        let (mut scroll, now, ctrl) =
            ctx.input(|i| (i.raw_scroll_delta.y, i.time, i.modifiers.command));
        // Tall image: the wheel scrolls it; Ctrl + wheel changes the size instead.
        if let (Some(offset), false) = (self.tall, ctrl) {
            if scroll != 0.0 {
                let view_h = ctx.screen_rect().height() - TALL_TOP - TALL_BOTTOM;
                let img_h = self.shot().height as f32 / self.tall_scale(ctx);
                let max = (img_h - view_h).max(0.0);
                let new = (offset - scroll).clamp(0.0, max);
                self.pan(vec2(0.0, offset - new));
                self.tall = Some(new);
            }
            scroll = 0.0;
        }
        let has_pick = self.picked.is_some_and(|i| i < self.marks.len());
        if self.editing && (self.tool != Tool::Select || has_pick) && scroll != 0.0 {
            // ~0.5 per mouse-wheel notch; touchpads scroll smoothly.
            self.width = (self.width + scroll * 0.01).clamp(1.0, 12.0);
            if self.current.is_some() {
                self.apply_width_to_current(); // still drawing it
            } else {
                self.restyle_picked(now, true, false); // the last drawn / clicked mark
            }
            self.size_hint_until = now + 0.8;
        }

        let mut action: Option<Action> = None;
        let mut cancel = false;

        // ---- canvas ----
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let (resp, painter) =
                    ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
                let full = match self.tall {
                    // The window is a little taller than the monitor (see `run_with`):
                    // keep the screenshot at its own proportions, pixel for pixel.
                    None => {
                        let shot = self.shot();
                        let h = resp.rect.width() * shot.height as f32 / shot.width.max(1) as f32;
                        Rect::from_min_size(resp.rect.min, vec2(resp.rect.width(), h))
                    }
                    Some(offset) => {
                        // Real size (or narrower to fit), centred, scrolled by `offset`.
                        painter.rect_filled(resp.rect, 0.0, Color32::from_gray(38));
                        let s = self.tall_scale(ctx);
                        let size = vec2(self.shot().width as f32, self.shot().height as f32) / s;
                        let x = resp.rect.center().x - size.x / 2.0;
                        Rect::from_min_size(pos2(x, resp.rect.min.y + TALL_TOP - offset), size)
                    }
                };
                self.origin = full.min;
                self.scale = self.shot().width as f32 / full.width().max(1.0);
                if let Some([x0, y0, x1, y1]) = self.preset.take() {
                    let to_pt = |x: f32, y: f32| full.min + vec2(x, y) / self.scale;
                    self.selection = Some(Rect::from_min_max(to_pt(x0, y0), to_pt(x1, y1)));
                    self.editing = true;
                }

                painter.image(
                    tex_id,
                    full,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );

                let pointer = resp.interact_pointer_pos();
                let press_origin = ctx.input(|i| i.pointer.press_origin());
                let hover = hover_pos;

                let mut hover_window = None;
                if !self.editing {
                    // Step 1: hover highlights a window (click takes it), or drag a region.
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                    if self.selection.is_none() {
                        hover_window = hover.map(|h| {
                            self.window_at(h).or_else(|| self.monitor_at(h)).unwrap_or(full)
                        });
                    }
                    if resp.clicked() {
                        if let Some(r) = hover_window {
                            self.selection = Some(r.intersect(full));
                            self.editing = true;
                        }
                    }
                    if resp.dragged() {
                        if let (Some(o), Some(p)) = (press_origin, pointer) {
                            self.selection = Some(Rect::from_two_pos(o, p));
                        }
                    }
                    if resp.drag_stopped() {
                        match self.selection {
                            Some(r) if r.width() > 3.0 && r.height() > 3.0 => self.editing = true,
                            _ => self.selection = None,
                        }
                    }
                    if resp.secondary_clicked() {
                        cancel = true;
                    }
                } else if self.palette_open || self.swallow_press {
                    // A click outside the open palette only closes it.
                    if self.swallow_press && !ctx.input(|i| i.pointer.any_down()) {
                        self.swallow_press = false;
                    }
                } else if let Some(sel) = self.selection {
                    // Step 2: adjust the region and draw inside it.
                    if let Some(h) = hover {
                        ctx.set_cursor_icon(self.cursor(ctx, sel, h));
                    }
                    if resp.drag_started() {
                        if let Some(o) = press_origin {
                            self.commit_text();
                            self.drag = self.begin_drag(ctx, sel, o);
                        }
                    }
                    if resp.dragged() {
                        if let Some(p) = pointer {
                            self.continue_drag(p, full);
                        }
                    }
                    if resp.drag_stopped() {
                        self.finish_pick_area(ctx);
                        self.end_drag();
                    }
                    if resp.clicked() {
                        let at = pointer.filter(|p| sel.contains(*p));
                        if self.tool == Tool::Text {
                            self.commit_text();
                            // Clicking existing text edits it; elsewhere starts new text.
                            let hit = at.and_then(|p| self.hit_mark(ctx, p));
                            match hit {
                                Some(i) if matches!(self.marks[i], Mark::Text { .. }) => {
                                    self.reedit_text(i)
                                }
                                _ => {
                                    if let Some(p) = at {
                                        self.start_text(p);
                                    }
                                }
                            }
                        } else {
                            match at.and_then(|p| self.hit_mark(ctx, p)) {
                                Some(i) if self.shift_down => self.toggle_pick(i),
                                Some(i) => self.pick(i),
                                None if self.shift_down => {} // keep the picks
                                None => match (self.tool, at.and_then(|p| self.new_mark(p))) {
                                    (Tool::Step, Some(m)) => {
                                        self.push_mark(m);
                                        self.pick(self.marks.len() - 1);
                                    }
                                    _ => self.unpick(),
                                },
                            }
                        }
                    }
                    if resp.double_clicked() && self.tool != Tool::Text {
                        action = Some(Action::Copy);
                    }
                    if resp.secondary_clicked() {
                        cancel = true;
                    }
                }

                // Dim everything outside the selection.
                let dim = Color32::from_black_alpha(120);
                let Some(sel) = self.selection.or(hover_window) else {
                    painter.rect_filled(full, 0.0, dim);
                    return;
                };
                let top = Rect::from_min_max(full.min, pos2(full.max.x, sel.min.y));
                let bottom = Rect::from_min_max(pos2(full.min.x, sel.max.y), full.max);
                let left =
                    Rect::from_min_max(pos2(full.min.x, sel.min.y), pos2(sel.min.x, sel.max.y));
                let right =
                    Rect::from_min_max(pos2(sel.max.x, sel.min.y), pos2(full.max.x, sel.max.y));
                for r in [top, bottom, left, right] {
                    painter.rect_filled(r, 0.0, dim);
                }

                let clipped = painter.with_clip_rect(sel);
                for m in &self.marks {
                    if !matches!(m, Mark::Effect { .. }) {
                        paint_mark(&clipped, m, (tex_id, full));
                    }
                }
                if let Some(m) = &self.current {
                    paint_mark(&clipped, m, (tex_id, full));
                }
                // The eraser's brush, so you see what it will wipe.
                if let Some(Mark::EraseArea { a, b }) = &self.current {
                    let r = Rect::from_two_pos(*a, *b);
                    clipped.rect_stroke(r, 0.0, Stroke::new(3.0_f32, Color32::from_black_alpha(140)));
                    clipped.rect_stroke(r, 0.0, Stroke::new(1.2_f32, Color32::WHITE));
                }
                if let (true, Tool::Eraser, false, Some(h)) =
                    (self.editing, self.tool, self.eraser_area, hover)
                {
                    if sel.contains(h) && grip_at(sel, h).is_none() {
                        let r = self.width * ERASER_SCALE / 2.0;
                        painter.circle_stroke(h, r, Stroke::new(3.0_f32, Color32::from_black_alpha(140)));
                        painter.circle_stroke(h, r, Stroke::new(1.2_f32, Color32::WHITE));
                    }
                }

                // Dashed outline around the picked mark and the one under the mouse
                // (while dragging a mark: around that one).
                let dragged = match self.drag {
                    Drag::MoveMark { index, .. }
                    | Drag::ResizeMark { index, .. }
                    | Drag::ResizeText { index, .. }
                    | Drag::LineEnd { index, .. } => Some(index),
                    _ => None,
                };
                if self.editing && (matches!(self.drag, Drag::None) || dragged.is_some()) {
                    let hovered = match dragged {
                        Some(_) => None,
                        None => hover
                            .filter(|h| sel.contains(*h))
                            .and_then(|h| self.hit_mark(ctx, h)),
                    };
                    let mut outlined: Vec<(Option<usize>, Color32)> =
                        self.picks().into_iter().map(|i| (Some(i), ACCENT)).collect();
                    outlined.push((dragged, ACCENT));
                    outlined.push((hovered, Color32::from_white_alpha(200)));
                    for (i, color) in outlined {
                        if let Some(m) = i.and_then(|i| self.marks.get(i)) {
                            let r = mark_bounds(ctx, m).expand(4.0);
                            let pts = [
                                r.left_top(),
                                r.right_top(),
                                r.right_bottom(),
                                r.left_bottom(),
                                r.left_top(),
                            ];
                            clipped.extend(egui::Shape::dashed_line(
                                &pts,
                                Stroke::new(1.0_f32, color),
                                4.0,
                                3.0,
                            ));
                        }
                    }
                }

                if let Drag::PickArea { from, to } = self.drag {
                    let r = Rect::from_two_pos(from, to);
                    clipped.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.15));
                    clipped.rect_stroke(r, 0.0, Stroke::new(1.0_f32, ACCENT));
                }

                // On-screen-only helpers: bend dots, border, resize grips, size label.
                if self.editing {
                    for m in &self.marks {
                        if let Mark::Line { mid, .. } = m {
                            clipped.circle(
                                *mid,
                                HANDLE_RADIUS,
                                Color32::WHITE,
                                Stroke::new(1.5_f32, ACCENT),
                            );
                        }
                    }
                }
                painter.rect_stroke(sel, 0.0, Stroke::new(1.5_f32, ACCENT));
                if self.editing {
                    for (g, _) in grips(sel) {
                        let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                        painter.rect_filled(r, 0.0, Color32::WHITE);
                        painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, ACCENT));
                    }
                    // Grips on the picked box, to resize it.
                    let picked_box = self.single_pick().and_then(|i| mark_box(&self.marks[i]));
                    if let (Some(b), true) = (picked_box, self.tool != Tool::Eraser) {
                        for (g, _) in grips(b) {
                            let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                            painter.rect_filled(r, 0.0, ACCENT);
                            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                    // Corner grips on the picked text, to change its size.
                    if let (Some((_, r)), true) =
                        (self.picked_text_bounds(ctx), self.tool != Tool::Eraser)
                    {
                        for g in text_corners(r.expand(4.0)) {
                            let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                            painter.rect_filled(r, 0.0, ACCENT);
                            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                    // End handles on the picked line / arrow, to drag its ends.
                    let picked_line = self.single_pick().and_then(|i| self.marks.get(i));
                    if let (Some(Mark::Line { a, b, .. }), true) =
                        (picked_line, self.tool != Tool::Eraser)
                    {
                        for end in [*a, *b] {
                            painter.circle(end, GRIP + 1.0, ACCENT, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                }
                let (x0, y0, x1, y1) = self.px_rect(sel);
                let label = format!("{} × {}   ({}, {})", x1 - x0, y1 - y0, x0, y0);
                let at = pos2(sel.min.x, (sel.min.y - 6.0).max(full.min.y + 16.0));
                let font = FontId::proportional(13.0);
                painter.text(
                    at + vec2(1.0, 1.0),
                    Align2::LEFT_BOTTOM,
                    &label,
                    font.clone(),
                    Color32::BLACK,
                );
                painter.text(at, Align2::LEFT_BOTTOM, &label, font, Color32::WHITE);
            });

        if now < self.size_hint_until {
            if let Some(h) = hover_pos {
                self.draw_size_hint(ctx, h);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        if let (true, Some(h)) = (magnifier, hover_pos) {
            self.draw_magnifier(ctx, tex_id, h);
        }

        // ---- text being typed ----
        let mut commit = false;
        let text_font = FontId::proportional(self.text_size());
        let text_color = self.color;
        if let Some(t) = self.typing.as_mut() {
            egui::Area::new(egui::Id::new(("pixtack-text", t.id)))
                .order(egui::Order::Foreground)
                .fixed_pos(t.pos)
                .show(ctx, |ui| {
                    // Lay out without wrapping so it matches the exported image.
                    let mut layouter = |ui: &egui::Ui, text: &str, _wrap: f32| {
                        ui.fonts(|f| {
                            f.layout_no_wrap(text.to_owned(), text_font.clone(), text_color)
                        })
                    };
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut t.text)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .desired_rows(1)
                            .desired_width(40.0)
                            .clip_text(false)
                            .layouter(&mut layouter),
                    );
                    ui.painter().rect_stroke(
                        resp.rect.expand(3.0),
                        0.0,
                        Stroke::new(1.0_f32, Color32::from_white_alpha(200)),
                    );
                    if t.want_focus {
                        resp.request_focus();
                        t.want_focus = false;
                    } else if resp.lost_focus() {
                        commit = true;
                    }
                });
        }
        if commit {
            self.commit_text();
        }

        // ---- toolbar (only after a region is chosen) ----
        if let (true, Some(sel)) = (self.editing, self.selection) {
            let bar_h = 40.0;
            let (pivot, at) = if sel.max.y + bar_h + 8.0 < screen.max.y {
                (Align2::RIGHT_TOP, pos2(sel.max.x, sel.max.y + 6.0))
            } else {
                // Below the screen (e.g. a tall image): keep it at the screen's bottom.
                let y = sel.max.y.min(screen.max.y - 2.0) - 6.0;
                (Align2::RIGHT_BOTTOM, pos2(sel.max.x.min(screen.max.x - 6.0), y))
            };

            let mut eraser_btn: Option<Rect> = None;
            let mut color_btn: Option<Rect> = None;
            let mut text_btn: Option<Rect> = None;
            let mut shape_btn: Option<Rect> = None;
            let bar = egui::Area::new(egui::Id::new("pixtack-toolbar"))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (t, icon, tip) in [
                                (
                                    Tool::Select,
                                    Icon::Move,
                                    "Move: drag the region. Shift+drag or Shift+click to pick                                      several shapes, Ctrl+A picks all, Ctrl+D duplicates",
                                ),
                                (
                                    Tool::Rect,
                                    if self.ellipse { Icon::Ellipse } else { Icon::Rect },
                                    "Shape: rectangle or ellipse (the options under this button; \
                                     Shift: square or circle)",
                                ),
                                (Tool::Line, Icon::Line, "Line: drag the middle dot to bend (Shift: straight)"),
                                (Tool::Arrow, Icon::Arrow, "Arrow: drag the middle dot to bend (Shift: straight)"),
                                (Tool::Pen, Icon::Pen, "Pen"),
                                (Tool::Marker, Icon::Marker, "Marker (highlighter)"),
                                (
                                    Tool::Eraser,
                                    Icon::Eraser,
                                    "Eraser: wipe away drawings, mosaic and blur \
                                     (Brush or Area: the options under this button)",
                                ),
                                (Tool::Text, Icon::Text, "Text: click to type"),
                                (Tool::Mosaic, Icon::Mosaic, "Mosaic: pixelate an area"),
                                (Tool::Blur, Icon::Blur, "Blur an area"),
                                (Tool::Step, Icon::Step, "Numbered steps: click to add 1, 2, 3…"),
                            ] {
                                let resp = icon_toggle(ui, icon, tip, self.tool == t);
                                if t == Tool::Eraser {
                                    eraser_btn = Some(resp.rect);
                                }
                                if t == Tool::Text {
                                    text_btn = Some(resp.rect);
                                }
                                if t == Tool::Rect {
                                    shape_btn = Some(resp.rect);
                                }
                                if resp.clicked() {
                                    self.commit_text();
                                    // Clicking the active tool again goes back to Move.
                                    self.tool = if self.tool == t { Tool::Select } else { t };
                                }
                            }
                            ui.separator();
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.spacing_mut().interact_size.y = ICON_BTN - 8.0;
                            let (old_color, old_width) = (self.color, self.width);
                            if self.tool != Tool::Eraser {
                                // The eraser has no color (its Brush/Area options sit under it).
                                let resp = color_button(ui, self.color, self.palette_open, "Color");
                                if resp.clicked() {
                                    if self.palette_open {
                                        self.close_palette();
                                    } else {
                                        self.palette_open = true;
                                    }
                                }
                                color_btn = Some(resp.rect);
                            }
                            if !(self.tool == Tool::Eraser && self.eraser_area) {
                                ui.spacing_mut().slider_width = 64.0;
                                ui.add(
                                    egui::Slider::new(&mut self.width, 1.0..=12.0)
                                        .show_value(false),
                                )
                                .on_hover_text("Size / strength (or mouse wheel)");
                            }
                            // Changes also apply to the picked mark.
                            let (color, size) = (self.color != old_color, self.width != old_width);
                            if color || size {
                                let now = ui.input(|i| i.time);
                                self.restyle_picked(now, size, color);
                            }
                        });
                    });
                });

            // ---- eraser options: a small bar right under (or above) the Eraser button ----
            if let (Tool::Eraser, Some(btn)) = (self.tool, eraser_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-eraser-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let area = self.eraser_area;
                                let brush_tip = "Brush: erase along the mouse, like a pen";
                                if icon_toggle(ui, Icon::EraseBrush, brush_tip, !area).clicked() {
                                    self.eraser_area = false;
                                }
                                let area_tip = "Area: drag a rectangle, everything inside is erased";
                                if icon_toggle(ui, Icon::EraseArea, area_tip, area).clicked() {
                                    self.eraser_area = true;
                                }
                            });
                        });
                    });
            }

            // ---- shapes: under the Shape button, with that tool or a shape picked ----
            let picked_shape =
                self.picks().into_iter().any(|i| matches!(self.marks[i], Mark::Rect { .. }));
            if let (true, Some(btn)) = (self.tool == Tool::Rect || picked_shape, shape_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-shape-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let e = self.ellipse;
                                if icon_toggle(ui, Icon::Rect, "Rectangle (Shift: square)", !e).clicked() {
                                    self.set_shape(false);
                                }
                                if icon_toggle(ui, Icon::Ellipse, "Ellipse (Shift: circle)", e).clicked() {
                                    self.set_shape(true);
                                }
                                ui.separator();
                                let f = self.filled;
                                if icon_toggle(ui, Icon::Outline, "Outline", !f).clicked() {
                                    self.set_fill(false);
                                }
                                if icon_toggle(ui, Icon::Filled, "Filled", f).clicked() {
                                    self.set_fill(true);
                                }
                            });
                        });
                    });
            }

            // ---- text styles: under the Text button, with the Text tool or a text picked ----
            let picked_text =
                self.picks().into_iter().any(|i| matches!(self.marks[i], Mark::Text { .. }));
            if let (true, Some(btn)) = (self.tool == Tool::Text || picked_text, text_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-text-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (style, icon, tip) in [
                                    (TextStyle::Plain, Icon::TextPlain, "Plain text"),
                                    (TextStyle::Outline, Icon::TextOutline, "Outlined text"),
                                    (TextStyle::Box, Icon::TextBox, "Text on a box"),
                                ] {
                                    if icon_toggle(ui, icon, tip, self.text_style == style).clicked() {
                                        self.set_text_style(style);
                                    }
                                }
                            });
                        });
                    });
            }

            // ---- colour palette: presets, recent custom colours, full picker ----
            match color_btn {
                Some(btn) if self.palette_open => self.color_palette(ctx, bar.response.rect, btn),
                _ => {
                    self.palette_open = false; // no colour button (eraser)
                    self.custom_open = false;
                }
            }

            // ---- action icons, in a column to the right of the selection ----
            let col_w = ICON_BTN + 12.0;
            let icons = if crate::ocr::AVAILABLE { 8.0 } else { 7.0 };
            let col_h = icons * (ICON_BTN + 4.0) + 2.0 * 9.0 + 12.0;
            let top = sel.min.y.min(screen.max.y - col_h - 6.0).max(screen.min.y + 6.0);
            let (pivot, at) = if sel.max.x + 6.0 + col_w < screen.max.x {
                (Align2::LEFT_TOP, pos2(sel.max.x + 6.0, top))
            } else {
                // No room on the right: sit just inside the selection's right edge.
                (Align2::RIGHT_TOP, pos2(sel.max.x - 6.0, top))
            };
            egui::Area::new(egui::Id::new("pixtack-actions"))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.vertical(|ui| {
                            if icon_button(ui, Icon::Undo, "Undo (Ctrl+Z)").clicked() {
                                self.undo();
                            }
                            if icon_button(ui, Icon::Redo, "Redo (Ctrl+Y)").clicked() {
                                self.redo();
                            }
                            ui.separator();
                            if icon_button(
                                ui,
                                Icon::Scroll,
                                "Scrolling capture: scroll the window yourself, \
                                 Pixtack stitches it into one long image",
                            )
                            .clicked()
                            {
                                action = Some(Action::Scroll);
                            }
                            if icon_button(ui, Icon::Pin, "Pin on top (F3)").clicked() {
                                action = Some(Action::Pin);
                            }
                            if icon_button(ui, Icon::Save, "Save (Ctrl+S)").clicked() {
                                action = Some(Action::Save);
                            }
                            if crate::ocr::AVAILABLE
                                && icon_button(ui, Icon::Ocr, "Copy text (OCR) (Ctrl+T)")
                                    .clicked()
                            {
                                action = Some(Action::Ocr);
                            }
                            ui.separator();
                            if icon_button(ui, Icon::Cancel, "Cancel (Esc)").clicked() {
                                cancel = true;
                            }
                            if icon_button(
                                ui,
                                Icon::Copy,
                                "Copy (Enter / Ctrl+C / double-click)",
                            )
                            .clicked()
                            {
                                action = Some(Action::Copy);
                            }
                        });
                    });
                });
        }

        self.draw_notice(ctx);
        if cancel {
            self.finish(ctx, None);
        } else if matches!(action, Some(Action::Ocr)) {
            self.start_ocr(ctx);
        } else if action.is_some() {
            self.finish(ctx, action);
        }
    }
}

const ICON_BTN: f32 = 32.0;

#[derive(Clone, Copy)]
enum Icon {
    Move,
    Rect,
    Ellipse,
    Outline,
    Filled,
    Line,
    Arrow,
    Pen,
    Marker,
    Eraser,
    EraseBrush,
    EraseArea,
    Text,
    TextPlain,
    TextOutline,
    TextBox,
    Mosaic,
    Blur,
    Step,
    Undo,
    Redo,
    Scroll,
    Pin,
    Save,
    Cancel,
    Copy,
    Ocr,
}

/// A square button with a hand-drawn icon (no icon font needed).
fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    icon_toggle(ui, icon, tip, false)
}

/// The palette's preset colours, two rows of five.
const PRESET_COLORS: [(&str, [u8; 3]); 10] = [
    ("Red", [255, 40, 40]),
    ("Orange", [255, 140, 26]),
    ("Yellow", [255, 214, 10]),
    ("Green", [46, 184, 75]),
    ("Blue", [30, 111, 255]),
    ("Purple", [142, 68, 236]),
    ("Pink", [255, 79, 163]),
    ("Black", [0, 0, 0]),
    ("Grey", [138, 138, 138]),
    ("White", [255, 255, 255]),
];
/// How many custom colours the palette remembers.
const RECENT_COLORS: usize = 3;

/// The toolbar's colour button: the current colour and a small arrow.
fn color_button(ui: &mut egui::Ui, color: Color32, open: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, ICON_BTN - 8.0), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() || open {
            p.rect_filled(rect.expand(2.0), 6.0, ui.visuals().widgets.hovered.bg_fill);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let sw = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(26.0, rect.height() - 4.0));
        p.rect_filled(sw, 4.0, color);
        p.rect_stroke(sw, 4.0, Stroke::new(1.0_f32, Color32::from_gray(140)));
        let c = pos2(rect.max.x - 8.0, rect.center().y);
        let tri = if open {
            vec![c + vec2(-4.0, 2.0), c + vec2(4.0, 2.0), c + vec2(0.0, -3.0)]
        } else {
            vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
        };
        let fg = if open { ACCENT } else { ui.visuals().strong_text_color() };
        p.add(egui::Shape::convex_polygon(tri, fg, Stroke::NONE));
    }
    resp
}

/// One colour in the palette; the current one has a ring.
fn swatch(ui: &mut egui::Ui, color: Color32, current: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let inner = if resp.hovered() { rect } else { rect.shrink(1.0) };
        p.rect_filled(inner, 5.0, color);
        p.rect_stroke(inner, 5.0, Stroke::new(1.0_f32, Color32::from_gray(110)));
        if current {
            p.rect_stroke(rect.expand(2.5), 7.0, Stroke::new(2.0_f32, ACCENT));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    resp
}

/// Like `icon_button`, highlighted while `selected` (the active tool).
fn icon_toggle(ui: &mut egui::Ui, icon: Icon, tip: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ICON_BTN, ICON_BTN), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 6.0, Color32::from_rgba_unmultiplied(0, 174, 255, 45));
        }
        if resp.hovered() {
            let bg = if resp.is_pointer_button_down_on() {
                ui.visuals().widgets.active.bg_fill
            } else {
                ui.visuals().widgets.hovered.bg_fill
            };
            p.rect_filled(rect, 6.0, bg);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let color = match icon {
            _ if selected => ACCENT,
            Icon::Cancel => Color32::from_rgb(235, 87, 87),
            Icon::Copy => ACCENT,
            _ => ui.visuals().strong_text_color(),
        };
        draw_icon(p, rect.center(), icon, Stroke::new(1.8_f32, color));
    }
    resp
}

/// Icons are drawn on a 20x20 grid centred on `c`.
fn draw_icon(p: &Painter, c: Pos2, icon: Icon, s: Stroke) {
    let pt = |x: f32, y: f32| c + vec2(x, y);
    let line = |pts: Vec<Pos2>| {
        p.add(egui::Shape::line(pts, s));
    };
    match icon {
        Icon::Move => {
            // Four-way arrow.
            line(vec![pt(-8.0, 0.0), pt(8.0, 0.0)]);
            line(vec![pt(0.0, -8.0), pt(0.0, 8.0)]);
            line(vec![pt(-5.0, -3.0), pt(-8.0, 0.0), pt(-5.0, 3.0)]);
            line(vec![pt(5.0, -3.0), pt(8.0, 0.0), pt(5.0, 3.0)]);
            line(vec![pt(-3.0, -5.0), pt(0.0, -8.0), pt(3.0, -5.0)]);
            line(vec![pt(-3.0, 5.0), pt(0.0, 8.0), pt(3.0, 5.0)]);
        }
        Icon::Rect => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 12.0)), 1.5, s);
        }
        Icon::Ellipse => {
            p.add(egui::Shape::closed_line(
                ellipse_points(Rect::from_center_size(c, vec2(17.0, 13.0))),
                s,
            ));
        }
        Icon::Outline => {
            p.rect_stroke(Rect::from_center_size(c, vec2(14.0, 14.0)), 2.0, s);
        }
        Icon::Filled => {
            p.rect_filled(Rect::from_center_size(c, vec2(14.0, 14.0)), 2.0, s.color);
        }
        Icon::Line => line(vec![pt(-7.0, 7.0), pt(7.0, -7.0)]),
        Icon::Arrow => {
            line(vec![pt(-7.0, 7.0), pt(7.0, -7.0)]);
            line(vec![pt(0.0, -7.0), pt(7.0, -7.0), pt(7.0, 0.0)]);
        }
        Icon::Pen => {
            // A loose wave, like a freehand stroke.
            let wave: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let x = -8.0 + i as f32;
                    pt(x, 4.0 * (x * 0.45).sin())
                })
                .collect();
            line(wave);
        }
        Icon::Marker => {
            // A wide, translucent stroke.
            let [r, g, b, _] = s.color.to_array();
            let wide = Stroke::new(7.0_f32, Color32::from_rgba_unmultiplied(r, g, b, 110));
            p.line_segment([pt(-7.0, 3.0), pt(7.0, -3.0)], wide);
        }
        Icon::Text => {
            p.text(c, Align2::CENTER_CENTER, "A", FontId::proportional(19.0), s.color);
        }
        Icon::Step => {
            p.circle_filled(c, 9.0, s.color);
            p.text(c, Align2::CENTER_CENTER, "1", FontId::proportional(13.0), contrast(s.color));
        }
        Icon::TextPlain => {
            p.text(c, Align2::CENTER_CENTER, "A", FontId::proportional(18.0), s.color);
        }
        Icon::TextOutline => {
            let f = FontId::proportional(18.0);
            for (dx, dy) in OUTLINE_DIRS {
                p.text(c + vec2(dx, dy) * 1.3, Align2::CENTER_CENTER, "A", f.clone(), s.color);
            }
            p.text(c, Align2::CENTER_CENTER, "A", f, Color32::WHITE);
        }
        Icon::TextBox => {
            p.rect_filled(Rect::from_center_size(c, vec2(18.0, 18.0)), 3.0, s.color);
            p.text(c, Align2::CENTER_CENTER, "A", FontId::proportional(15.0), Color32::WHITE);
        }
        Icon::EraseBrush => {
            // A dot: the round brush.
            p.circle_filled(c, 4.0, s.color);
        }
        Icon::EraseArea => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 12.0)), 1.5, s);
        }
        Icon::Eraser => {
            // A block eraser tilted 45°, its rubber end filled, resting on a line.
            let (u, v) = (vec2(1.0, -1.0) * std::f32::consts::FRAC_1_SQRT_2, vec2(1.0, 1.0) * std::f32::consts::FRAC_1_SQRT_2);
            let mid = pt(0.0, -1.0);
            let corner = |a: f32, b: f32| mid + u * a + v * b;
            let body = vec![corner(8.0, 4.0), corner(8.0, -4.0), corner(-8.0, -4.0), corner(-8.0, 4.0)];
            p.add(egui::Shape::convex_polygon(
                vec![corner(-1.0, 4.0), corner(-1.0, -4.0), corner(-8.0, -4.0), corner(-8.0, 4.0)],
                s.color,
                Stroke::NONE,
            ));
            p.add(egui::Shape::closed_line(body, s));
            line(vec![pt(-2.0, 8.5), pt(8.5, 8.5)]);
        }
        Icon::Mosaic => {
            // 3x3 checker of solid and faded squares.
            let [r, g, b, _] = s.color.to_array();
            for row in 0..3 {
                for col in 0..3 {
                    let alpha = if (row + col) % 2 == 0 { 255 } else { 80 };
                    let min = pt(-7.5 + col as f32 * 5.0, -7.5 + row as f32 * 5.0);
                    p.rect_filled(
                        Rect::from_min_size(min, vec2(5.0, 5.0)),
                        0.0,
                        Color32::from_rgba_unmultiplied(r, g, b, alpha),
                    );
                }
            }
        }
        Icon::Blur => {
            // Soft dot: rings fading outwards.
            let [r, g, b, _] = s.color.to_array();
            for (radius, alpha) in [(8.5, 45), (6.0, 100), (3.5, 255)] {
                p.circle_filled(c, radius, Color32::from_rgba_unmultiplied(r, g, b, alpha));
            }
        }
        Icon::Undo | Icon::Redo => {
            // A curved arrow: arc over the top, arrowhead on the left (undo) or right (redo).
            let dir = if matches!(icon, Icon::Undo) { 1.0 } else { -1.0 };
            let r = 6.0;
            let arc: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 14.0;
                    pt(dir * r * a.cos(), 3.0 - r * a.sin())
                })
                .collect();
            line(arc);
            // End of the arc is at (-dir*r, 3); the head points downwards.
            let tip = pt(-dir * r, 7.0);
            line(vec![pt(-dir * r - 4.0, 2.5), tip, pt(-dir * r + 4.0, 2.5)]);
        }
        Icon::Scroll => {
            // A tall page with a down arrow inside.
            p.rect_stroke(Rect::from_center_size(c, vec2(12.0, 17.0)), 2.0, s);
            line(vec![pt(0.0, -5.0), pt(0.0, 4.0)]);
            line(vec![pt(-3.0, 1.0), pt(0.0, 4.0), pt(3.0, 1.0)]);
        }
        Icon::Pin => {
            // The app icon's pin (a filled shape egui can't draw itself): a
            // white texture per screen scale, tinted with the icon color.
            const SIZE: f32 = 19.0;
            let ctx = p.ctx();
            let px = (SIZE * ctx.pixels_per_point()).round() as u32;
            let id = egui::Id::new(("pixtack-pin-icon", px));
            let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
                let t = ctx.load_texture(
                    "pin-icon",
                    crate::icon::pin_image(px),
                    egui::TextureOptions::LINEAR,
                );
                ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                t
            });
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(tex.id(), Rect::from_center_size(c, vec2(SIZE, SIZE)), uv, s.color);
        }
        Icon::Save => {
            // Down arrow into a tray.
            line(vec![pt(0.0, -8.0), pt(0.0, 3.0)]);
            line(vec![pt(-4.0, -1.0), pt(0.0, 3.0), pt(4.0, -1.0)]);
            line(vec![pt(-8.0, 2.0), pt(-8.0, 7.5), pt(8.0, 7.5), pt(8.0, 2.0)]);
        }
        Icon::Ocr => {
            // Scan corners around a "T": text being read.
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                line(vec![pt(8.0 * sx, 3.5 * sy), pt(8.0 * sx, 8.0 * sy), pt(3.5 * sx, 8.0 * sy)]);
            }
            line(vec![pt(-4.0, -4.0), pt(4.0, -4.0)]);
            line(vec![pt(0.0, -4.0), pt(0.0, 4.5)]);
        }
        Icon::Cancel => {
            line(vec![pt(-6.0, -6.0), pt(6.0, 6.0)]);
            line(vec![pt(6.0, -6.0), pt(-6.0, 6.0)]);
        }
        Icon::Copy => {
            // Two overlapping sheets.
            p.rect_stroke(Rect::from_min_size(pt(-7.0, -7.0), vec2(10.0, 11.0)), 2.0, s);
            p.rect_filled(
                Rect::from_min_size(pt(-3.0, -3.0), vec2(10.0, 11.0)),
                2.0,
                p.ctx().style().visuals.window_fill,
            );
            p.rect_stroke(Rect::from_min_size(pt(-3.0, -3.0), vec2(10.0, 11.0)), 2.0, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> egui::Context {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {}); // loads the fonts
        ctx
    }

    fn editor() -> Editor {
        let shot = Shot { width: 200, height: 100, rgba: vec![255; 200 * 100 * 4] };
        Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)))
    }

    fn line(a: Pos2, b: Pos2) -> Mark {
        Mark::Line { a, b, mid: a.lerp(b, 0.5), arrow: true, color: Color32::RED, width: 3.0 }
    }

    #[test]
    fn hits_strokes_with_some_slack() {
        let ctx = ctx();
        let l = line(pos2(10.0, 10.0), pos2(110.0, 10.0));
        assert!(mark_hit(&ctx, &l, pos2(60.0, 10.0)));
        assert!(mark_hit(&ctx, &l, pos2(60.0, 15.0))); // near the line
        assert!(!mark_hit(&ctx, &l, pos2(60.0, 30.0)));
        // A bent line is hit along its curve, not along the straight chord.
        let bent = Mark::Line {
            a: pos2(0.0, 0.0), b: pos2(100.0, 0.0), mid: pos2(50.0, 40.0),
            arrow: false, color: Color32::RED, width: 3.0,
        };
        assert!(mark_hit(&ctx, &bent, pos2(50.0, 40.0)));
        assert!(!mark_hit(&ctx, &bent, pos2(50.0, 0.0)));
    }

    #[test]
    fn rectangles_are_hit_on_the_border_only() {
        let ctx = ctx();
        let r = Mark::Rect {
            a: pos2(0.0, 0.0),
            b: pos2(100.0, 80.0),
            color: Color32::RED,
            width: 3.0,
            ellipse: false,
            filled: false,
        };
        assert!(mark_hit(&ctx, &r, pos2(0.0, 40.0)));
        assert!(mark_hit(&ctx, &r, pos2(50.0, 82.0)));
        assert!(!mark_hit(&ctx, &r, pos2(50.0, 40.0)));
    }

    #[test]
    fn text_is_hit_inside_its_box() {
        let ctx = ctx();
        let t = Mark::Text { pos: pos2(10.0, 10.0), text: "Hello".into(), color: Color32::RED, size: 20.0, style: TextStyle::Plain };
        assert!(mark_hit(&ctx, &t, pos2(20.0, 20.0)));
        assert!(!mark_hit(&ctx, &t, pos2(200.0, 20.0)));
        let r = mark_bounds(&ctx, &t);
        assert!(r.width() > 30.0 && r.height() > 15.0, "{r:?}");
    }

    #[test]
    fn topmost_mark_wins() {
        let ctx = ctx();
        let mut ed = editor();
        ed.push_mark(line(pos2(0.0, 50.0), pos2(100.0, 50.0)));
        ed.push_mark(line(pos2(50.0, 0.0), pos2(50.0, 100.0)));
        assert_eq!(ed.hit_mark(&ctx, pos2(50.0, 50.0)), Some(1));
        assert_eq!(ed.hit_mark(&ctx, pos2(10.0, 50.0)), Some(0));
        assert_eq!(ed.hit_mark(&ctx, pos2(10.0, 10.0)), None);
    }

    #[test]
    fn eraser_wipes_only_earlier_marks_and_undo_brings_them_back() {
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        let pen = |a: Pos2, b: Pos2, color: Color32| Mark::Pen { points: vec![a, b], color, width: 6.0 };
        ed.push_mark(pen(pos2(10.0, 50.0), pos2(190.0, 50.0), Color32::RED));
        ed.push_mark(Mark::Erase { points: vec![pos2(100.0, 10.0), pos2(100.0, 90.0)], width: 20.0 });
        // Drawn after the eraser stroke, so it stays.
        ed.push_mark(pen(pos2(90.0, 30.0), pos2(110.0, 30.0), Color32::BLUE));

        let px = |out: &Shot, x: u32, y: u32| {
            let i = ((y * out.width + x) * 4) as usize;
            [out.rgba[i], out.rgba[i + 1], out.rgba[i + 2]]
        };
        let out = ed.render();
        assert_eq!(px(&out, 100, 50), [255, 255, 255], "erased back to the screenshot");
        assert_eq!(px(&out, 40, 50), [255, 0, 0], "the rest of the line stays");
        assert_eq!(px(&out, 100, 30), [0, 0, 255], "later marks aren't erased");

        ed.undo(); // the blue line
        ed.undo(); // the eraser stroke
        assert_eq!(px(&ed.render(), 100, 50), [255, 0, 0]);
    }

    /// A 200×100 checkerboard (so mosaic/blur visibly change it).
    fn checker_editor() -> Editor {
        let mut rgba = Vec::with_capacity(200 * 100 * 4);
        for y in 0..100 {
            for x in 0..200 {
                let v = if (x / 3 + y / 3) % 2 == 0 { 0 } else { 255 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let shot = Shot { width: 200, height: 100, rgba };
        let mut ed = Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)));
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        ed
    }

    fn pixel(shot: &Shot, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * shot.width + x) * 4) as usize;
        shot.rgba[i..i + 4].try_into().unwrap()
    }

    /// Rebuilding only the changed pixels gives the same image as a full rebuild,
    /// and the second copy goes away when the last effect does.
    #[test]
    fn partial_rebuild_matches_full_rebuild() {
        let ctx = ctx();
        let mut ed = checker_editor();
        ed.rebuild_effects(&ctx);
        assert!(ed.effected.is_none(), "no copy without effects");

        let check = |ed: &mut Editor, what: &str| {
            ed.rebuild_effects(&ctx);
            let partial = ed.shot().rgba.clone();
            let (effected, px) = (ed.effected.take(), ed.effects_px.take());
            ed.rebuild_effects(&ctx); // from scratch
            assert!(ed.shot().rgba == partial, "{what}: partial rebuild differs");
            (ed.effected, ed.effects_px) = (effected, px);
        };
        let effect = |kind, a: Pos2, b: Pos2| Mark::Effect { a, b, kind, strength: 6.0 };
        ed.push_mark(effect(Effect::Mosaic, pos2(10.0, 10.0), pos2(90.0, 60.0)));
        check(&mut ed, "mosaic");
        ed.push_mark(effect(Effect::Blur, pos2(60.0, 30.0), pos2(150.0, 90.0)));
        check(&mut ed, "overlapping blur");
        if let Some(Mark::Effect { a, b, .. }) = ed.marks.first_mut() {
            (*a, *b) = (pos2(120.0, 5.0), pos2(195.0, 50.0)); // moved
        }
        check(&mut ed, "moved mosaic");
        ed.push_mark(Mark::Erase { points: vec![pos2(100.0, 0.0), pos2(130.0, 99.0)], width: 12.0 });
        check(&mut ed, "eraser stroke");
        ed.push_mark(Mark::EraseArea { a: pos2(0.0, 0.0), b: pos2(70.0, 40.0) });
        check(&mut ed, "eraser area");
        for n in 0..4 {
            ed.undo();
            check(&mut ed, &format!("undo {n}"));
        }
        assert!(ed.marks.is_empty());
        assert!(ed.effected.is_none(), "the copy is freed with the last effect");
        assert!(ed.shot().rgba == ed.original.rgba);
    }

    #[test]
    fn erasing_mosaic_restores_only_that_part() {
        let ctx = ctx();
        let mut ed = checker_editor();
        let mosaic = |a: Pos2, b: Pos2| Mark::Effect { a, b, kind: Effect::Mosaic, strength: 10.0 };
        ed.push_mark(mosaic(pos2(0.0, 0.0), pos2(200.0, 100.0)));
        // Area-erase the left part, brush-erase a stripe on the right.
        ed.push_mark(Mark::EraseArea { a: pos2(0.0, 0.0), b: pos2(60.0, 100.0) });
        ed.push_mark(Mark::Erase { points: vec![pos2(150.0, 0.0), pos2(150.0, 100.0)], width: 10.0 });
        // A mosaic drawn after the eraser isn't erased.
        ed.push_mark(mosaic(pos2(20.0, 40.0), pos2(50.0, 70.0)));
        ed.rebuild_effects(&ctx);

        let (orig, shot) = (&ed.original, ed.shot());
        let same = |x0: u32, x1: u32, y0: u32, y1: u32| {
            (y0..y1).all(|y| (x0..x1).all(|x| pixel(shot, x, y) == pixel(orig, x, y)))
        };
        assert!(same(0, 60, 0, 35), "area-erased part is the original again");
        assert!(same(146, 154, 0, 100), "brushed stripe is the original again");
        assert!(!same(80, 140, 0, 100), "the rest is still mosaic");
        assert!(!same(20, 50, 40, 70), "the later mosaic stays");

        // The export matches, and undo brings the mosaic back.
        let out = ed.render();
        assert_eq!(pixel(&out, 10, 10), pixel(orig, 10, 10));
        ed.undo();
        ed.undo();
        ed.undo();
        ed.rebuild_effects(&ctx);
        assert!(!(0..60).all(|x| pixel(ed.shot(), x, 10) == pixel(&ed.original, x, 10)));
    }

    #[test]
    fn area_eraser_wipes_marks_inside_the_rectangle() {
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        ed.push_mark(Mark::Pen {
            points: vec![pos2(10.0, 50.0), pos2(190.0, 50.0)],
            color: Color32::RED,
            width: 6.0,
        });
        ed.push_mark(Mark::EraseArea { a: pos2(80.0, 20.0), b: pos2(120.0, 80.0) });
        let out = ed.render();
        assert_eq!(pixel(&out, 100, 50), [255, 255, 255, 255]);
        assert_eq!(pixel(&out, 40, 50), [255, 0, 0, 255]);
        assert_eq!(pixel(&out, 130, 50), [255, 0, 0, 255]);
    }

    /// Run one editor frame with these input events.
    fn drive(ed: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ed.frame(ctx));
    }

    /// Press at `from`, move to `to` in steps, release: a real mouse drag.
    fn mouse_drag(ed: &mut Editor, ctx: &egui::Context, from: Pos2, to: Pos2) {
        use egui::{Event, PointerButton};
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        drive(ed, ctx, vec![Event::PointerMoved(from)]);
        drive(ed, ctx, vec![button(from, true)]);
        for k in 1..=10 {
            drive(ed, ctx, vec![Event::PointerMoved(from.lerp(to, k as f32 / 10.0))]);
        }
        drive(ed, ctx, vec![button(to, false)]);
        drive(ed, ctx, vec![]);
    }

    /// Two monitors side by side: A (0,0) 100x100 at 100 %, B (100,0) 100x100 at 200 %.
    fn two_monitor_editor() -> Editor {
        let mut ed = editor(); // 200x100 capture
        ed.screens = vec![
            Screen {
                px: Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0)),
                units: [0, 0, 100, 100],
                to_points: 1.0,
            },
            Screen {
                px: Rect::from_min_size(pos2(100.0, 0.0), vec2(100.0, 100.0)),
                units: [100, 0, 100, 100],
                to_points: 0.5,
            },
        ];
        ed
    }

    #[test]
    fn monitors_are_joined_like_the_desktop_with_dark_gaps() {
        let red = [255, 0, 0, 255].repeat(4 * 2);
        let blue = [0, 0, 255, 255].repeat(2 * 2);
        // A: 4x2 at (0, 0); B: 2x2 at (4, -1), sticking out above A.
        let parts = [
            Part { rgba: &red, width: 4, height: 2, units: [0, 0, 4, 2], to_points: 1.0 },
            Part { rgba: &blue, width: 2, height: 2, units: [4, -1, 2, 2], to_points: 0.5 },
        ];
        let (shot, screens, ratio) = join_monitors(&parts);
        assert_eq!((shot.width, shot.height, ratio), (6, 3, 1.0));
        assert_eq!(pixel(&shot, 0, 1), [255, 0, 0, 255], "A starts one row down");
        assert_eq!(pixel(&shot, 0, 0), GAP, "above A is no monitor");
        assert_eq!(pixel(&shot, 4, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(&shot, 5, 2), GAP, "below B is no monitor");
        assert_eq!(screens[1].px, Rect::from_min_size(pos2(4.0, 0.0), vec2(2.0, 2.0)));
    }

    #[test]
    fn hovering_the_desktop_highlights_that_monitor() {
        let ctx = ctx();
        let mut ed = two_monitor_editor();
        drive(&mut ed, &ctx, vec![]);
        // 200x100 capture shown 800 wide: 4 points per pixel; B is x 400..800.
        click_at(&mut ed, &ctx, pos2(600.0, 200.0));
        assert_eq!(ed.selection, Some(Rect::from_min_max(pos2(400.0, 0.0), pos2(800.0, 400.0))));
    }

    #[test]
    fn scrolling_capture_uses_the_monitor_holding_most_of_the_area() {
        let ctx = ctx();
        let mut ed = two_monitor_editor();
        drive(&mut ed, &ctx, vec![]);
        // Mostly on B, a little on A.
        let job = ed.scroll_job(&ctx, [90, 10, 180, 60]);
        assert_eq!(job.monitor, (100, 0));
        assert_eq!(job.px, [0, 10, 80, 60], "cut to B, in B's own pixels");
        // B's points are half its pixels.
        assert_eq!(job.area, [50.0, 5.0, 40.0, 25.0]);
        assert_eq!(job.screen, [50.0, 0.0, 50.0, 50.0]);
    }

    #[test]
    fn a_pin_opens_at_its_desktop_pixels() {
        let ctx = ctx();
        let mut ed = two_monitor_editor();
        ed.desktop = (-1920, 0); // e.g. a monitor left of the main one
        drive(&mut ed, &ctx, vec![]);
        // Pixels 10,5 .. 50,25 of the capture (4 points per pixel).
        ed.selection = Some(Rect::from_min_max(pos2(40.0, 20.0), pos2(200.0, 100.0)));
        ed.editing = true;
        ed.finish(&ctx, Some(Action::Pin));
        let Some(Done::Pin(img, at)) = ed.outcome.lock().unwrap().take() else { panic!("no pin") };
        assert_eq!(at, (-1910, 5));
        assert_eq!((img.width, img.height), (40, 20));
    }

    #[test]
    fn toolbars_stay_on_the_monitor_of_the_selection() {
        let ctx = ctx();
        let mut ed = two_monitor_editor();
        drive(&mut ed, &ctx, vec![]);
        ed.selection = Some(Rect::from_min_max(pos2(500.0, 100.0), pos2(700.0, 300.0)));
        assert_eq!(ed.bar_screen(&ctx), Rect::from_min_max(pos2(400.0, 0.0), pos2(800.0, 400.0)));
        ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 300.0)));
        assert_eq!(ed.bar_screen(&ctx), Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 400.0)));
    }

    fn click_at(ed: &mut Editor, ctx: &egui::Context, p: Pos2) {
        use egui::{Event, PointerButton};
        let button = |pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        drive(ed, ctx, vec![Event::PointerMoved(p)]);
        drive(ed, ctx, vec![button(true)]);
        drive(ed, ctx, vec![button(false)]);
        drive(ed, ctx, vec![]);
    }

    /// An editor in drawing mode with a 300×200 selection on an 800×600 screen.
    #[test]
    fn the_capture_time_mouse_is_used_until_the_real_pointer_arrives() {
        let ctx = ctx();
        let mut ed = editor();
        ed.start_cursor = Some(pos2(50.0, 50.0));
        drive(&mut ed, &ctx, vec![]);
        assert_eq!(ed.start_cursor, Some(pos2(50.0, 50.0)), "no mouse event yet");
        drive(&mut ed, &ctx, vec![egui::Event::PointerMoved(pos2(60.0, 60.0))]);
        assert_eq!(ed.start_cursor, None, "egui knows the pointer now");
    }

    #[test]
    fn the_screenshot_keeps_its_proportions_in_a_taller_window() {
        let ctx = ctx();
        let mut ed = editor(); // 200x100 shot in an 800x600 window
        drive(&mut ed, &ctx, vec![]);
        assert_eq!(ed.scale, 0.25);
        // The bottom-right pixel maps to (800, 400), not to the window's bottom.
        assert_eq!(ed.origin + vec2(200.0, 100.0) / ed.scale, pos2(800.0, 400.0));
    }

    fn editing_editor(ctx: &egui::Context) -> Editor {
        let mut ed = editor();
        drive(&mut ed, ctx, vec![]);
        ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
        ed.editing = true;
        ed.tool = Tool::Rect;
        drive(&mut ed, ctx, vec![]);
        ed
    }

    #[test]
    fn shift_makes_squares_and_45_degree_lines_inside_the_selection() {
        let sel = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        let a = pos2(10.0, 10.0);
        assert_eq!(constrain(a, pos2(40.0, 25.0), true, sel), pos2(40.0, 40.0));
        // Up-left past the selection's edge: a smaller square that fits.
        assert_eq!(constrain(a, pos2(5.0, 30.0), true, sel), pos2(0.0, 20.0));
        // Too big for the selection: shrinks but stays square.
        let q = constrain(a, pos2(95.0, 200.0), true, sel);
        assert!((q.x - q.y).abs() < 0.01 && q.y <= 100.0);
        // Lines snap to the nearest 45°.
        let h = constrain(a, pos2(60.0, 14.0), false, sel);
        assert!((h.y - 10.0).abs() < 0.01, "almost flat → flat: {h:?}");
        let d = constrain(a, pos2(50.0, 46.0), false, sel);
        assert!(((d.x - a.x) - (d.y - a.y)).abs() < 0.01, "near diagonal → 45°: {d:?}");
    }

    #[test]
    fn shift_drag_draws_a_circle() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.tool = Tool::Rect;
        ed.ellipse = true;
        let sel = ed.selection.unwrap();
        ed.current = ed.new_mark(pos2(150.0, 150.0));
        ed.drag = Drag::Draw;
        ed.shift_down = true;
        ed.continue_drag(pos2(230.0, 190.0), sel);
        let Some(Mark::Rect { a, b, ellipse: true, .. }) = ed.current else { panic!("no ellipse") };
        assert_eq!((b - a).x, (b - a).y);
    }

    /// The exported ellipse is an outline: on the curve, not in the middle or corners.
    #[test]
    fn ellipse_exports_its_outline_and_is_picked_by_it() {
        let ctx = ctx();
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        let m = Mark::Rect {
            a: pos2(20.0, 20.0),
            b: pos2(180.0, 80.0),
            color: Color32::from_rgb(255, 0, 0),
            width: 3.0,
            ellipse: true,
            filled: false,
        };
        assert!(mark_hit(&ctx, &m, pos2(20.0, 50.0)), "left edge of the curve");
        assert!(!mark_hit(&ctx, &m, pos2(100.0, 50.0)), "centre");
        assert!(!mark_hit(&ctx, &m, pos2(22.0, 22.0)), "bounding-box corner");
        ed.push_mark(m);
        let out = ed.render();
        assert_eq!(pixel(&out, 20, 50), [255, 0, 0, 255]);
        assert_eq!(pixel(&out, 100, 20), [255, 0, 0, 255]);
        assert_eq!(pixel(&out, 100, 50), [255, 255, 255, 255]);
        assert_eq!(pixel(&out, 22, 22), [255, 255, 255, 255]);
    }

    /// Outline and Box add the contrasting colour (black for yellow text on white).
    #[test]
    fn text_styles_export_outline_and_box() {
        let black_pixels = |style| {
            let mut ed = editor();
            ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
            ed.push_mark(Mark::Text {
                pos: pos2(30.0, 30.0),
                text: "Hi".into(),
                color: Color32::from_rgb(255, 220, 0),
                size: 30.0,
                style,
            });
            let out = ed.render();
            let black = out.rgba.chunks(4).filter(|p| p[0] < 40 && p[1] < 40 && p[2] < 40).count();
            (black, pixel(&out, 30 - 4, 32))
        };
        let (plain, _) = black_pixels(TextStyle::Plain);
        let (outline, beside_outline) = black_pixels(TextStyle::Outline);
        let (boxed, in_padding) = black_pixels(TextStyle::Box);
        assert_eq!(plain, 0);
        assert!(outline > 50, "outline drew {outline} black pixels");
        assert_eq!(beside_outline, [255, 255, 255, 255], "outline hugs the letters");
        assert!(boxed > outline, "box fills behind the text");
        assert_eq!(in_padding, [0, 0, 0, 255], "the box reaches into the padding");
    }

    /// Filled shapes export solid (smooth ellipse edge) and are picked anywhere inside.
    #[test]
    fn filled_shapes_export_solid_and_are_picked_inside() {
        let ctx = ctx();
        let shape = |ellipse| Mark::Rect {
            a: pos2(20.0, 20.0),
            b: pos2(180.0, 80.0),
            color: Color32::from_rgb(0, 0, 255),
            width: 3.0,
            ellipse,
            filled: true,
        };
        let (rect, ell) = (shape(false), shape(true));
        assert!(mark_hit(&ctx, &rect, pos2(100.0, 50.0)), "inside the rectangle");
        assert!(mark_hit(&ctx, &ell, pos2(100.0, 50.0)), "inside the ellipse");
        assert!(!mark_hit(&ctx, &ell, pos2(24.0, 24.0)), "the ellipse's corner is outside");

        let render = |m| {
            let mut ed = editor();
            ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
            ed.push_mark(m);
            ed.render()
        };
        let blue = [0, 0, 255, 255];
        let white = [255, 255, 255, 255];
        let out = render(rect);
        assert_eq!(pixel(&out, 100, 50), blue);
        assert_eq!(pixel(&out, 21, 21), blue, "rectangle corners are filled");
        assert_eq!(pixel(&out, 19, 50), white);
        let out = render(ell);
        assert_eq!(pixel(&out, 100, 50), blue);
        assert_eq!(pixel(&out, 22, 50), blue, "filled up to the left edge");
        assert_eq!(pixel(&out, 22, 22), white, "corner stays clear");
        let soft = out.rgba.chunks(4).filter(|p| p[0] > 20 && p[0] < 235).count();
        assert!(soft > 50, "smooth (blended) edge pixels: {soft}");
    }

    #[test]
    fn fill_switch_changes_the_picked_shape_with_undo() {
        let mut ed = editor();
        ed.push_mark(Mark::Rect {
            a: pos2(10.0, 10.0),
            b: pos2(60.0, 40.0),
            color: Color32::RED,
            width: 3.0,
            ellipse: true,
            filled: false,
        });
        ed.picked = Some(0);
        ed.set_fill(true);
        assert!(matches!(ed.marks[0], Mark::Rect { filled: true, ellipse: true, .. }));
        assert!(ed.filled, "new shapes are filled too");
        ed.undo();
        assert!(matches!(ed.marks[0], Mark::Rect { filled: false, .. }));
    }

    #[test]
    fn shape_switch_turns_the_picked_rectangle_into_an_ellipse_with_undo() {
        let mut ed = editor();
        ed.push_mark(Mark::Rect {
            a: pos2(10.0, 10.0),
            b: pos2(60.0, 40.0),
            color: Color32::RED,
            width: 3.0,
            ellipse: false,
            filled: false,
        });
        ed.picked = Some(0);
        ed.set_shape(true);
        assert!(matches!(ed.marks[0], Mark::Rect { ellipse: true, .. }));
        assert!(ed.ellipse, "new shapes are ellipses too");
        ed.undo();
        assert!(matches!(ed.marks[0], Mark::Rect { ellipse: false, .. }));
    }

    #[test]
    fn text_style_applies_to_the_picked_text_with_undo() {
        let mut ed = editor();
        ed.push_mark(Mark::Text {
            pos: pos2(5.0, 5.0),
            text: "a".into(),
            color: Color32::RED,
            size: 20.0,
            style: TextStyle::Plain,
        });
        ed.picked = Some(0);
        ed.set_text_style(TextStyle::Box);
        assert!(matches!(ed.marks[0], Mark::Text { style: TextStyle::Box, .. }));
        assert_eq!(ed.text_style, TextStyle::Box, "new text uses it too");
        ed.undo();
        assert!(matches!(ed.marks[0], Mark::Text { style: TextStyle::Plain, .. }));
    }

    /// Clicking a preset in the open palette sets the colour (also on the picked
    /// mark) and closes the palette.
    #[test]
    fn palette_preset_sets_the_color() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.push_mark(line(pos2(150.0, 150.0), pos2(250.0, 250.0)));
        ed.picked = Some(0);
        let presets: Vec<Color32> =
            PRESET_COLORS.iter().map(|&(_, [r, g, b])| Color32::from_rgb(r, g, b)).collect();
        // Find a preset by clicking along the area under the toolbar.
        let mut hit = None;
        'scan: for y in (340..440).step_by(4) {
            for x in (0..800).step_by(4) {
                ed.palette_open = true;
                ed.color = Color32::from_rgb(1, 2, 3);
                drive(&mut ed, &ctx, vec![]);
                click_at(&mut ed, &ctx, pos2(x as f32, y as f32));
                if presets.contains(&ed.color) {
                    hit = Some(ed.color);
                    break 'scan;
                }
            }
        }
        let c = hit.expect("no click hit a preset in the palette");
        assert!(!ed.palette_open, "picking a preset closes the palette");
        assert!(matches!(ed.marks[0], Mark::Line { color, .. } if color == c), "picked mark recolored");
    }

    /// A click outside the open palette only closes it: nothing gets drawn, and a
    /// custom colour picked meanwhile joins the recent colours.
    #[test]
    fn click_outside_closes_the_palette_without_drawing() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.palette_open = true;
        ed.color = Color32::from_rgb(10, 20, 30); // as if picked with Custom
        drive(&mut ed, &ctx, vec![]);
        mouse_drag(&mut ed, &ctx, pos2(150.0, 130.0), pos2(250.0, 200.0));
        assert!(!ed.palette_open);
        assert!(ed.marks.is_empty(), "the closing click drew a mark");
        assert_eq!(ed.recent_colors, vec![Color32::from_rgb(10, 20, 30)]);

        // The next drag draws as usual.
        mouse_drag(&mut ed, &ctx, pos2(150.0, 130.0), pos2(250.0, 200.0));
        assert_eq!(ed.marks.len(), 1);
    }

    #[test]
    fn recent_colors_are_newest_first_without_presets_or_repeats() {
        let mut ed = editor();
        for c in [(1, 1, 1), (2, 2, 2), (255, 40, 40), (1, 1, 1), (3, 3, 3), (4, 4, 4)] {
            ed.color = Color32::from_rgb(c.0, c.1, c.2);
            ed.palette_open = true;
            ed.close_palette();
        }
        let rgb = |v| Color32::from_rgb(v, v, v);
        assert_eq!(ed.recent_colors, vec![rgb(4), rgb(3), rgb(1)]);
    }

    /// Clicking the toolbar's Area button switches the eraser to Area mode
    /// (found by clicking along the bar under the selection).
    #[test]
    fn area_button_switches_the_eraser_mode() {
        use egui::{Event, PointerButton};
        let ctx = ctx();
        let mut ed = editor();
        drive(&mut ed, &ctx, vec![]);
        ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
        ed.editing = true;
        let click = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut hits = Vec::new();
        for y in (304..400).step_by(6) {
            for x in (0..800).step_by(6) {
                ed.tool = Tool::Eraser;
                ed.eraser_area = false;
                let p = pos2(x as f32, y as f32);
                drive(&mut ed, &ctx, vec![Event::PointerMoved(p)]);
                drive(&mut ed, &ctx, vec![click(p, true)]);
                drive(&mut ed, &ctx, vec![click(p, false)]);
                if ed.eraser_area { hits.push((x, y)); }
                drive(&mut ed, &ctx, vec![Event::PointerGone]);
            }
        }
        assert!(!hits.is_empty(), "no click on the toolbar turned on Area mode");
    }

    #[test]
    fn area_eraser_works_with_a_real_mouse_drag() {
        let ctx = ctx();
        let mut ed = editor();
        drive(&mut ed, &ctx, vec![]); // first frame: texture, layout
        // On an 800×600 screen, away from the toolbars (which sit under it).
        ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
        ed.editing = true;
        ed.push_mark(line(pos2(120.0, 200.0), pos2(380.0, 200.0)));
        ed.tool = Tool::Eraser;
        ed.eraser_area = true;
        mouse_drag(&mut ed, &ctx, pos2(150.0, 150.0), pos2(250.0, 250.0));
        let kinds: Vec<&str> = ed.marks.iter().map(|m| match m {
            Mark::EraseArea { .. } => "area",
            Mark::Erase { .. } => "brush",
            Mark::Line { .. } => "line",
            _ => "other",
        }).collect();
        assert_eq!(kinds, ["line", "area"], "selection now {:?}", ed.selection);
    }

    /// The daemon's "pin now" signal reaches an open editor exactly once.
    /// Uses its own event: the real one is checked by the other editor tests
    /// running in parallel (every frame), and by any Pixtack editor that's open.
    #[cfg(windows)]
    #[test]
    fn pin_request_signal_is_seen_once() {
        let name = format!(r"Local\pixtack-test-pin-{}", std::process::id());
        let h = create_event(&name);
        assert!(h != 0);
        assert!(!event_fired(h));
        set_event(&name);
        assert!(event_fired(h));
        assert!(!event_fired(h), "auto-reset: one request, one pin");
    }

    #[test]
    fn tool_state_round_trip() {
        for t in Tool::ALL {
            assert!(Tool::from_name(t.name()) == Some(t));
        }
        let mut ed = editor();
        ed.tool = Tool::Eraser;
        ed.color = Color32::from_rgb(1, 2, 3);
        ed.width = 7.5;
        ed.eraser_area = true;
        let st = ed.state();
        let mut other = editor();
        other.restore(&State::from_text(&st.to_text()).unwrap());
        assert!(other.tool == Tool::Eraser);
        assert_eq!(other.color, Color32::from_rgb(1, 2, 3));
        assert_eq!(other.width, 7.5);
        assert!(other.eraser_area);
    }

    #[test]
    fn pin_key_from_the_settings_pins_in_the_editor() {
        use egui::{Event, Key, Modifiers};
        let ctx = ctx();
        let mut ed = editor();
        ed.settings.pin_hotkey = crate::settings::Hotkey::parse("Ctrl+Shift+P").unwrap();
        drive(&mut ed, &ctx, vec![]);
        ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
        ed.editing = true;
        let key = |key, mods: Modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: mods,
        };
        drive(&mut ed, &ctx, vec![key(Key::F3, Modifiers::NONE)]);
        assert!(ed.outcome.lock().unwrap().is_none(), "F3 is no longer the pin key");
        let ctrl_shift = Modifiers { ctrl: true, shift: true, command: true, ..Default::default() };
        // Like a real window: the held modifiers are part of the frame's input too.
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            modifiers: ctrl_shift,
            events: vec![key(Key::P, ctrl_shift)],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ed.frame(ctx));
        assert!(matches!(*ed.outcome.lock().unwrap(), Some(Done::Pin(..))));
    }

    #[test]
    fn eraser_draws_over_marks_instead_of_grabbing_them() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        ed.push_mark(line(pos2(10.0, 10.0), pos2(110.0, 10.0)));
        ed.tool = Tool::Eraser;
        ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 10.0));
        assert!(matches!(ed.drag, Drag::Draw));
        ed.continue_drag(pos2(80.0, 12.0), sel);
        ed.end_drag();
        assert_eq!(ed.marks.len(), 2);
        assert!(matches!(&ed.marks[1], Mark::Erase { points, .. } if points.len() == 2));
        assert!(matches!(ed.marks[0], Mark::Line { a, .. } if a == pos2(10.0, 10.0)), "not moved");
        assert_eq!(ed.picked, None, "an eraser stroke isn't selected");
        assert!(!mark_hit(&ctx, &ed.marks[1], pos2(70.0, 11.0)));
    }

    #[test]
    fn picked_box_resizes_from_its_grips_with_undo() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        ed.push_mark(Mark::Rect {
            a: pos2(20.0, 20.0),
            b: pos2(60.0, 50.0),
            color: Color32::RED,
            width: 2.0,
            ellipse: false,
            filled: false,
        });
        let original = ed.marks.clone();

        // Not picked: no grips, pressing the corner moves the box instead.
        assert!(ed.mark_grip_at(pos2(60.0, 50.0)).is_none());
        ed.picked = Some(0);

        // Drag the bottom-right corner out.
        ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 50.0));
        assert!(matches!(ed.drag, Drag::ResizeMark { index: 0, .. }));
        ed.continue_drag(pos2(90.0, 70.0), sel);
        ed.end_drag();
        let Mark::Rect { a, b, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*a, *b), (pos2(20.0, 20.0), pos2(90.0, 70.0)));

        // The left edge grip dragged past the right side flips the box.
        ed.drag = ed.begin_drag(&ctx, sel, pos2(20.0, 45.0));
        assert!(matches!(ed.drag, Drag::ResizeMark { .. }));
        ed.continue_drag(pos2(120.0, 45.0), sel);
        ed.end_drag();
        let Mark::Rect { a, b, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*a, *b), (pos2(90.0, 20.0), pos2(120.0, 70.0)));

        ed.undo();
        ed.undo();
        assert!(ed.marks == original, "undo restores the size");
    }

    #[test]
    fn shift_on_a_corner_grip_keeps_the_box_square() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        ed.push_mark(Mark::Rect {
            a: pos2(20.0, 20.0),
            b: pos2(60.0, 50.0),
            color: Color32::RED,
            width: 2.0,
            ellipse: true,
            filled: false,
        });
        ed.picked = Some(0);
        ed.shift_down = true;
        ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 50.0));
        ed.continue_drag(pos2(100.0, 70.0), sel);
        ed.end_drag();
        let Mark::Rect { a, b, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*a, *b), (pos2(20.0, 20.0), pos2(100.0, 100.0)), "a circle, kept inside");
    }

    #[test]
    fn ctrl_arrows_resize_the_picked_box_not_the_region() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        let sel = ed.selection.unwrap();
        ed.push_mark(Mark::Rect {
            a: pos2(150.0, 150.0),
            b: pos2(200.0, 200.0),
            color: Color32::RED,
            width: 2.0,
            ellipse: false,
            filled: false,
        });
        ed.picked = Some(0);
        let key = |key, shift| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers { ctrl: true, command: true, shift, ..Default::default() },
        };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            modifiers: egui::Modifiers { ctrl: true, command: true, ..Default::default() },
            events: vec![key(Key::ArrowRight, false), key(Key::ArrowDown, false)],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ed.frame(ctx));
        let Mark::Rect { a, b, .. } = &ed.marks[0] else { panic!() };
        let s = 1.0 / ed.scale;
        assert_eq!((*a, *b), (pos2(150.0, 150.0), pos2(200.0 + s, 200.0 + s)));
        assert_eq!(ed.selection, Some(sel), "the region stays");
        ed.undo(); // both keys came in one frame: one undo step
        let Mark::Rect { b, .. } = &ed.marks[0] else { panic!() };
        assert_eq!(*b, pos2(200.0, 200.0));
    }

    #[test]
    fn picked_line_ends_drag_and_keep_the_bend() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        ed.push_mark(line(pos2(10.0, 50.0), pos2(110.0, 50.0)));
        if let Mark::Line { mid, .. } = &mut ed.marks[0] {
            *mid = pos2(60.0, 30.0); // bent 20 up
        }
        let original = ed.marks.clone();

        // Not picked: pressing an end moves the whole line.
        ed.drag = ed.begin_drag(&ctx, sel, pos2(110.0, 50.0));
        assert!(matches!(ed.drag, Drag::MoveMark { .. }));
        ed.end_drag();

        ed.picked = Some(0);
        ed.drag = ed.begin_drag(&ctx, sel, pos2(110.0, 50.0));
        assert!(matches!(ed.drag, Drag::LineEnd { index: 0, b_end: true }));
        ed.continue_drag(pos2(150.0, 90.0), sel);
        ed.end_drag();
        let Mark::Line { a, b, mid, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*a, *b), (pos2(10.0, 50.0), pos2(150.0, 90.0)));
        assert_eq!(*mid, pos2(80.0, 50.0), "same offset from the new midpoint");

        // Shift: the end snaps to 45 degrees around the other end.
        ed.shift_down = true;
        ed.drag = ed.begin_drag(&ctx, sel, pos2(10.0, 50.0));
        assert!(matches!(ed.drag, Drag::LineEnd { b_end: false, .. }));
        ed.continue_drag(pos2(60.0, 88.0), sel);
        ed.end_drag();
        let Mark::Line { a, .. } = &ed.marks[0] else { panic!() };
        assert!((a.y - 90.0).abs() < 0.01, "horizontal from b: {a:?}");

        ed.undo();
        ed.undo();
        assert!(ed.marks == original, "undo restores both ends");
    }

    #[test]
    fn dragging_a_text_corner_scales_it_and_keeps_the_opposite_corner() {
        let ctx = ctx();
        let mut ed = editor();
        drive(&mut ed, &ctx, vec![]); // fonts
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        ed.selection = Some(sel);
        ed.push_mark(Mark::Text {
            pos: pos2(100.0, 100.0),
            text: "Hello".into(),
            color: Color32::RED,
            size: 20.0,
            style: TextStyle::Box,
        });
        let original = ed.marks.clone();
        let bounds = |ed: &Editor| match &ed.marks[0] {
            Mark::Text { pos, text, size, style, .. } => text_bounds(&ctx, *pos, text, *size, *style),
            _ => panic!(),
        };
        let r = bounds(&ed);
        assert!(ed.text_grip_at(&ctx, r.right_bottom()).is_none(), "no grips until picked");
        ed.picked = Some(0);

        // Bottom-right corner (its grip sits 4 points outside), dragged to double the size.
        let grip = r.right_bottom() + vec2(4.0, 4.0);
        ed.drag = ed.begin_drag(&ctx, sel, grip);
        assert!(matches!(ed.drag, Drag::ResizeText { index: 0, .. }));
        ed.continue_drag(r.min + r.size() * 2.0, sel);
        ed.end_drag();
        let Mark::Text { size, .. } = &ed.marks[0] else { panic!() };
        assert!((size - 40.0).abs() < 0.01, "size {size}");
        let big = bounds(&ed);
        assert!(big.min.distance(r.min) < 1.5, "top-left stays: {:?} vs {:?}", big.min, r.min);
        assert!((ed.text_size() - 40.0).abs() < 0.01, "the toolbar shows the new size");

        // Top-left corner dragged in: shrinks toward the bottom-right corner.
        ed.drag = ed.begin_drag(&ctx, sel, big.left_top() - vec2(4.0, 4.0));
        assert!(matches!(ed.drag, Drag::ResizeText { .. }));
        ed.continue_drag(big.min + big.size() * 0.5, sel);
        ed.end_drag();
        let Mark::Text { size, .. } = &ed.marks[0] else { panic!() };
        assert!((size - 20.0).abs() < 0.01, "size {size}");
        let small = bounds(&ed);
        assert!(small.max.distance(big.max) < 1.5, "bottom-right stays");

        ed.undo();
        ed.undo();
        assert!(ed.marks == original, "undo restores the size");
    }

    fn rect_at(x: f32, y: f32) -> Mark {
        Mark::Rect {
            a: pos2(x, y),
            b: pos2(x + 20.0, y + 20.0),
            color: Color32::RED,
            width: 2.0,
            ellipse: false,
            filled: false,
        }
    }

    #[test]
    fn step_tool_clicks_drop_numbered_circles_that_export() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.tool = Tool::Step;
        ed.color = Color32::from_rgb(0, 0, 255);
        click_at(&mut ed, &ctx, pos2(150.0, 150.0));
        click_at(&mut ed, &ctx, pos2(250.0, 150.0));
        let numbers: Vec<u32> = ed
            .marks
            .iter()
            .map(|m| match m {
                Mark::Step { n, .. } => *n,
                _ => panic!("not a step"),
            })
            .collect();
        assert_eq!(numbers, [1, 2]);
        assert_eq!(ed.picked, Some(1), "the new step is picked");

        // Clicking a step picks it instead of adding one.
        click_at(&mut ed, &ctx, pos2(152.0, 150.0));
        assert_eq!((ed.marks.len(), ed.picked), (2, Some(0)));

        // Deleting step 1 doesn't reuse a number: the next one is 3.
        ed.delete_picked();
        click_at(&mut ed, &ctx, pos2(350.0, 250.0));
        assert!(matches!(ed.marks.last(), Some(Mark::Step { n: 3, .. })));

        // Exported: a blue disc with a white ring and a light number.
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        let blue = Color32::from_rgb(0, 0, 255);
        ed.push_mark(Mark::Step { pos: pos2(100.0, 50.0), n: 1, color: blue, size: 20.0 });
        let out = ed.render();
        assert_eq!(pixel(&out, 115, 50), [0, 0, 255, 255], "inside the disc");
        let ring = pixel(&out, 100, 69);
        assert!(ring[0] > 200 && ring[1] > 200, "white ring: {ring:?}");
        let digit = (44..57).any(|y| pixel(&out, 100, y)[0] > 150);
        assert!(digit, "the number is drawn in a light colour on blue");
    }

    #[test]
    fn shift_click_and_shift_drag_pick_several_marks() {
        let ctx = ctx();
        let mut ed = editor();
        drive(&mut ed, &ctx, vec![]);
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        for x in [10.0, 60.0, 110.0] {
            ed.push_mark(rect_at(x, 10.0));
        }
        ed.pick(0);
        ed.shift_down = true;
        ed.toggle_pick(2);
        assert_eq!(ed.picks(), [0, 2]);
        assert_eq!(ed.single_pick(), None, "no resize grips with several picked");
        assert!(ed.mark_grip_at(pos2(30.0, 30.0)).is_none());
        ed.toggle_pick(0);
        assert_eq!(ed.picks(), [2], "Shift+click again takes it out");

        // Shift+drag a rectangle over the first two (touching is enough): added.
        ed.drag = ed.begin_drag(&ctx, sel, pos2(5.0, 60.0));
        assert!(matches!(ed.drag, Drag::PickArea { .. }));
        ed.continue_drag(pos2(65.0, 25.0), sel);
        ed.finish_pick_area(&ctx);
        ed.end_drag();
        assert_eq!(ed.picks(), [0, 1, 2]);

        // Without Shift, pressing empty space with the Move tool drops the picks.
        ed.shift_down = false;
        ed.drag = ed.begin_drag(&ctx, sel, pos2(100.0, 80.0));
        ed.end_drag();
        assert!(ed.picks().is_empty());
    }

    #[test]
    fn several_picked_marks_move_recolor_and_delete_together() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        for x in [10.0, 60.0, 110.0] {
            ed.push_mark(rect_at(x, 10.0));
        }
        ed.pick_all(vec![0, 2]);
        let original = ed.marks.clone();

        // Dragging one of them moves both picked ones; the middle stays.
        ed.drag = ed.begin_drag(&ctx, sel, pos2(10.0, 15.0));
        assert!(matches!(ed.drag, Drag::MoveMark { index: 0, .. }));
        ed.continue_drag(pos2(10.0, 45.0), sel);
        ed.end_drag();
        let top = |m: &Mark| match m {
            Mark::Rect { a, .. } => a.y,
            _ => panic!(),
        };
        assert_eq!(ed.marks.iter().map(top).collect::<Vec<_>>(), [40.0, 10.0, 40.0]);
        assert_eq!(ed.picks(), [0, 2], "still both picked");

        ed.color = Color32::GREEN;
        ed.restyle_picked(100.0, false, true);
        let colors: Vec<Color32> = ed
            .marks
            .iter()
            .map(|m| match m {
                Mark::Rect { color, .. } => *color,
                _ => panic!(),
            })
            .collect();
        assert_eq!(colors, [Color32::GREEN, Color32::RED, Color32::GREEN]);

        ed.delete_picked();
        assert_eq!(ed.marks.len(), 1);
        assert_eq!(top(&ed.marks[0]), 10.0, "the unpicked one is left");
        ed.undo();
        ed.undo();
        ed.undo();
        assert!(ed.marks == original, "undo brings back each step");
    }

    #[test]
    fn ctrl_a_picks_all_and_ctrl_d_duplicates_them() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.push_mark(rect_at(150.0, 150.0));
        ed.push_mark(Mark::Step { pos: pos2(250.0, 200.0), n: 1, color: Color32::RED, size: 14.0 });
        ed.push_mark(Mark::Erase { points: vec![pos2(300.0, 200.0)], width: 8.0 });
        let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        let press = |ed: &mut Editor, key| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                modifiers: ctrl,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ed.frame(ctx));
        };
        press(&mut ed, Key::A);
        assert_eq!(ed.picks(), [0, 1], "everything but the eraser stroke");

        press(&mut ed, Key::D);
        assert_eq!(ed.marks.len(), 5);
        assert!(matches!(ed.marks[3], Mark::Rect { a, .. } if a == pos2(166.0, 166.0)));
        assert!(
            matches!(ed.marks[4], Mark::Step { n: 2, pos, .. } if pos == pos2(266.0, 216.0)),
            "a copied step gets the next number"
        );
        assert_eq!(ed.picks(), [3, 4], "the copies are picked, ready to move");
        ed.undo();
        assert_eq!(ed.marks.len(), 3, "one undo removes all copies");
    }

    #[test]
    fn text_sizes_cover_13_to_200_and_round_trip() {
        assert_eq!(text_size_for(1.0), TEXT_MIN);
        assert_eq!(text_size_for(3.0), 19.0, "small sizes are as before");
        assert_eq!(text_size_for(TEXT_KNEE), 28.0);
        assert!((text_size_for(12.0) - TEXT_MAX).abs() < 0.01);
        let mut last = 0.0;
        for k in 0..=110 {
            let w = 1.0 + k as f32 * 0.1;
            let size = text_size_for(w);
            assert!(size > last, "grows steadily at {w}");
            assert!((width_for_text(size) - w).abs() < 0.001, "round trip at {w}");
            last = size;
        }
    }

    #[test]
    fn esc_unpicks_first_then_cancels() {
        let ctx = ctx();
        let mut ed = editing_editor(&ctx);
        ed.push_mark(rect_at(150.0, 150.0));
        ed.pick(0);
        // Did this frame ask the window to close?
        let esc = |ed: &mut Editor| -> bool {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| ed.frame(ctx));
            out.viewport_output.values().any(|v| {
                v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close))
            })
        };
        assert!(!esc(&mut ed), "the first Esc doesn't close the editor");
        assert!(ed.picks().is_empty(), "it unpicks");
        assert_eq!(ed.marks.len(), 1, "and keeps the drawing");
        assert!(esc(&mut ed), "the second Esc cancels");
    }

    #[test]
    fn move_delete_undo_redo() {
        let ctx = ctx();
        let mut ed = editor();
        let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        ed.selection = Some(sel);
        ed.push_mark(line(pos2(10.0, 10.0), pos2(60.0, 10.0)));
        let original = ed.marks.clone();

        // Drag the line 20 points down (grabbed away from its middle bend dot).
        ed.drag = ed.begin_drag(&ctx, sel, pos2(15.0, 10.0));
        assert!(matches!(ed.drag, Drag::MoveMark { index: 0, .. }));
        ed.continue_drag(pos2(15.0, 20.0), sel);
        ed.continue_drag(pos2(15.0, 30.0), sel);
        ed.end_drag();
        let Mark::Line { a, b, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*a, *b), (pos2(10.0, 30.0), pos2(60.0, 30.0)));

        ed.undo();
        assert!(ed.marks == original, "undo restores the position");
        ed.redo();
        let Mark::Line { a, .. } = &ed.marks[0] else { panic!() };
        assert_eq!(*a, pos2(10.0, 30.0));

        // Pressing on a mark without moving it leaves no extra undo step.
        let steps = ed.history.len();
        ed.drag = ed.begin_drag(&ctx, sel, pos2(15.0, 30.0));
        assert!(matches!(ed.drag, Drag::MoveMark { .. }));
        ed.end_drag();
        assert_eq!(ed.history.len(), steps);

        // Delete the picked mark, then undo the delete.
        ed.picked = Some(0);
        ed.delete_picked();
        assert!(ed.marks.is_empty());
        ed.undo();
        assert_eq!(ed.marks.len(), 1);
    }

    #[test]
    fn wheel_resizes_the_last_drawn_mark_in_one_undo_step() {
        let mut ed = editor();
        ed.width = 3.0;
        ed.current = Some(line(pos2(10.0, 10.0), pos2(90.0, 10.0)));
        ed.drag = Drag::Draw;
        ed.end_drag();
        assert_eq!(ed.picked, Some(0), "a new mark stays picked");
        let steps = ed.history.len();

        // Three wheel notches in quick succession.
        for (k, t) in [1.0, 1.1, 1.2].into_iter().enumerate() {
            ed.width = 4.0 + k as f32;
            ed.restyle_picked(t, true, false);
        }
        let Mark::Line { width, color, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*width, *color), (6.0, Color32::RED), "size changed, colour kept");
        assert_eq!(ed.history.len(), steps + 1, "one undo step for the burst");
        ed.undo();
        let Mark::Line { width, .. } = &ed.marks[0] else { panic!() };
        assert_eq!(*width, 3.0);
    }

    #[test]
    fn picking_loads_the_marks_style() {
        let mut ed = editor();
        ed.push_mark(Mark::Pen {
            points: vec![pos2(0.0, 0.0), pos2(10.0, 10.0)],
            color: Color32::from_rgba_unmultiplied(0, 200, 0, 100), // marker
            width: 20.0,
        });
        ed.width = 1.0;
        ed.pick(0);
        assert_eq!(ed.width, 5.0);
        assert_eq!(ed.color, Color32::from_rgb(0, 200, 0));
        // Recolouring a marker keeps it translucent.
        ed.color = Color32::from_rgb(0, 0, 255);
        ed.restyle_picked(5.0, false, true);
        let Mark::Pen { color, width, .. } = &ed.marks[0] else { panic!() };
        assert_eq!((*color, *width), (Color32::from_rgba_unmultiplied(0, 0, 255, 100), 20.0));
    }

    /// Timing check: `cargo test --release --bin pixtack rebuild_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn rebuild_speed() {
        let ctx = ctx();
        let shot = Shot { width: 1920, height: 1080, rgba: vec![128; 1920 * 1080 * 4] };
        let mut ed = Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)));
        ed.scale = 1.25;
        ed.marks.push(Mark::Effect { a: pos2(100.0, 100.0), b: pos2(600.0, 500.0), kind: Effect::Blur, strength: 12.0 });
        ed.marks.push(Mark::Effect { a: pos2(700.0, 100.0), b: pos2(1200.0, 500.0), kind: Effect::Mosaic, strength: 14.0 });
        ed.rebuild_effects(&ctx);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            ed.rebuild_effects(&ctx);
        }
        println!("rebuild: {:.1} ms each", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        let ms = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        };
        let mut img = ed.original.clone();
        println!("clone: {:.1} ms", ms(&mut || img = ed.original.clone()));
        println!("blur 625x500 r15: {:.1} ms", ms(&mut || raster::blur(&mut img, 125, 125, 750, 625, 15)));
        println!("mosaic 625x500: {:.1} ms", ms(&mut || raster::pixelate(&mut img, 875, 125, 1500, 625, 18)));
        println!("to ColorImage: {:.1} ms", ms(&mut || {
            let _ = egui::ColorImage::from_rgba_unmultiplied([1920, 1080], &img.rgba);
        }));
    }

    #[test]
    fn reediting_text_is_one_undo_step() {
        let mut ed = editor();
        ed.push_mark(Mark::Text { pos: pos2(5.0, 5.0), text: "old".into(), color: Color32::BLUE, size: 22.0, style: TextStyle::Plain });
        ed.reedit_text(0);
        assert!(ed.marks.is_empty());
        assert_eq!(ed.color, Color32::BLUE);
        assert!((ed.text_size() - 22.0).abs() < 0.01, "same size as before");
        ed.typing.as_mut().unwrap().text = "new".into();
        ed.commit_text();
        let Mark::Text { text, .. } = &ed.marks[0] else { panic!() };
        assert_eq!(text, "new");
        ed.undo();
        let Mark::Text { text, .. } = &ed.marks[0] else { panic!() };
        assert_eq!(text, "old");
    }
}
