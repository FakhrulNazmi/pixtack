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

mod capture;
mod marks;
mod render;
mod toolbar;
mod ui;

use capture::*;
use marks::*;
use toolbar::*;

pub use capture::{editor_is_open, request_pin, run, run_edit};

const ACCENT: Color32 = Color32::from_rgb(0, 174, 255);
/// How opaque the Marker's strokes and boxes are (of 255).
const HIGHLIGHT_ALPHA: u8 = 100;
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
    Step,    // numbered circles: 1, 2, 3…
    Magnify, // zoom bubble: a part of the screenshot shown bigger
}

impl Tool {
    const ALL: [Tool; 12] = [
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
        Tool::Magnify,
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
            Tool::Magnify => "Zoom",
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

#[derive(Clone, Copy)]
enum Drag {
    None,
    Draw,
    Bend(usize),
    /// Moving an existing mark; `last` is the pointer position of the previous frame.
    MoveMark {
        index: usize,
        last: Pos2,
    },
    /// Dragging a grip of the picked rectangle / ellipse / mosaic / blur box.
    ResizeMark {
        index: usize,
        edges: Edges,
    },
    /// Dragging a corner of the picked text: scales its font size, the
    /// opposite corner (`anchor`) stays put. `start` is its area when grabbed.
    ResizeText {
        index: usize,
        anchor: Pos2,
        start: Rect,
        start_size: f32,
        start_pos: Pos2,
    },
    /// Dragging one end of the picked line / arrow (`b` end if true).
    LineEnd {
        index: usize,
        b_end: bool,
    },
    Resize(Edges),
    Move {
        start: Rect,
        from: Pos2,
    },
    /// Shift+drag with the Move tool: pick every mark the rectangle touches.
    PickArea {
        from: Pos2,
        to: Pos2,
    },
}

/// One undo step: the marks, and the selection (resizing it crops the image).
#[derive(Clone, PartialEq)]
struct Snap {
    marks: Vec<Mark>,
    selection: Option<Rect>,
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
    Qr,  // same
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
    history: Vec<Snap>,
    future: Vec<Snap>,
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
    size_hint_until: f64, // show the size indicator until this time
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
    /// The Marker highlights a dragged box (true) or follows the mouse (false).
    marker_area: bool,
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
            marker_area: false,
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
        self.marker_area = st.marker_area;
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
            marker_area: self.marker_area,
            ellipse: self.ellipse,
            filled: self.filled,
            text_style: self.text_style.name().to_owned(),
            recent_colors: self
                .recent_colors
                .iter()
                .map(|c| c.to_srgba_unmultiplied())
                .collect(),
        }
    }

    /// Move everything that is stored in screen points (selection, marks, text
    /// being typed) by `d`, so it stays attached to the image when it scrolls.
    fn pan(&mut self, d: Vec2) {
        let shift_mark = |m: &mut Mark| translate_mark(m, d);
        self.marks.iter_mut().for_each(shift_mark);
        for snap in self.history.iter_mut().chain(self.future.iter_mut()) {
            snap.marks.iter_mut().for_each(shift_mark);
            if let Some(sel) = snap.selection.as_mut() {
                *sel = sel.translate(d);
            }
        }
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
        let r = Rect::from_min_max(
            pos2(px[0] as f32, px[1] as f32),
            pos2(px[2] as f32, px[3] as f32),
        );
        let area = |s: &Screen| s.px.intersect(r).area().max(0.0);
        let Some(s) = self
            .screens
            .iter()
            .max_by(|a, b| area(a).total_cmp(&area(b)))
        else {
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
            px: [
                rel.x as u32,
                rel.y as u32,
                (rel.x + r.width()) as u32,
                (rel.y + r.height()) as u32,
            ],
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
            Some(Mark::Magnify { radius, .. }) => *radius = magnify_radius(w),
            _ => {}
        }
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

    /// Read the QR codes in the selection: copy what they say and close, like OCR.
    fn read_qr(&mut self, ctx: &egui::Context) {
        if self.close_at.is_some() || self.selection.is_none() {
            return;
        }
        self.commit_text();
        if self.effects_dirty {
            self.rebuild_effects(ctx);
        }
        let now = ctx.input(|i| i.time);
        let found = crate::qr::decode(&self.render());
        if found.is_empty() {
            self.notice = Some(("No QR code found".to_owned(), now + 1.5));
            return;
        }
        let what = match found.len() {
            1 => "Copied the QR code".to_owned(),
            n => format!("Copied {n} QR codes"),
        };
        self.notice = Some((what, now + 0.7));
        self.close_at = Some(now + 0.7);
        *self.outcome.lock().unwrap() = Some(Done::Text(found.join("\n")));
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

    // ---------- history ----------

    /// Remember the marks as they are now, before changing them.
    fn snap(&self) -> Snap {
        Snap {
            marks: self.marks.clone(),
            selection: self.selection,
        }
    }

    fn snapshot(&mut self) {
        self.history.push(self.snap());
        self.future.clear();
    }

    /// Drop the last snapshot if nothing actually changed since it (e.g. a click
    /// on a mark without moving it).
    fn drop_snapshot_if_unchanged(&mut self) {
        if self.history.last() == Some(&self.snap()) {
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
            let cur = self.snap();
            self.restore_snap(prev);
            self.future.push(cur);
            self.after_history_jump();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            let cur = self.snap();
            self.restore_snap(next);
            self.history.push(cur);
            self.after_history_jump();
        }
    }

    fn restore_snap(&mut self, s: Snap) {
        self.marks = s.marks;
        // A selection only comes back while editing (there always is one then).
        if s.selection.is_some() {
            self.selection = s.selection;
        }
    }

    fn after_history_jump(&mut self) {
        self.unpick();
        // Mosaic/blur live in the pixels, so rebuild them if there are any.
        let has_effect = |ms: &[Mark]| ms.iter().any(|m| matches!(m, Mark::Effect { .. }));
        if has_effect(&self.marks)
            || self.history.last().is_some_and(|s| has_effect(&s.marks))
            || self.future.last().is_some_and(|s| has_effect(&s.marks))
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
        let Some(p) = self.picked.filter(|&i| i < self.marks.len()) else {
            return Vec::new();
        };
        let mut v: Vec<usize> = self
            .group
            .iter()
            .copied()
            .filter(|&i| i < self.marks.len())
            .collect();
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
            Mark::Rect { width, color, .. } | Mark::Pen { width, color, .. } if color.a() < 255 => {
                // Marker (a stroke or a box): translucent, a stroke 4x wider.
                let [r, g, b, _] = color.to_srgba_unmultiplied();
                let w = if matches!(m, Mark::Pen { .. }) {
                    width / 4.0
                } else {
                    *width
                };
                (w, Color32::from_rgb(r, g, b))
            }
            Mark::Rect { width, color, .. } | Mark::Line { width, color, .. } => (*width, *color),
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
            Mark::Magnify { radius, color, .. } => (magnify_width(*radius), *color),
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
        let highlight = Color32::from_rgba_unmultiplied(r, g, b, HIGHLIGHT_ALPHA);
        match &mut self.marks[i] {
            // A Marker box stays translucent.
            Mark::Rect {
                width, color: mc, ..
            } if mc.a() < 255 => {
                if size {
                    *width = w;
                }
                if color {
                    *mc = highlight;
                }
            }
            Mark::Rect {
                width, color: mc, ..
            }
            | Mark::Line {
                width, color: mc, ..
            } => {
                if size {
                    *width = w;
                }
                if color {
                    *mc = c;
                }
            }
            Mark::Pen {
                width, color: mc, ..
            } => {
                let marker = mc.a() < 255;
                if size {
                    *width = if marker { w * 4.0 } else { w };
                }
                if color {
                    *mc = if marker { highlight } else { c };
                }
            }
            Mark::Text {
                size: ts,
                color: mc,
                ..
            } => {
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
            Mark::Step {
                size: st,
                color: mc,
                ..
            } => {
                if size {
                    *st = step_radius(w);
                }
                if color {
                    *mc = c;
                }
            }
            Mark::Magnify {
                radius, color: mc, ..
            } => {
                if size {
                    *radius = magnify_radius(w);
                }
                if color {
                    *mc = c;
                }
            }
        }
    }

    /// A zoom bubble just clicked (not dragged out): put the lens up and to the
    /// right of the spot, or wherever it fits inside the selection.
    fn place_bubble(&self, m: &mut Mark) {
        let (
            Mark::Magnify {
                src, pos, radius, ..
            },
            Some(sel),
        ) = (m, self.selection)
        else {
            return;
        };
        if pos.distance(*src) > *radius / ZOOM {
            return; // dragged to where it should go
        }
        let gap = *radius * 1.6;
        let tries = [
            vec2(gap, -gap),
            vec2(-gap, -gap),
            vec2(gap, gap),
            vec2(-gap, gap),
        ];
        let fits = |c: Pos2| sel.shrink(*radius).contains(c);
        *pos = tries
            .iter()
            .map(|d| *src + *d)
            .find(|c| fits(*c))
            .unwrap_or(*src + tries[0]);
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
                let color = Color32::from_rgba_unmultiplied(r, g, b, HIGHLIGHT_ALPHA);
                if self.marker_area {
                    // Area: a see-through box over what you drag across.
                    Mark::Rect {
                        a: p,
                        b: p,
                        color,
                        width,
                        ellipse: false,
                        filled: true,
                    }
                } else {
                    Mark::Pen {
                        points: vec![p],
                        color,
                        width: width * 4.0,
                    }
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
            Tool::Magnify => Mark::Magnify {
                src: p,
                pos: p,
                radius: magnify_radius(width),
                color,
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
        let Some(Mark::Line { a, b, .. }) = self.marks.get(i) else {
            return None;
        };
        let near = |q: &Pos2| q.distance(p) <= HANDLE_RADIUS + 4.0;
        // The `b` end first: it was drawn last, and wins when the line is tiny.
        [(b, true), (a, false)]
            .into_iter()
            .find(|(q, _)| near(q))
            .map(|(_, e)| (i, e))
    }

    /// The picked text's area, if the picked mark is text.
    fn picked_text_bounds(&self, ctx: &egui::Context) -> Option<(usize, Rect)> {
        let i = self.single_pick()?;
        match self.marks.get(i)? {
            Mark::Text {
                pos,
                text,
                size,
                style,
                ..
            } => Some((i, text_bounds(ctx, *pos, text, *size, *style))),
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
                    return Drag::ResizeText {
                        index,
                        anchor,
                        start,
                        start_size,
                        start_pos,
                    };
                }
            }
            if let Some((index, b_end)) = self.line_end_at(o) {
                self.snapshot();
                return Drag::LineEnd { index, b_end };
            }
        }
        if let Some(e) = grip_at(sel, o) {
            // While editing, resizing the selection crops the image: one undo step.
            if self.editing {
                self.snapshot();
            }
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
                let Some(m) = self.marks.get_mut(index) else {
                    return;
                };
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
            Drag::ResizeText {
                index,
                anchor,
                start,
                start_size,
                start_pos,
            } => {
                let p = p.clamp(sel.min, sel.max);
                // How far along the anchor → grabbed-corner diagonal the pointer is.
                let corner = start.center() + (start.center() - anchor);
                let diag = corner - anchor;
                let k = (p - anchor).dot(diag) / diag.length_sq().max(1.0);
                let size = (start_size * k).clamp(TEXT_MIN, TEXT_MAX);
                let k = size / start_size;
                let w = start.size() * k;
                let min = pos2(
                    if diag.x > 0.0 {
                        anchor.x
                    } else {
                        anchor.x - w.x
                    },
                    if diag.y > 0.0 {
                        anchor.y
                    } else {
                        anchor.y - w.y
                    },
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
                    let p = if shift {
                        constrain(other, p, false, sel)
                    } else {
                        p
                    };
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
                self.drag = Drag::PickArea {
                    from,
                    to: p.clamp(sel.min, sel.max),
                };
            }
            Drag::Draw => {
                let p = p.clamp(sel.min, sel.max);
                let shift = self.shift_down;
                match self.current.as_mut() {
                    Some(Mark::Rect { a, b, .. }) => {
                        *b = if shift {
                            constrain(*a, p, true, sel)
                        } else {
                            p
                        };
                    }
                    Some(Mark::Effect { b, .. }) | Some(Mark::EraseArea { b, .. }) => *b = p,
                    Some(Mark::Step { pos, .. }) => *pos = p, // dragged into place
                    Some(Mark::Magnify { pos, .. }) => *pos = p, // the lens follows the mouse
                    Some(Mark::Line { a, b, mid, .. }) => {
                        let p = if shift {
                            constrain(*a, p, false, sel)
                        } else {
                            p
                        };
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
        let Drag::PickArea { from, to } = self.drag else {
            return;
        };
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
        if let (Drag::Resize(_), true) = (self.drag, self.editing) {
            self.drop_snapshot_if_unchanged();
        }
        if let Drag::MoveMark { index, .. }
        | Drag::ResizeMark { index, .. }
        | Drag::ResizeText { index, .. }
        | Drag::LineEnd { index, .. }
        | Drag::Bend(index) = self.drag
        {
            self.drop_snapshot_if_unchanged();
            let moved = self.picks().into_iter().chain([index]);
            if moved
                .into_iter()
                .any(|i| matches!(self.marks.get(i), Some(Mark::Effect { .. })))
            {
                self.effects_dirty = true; // re-apply the mosaic/blur at its new spot
            }
        }
        if let Drag::Draw = self.drag {
            if let Some(mut m) = self.current.take() {
                self.place_bubble(&mut m);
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
}

#[cfg(test)]
mod tests;
