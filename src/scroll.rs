//! Scrolling capture: the user scrolls a window by hand while we keep
//! grabbing the selected area and stitch the new rows onto a tall image.
//!
//! Runs as its own process (`pixtack scroll …`), started by the editor after its
//! overlay has closed, so nothing of ours covers the content being captured.

use crate::output::{self, Shot};
use crate::settings_window::Palette;
use anyhow::{anyhow, Result};
use eframe::egui::{self, vec2, Align, Color32, Layout, Margin, RichText, Stroke};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Tallest image we build. Kept under 16384, a common GPU texture size limit, so
/// pins and the editor can still display it (1000 px wide ≈ 64 MB).
const MAX_HEIGHT: usize = 16_000;
const PANEL: [f32; 2] = [320.0, 176.0];

// ---------------------------------------------------------------------------
// Stitching
// ---------------------------------------------------------------------------

/// Width of one vertical strip of the comparison grid.
const STRIP: usize = 64;

/// Fingerprints of one frame on a grid: one hash per (row, vertical strip).
/// A grid (not whole rows) lets parts that never scroll, like a sidebar,
/// sticky header or cookie bar, be told apart from the content that moves.
struct Grid {
    strips: usize,
    hash: Vec<u64>,   // row-major: row * strips + strip
    blank: Vec<bool>, // one-colour cells match anything, so they prove nothing
}

impl Grid {
    fn new(frame: &[u8], w: usize, h: usize) -> Self {
        // Skip the edges: the right edge is usually a scrollbar whose thumb moves.
        let (lo, hi) = if w > 100 { (4, w - 24) } else { (0, w) };
        let strips = (hi - lo).div_ceil(STRIP).max(1);
        let mut hash = Vec::with_capacity(h * strips);
        let mut blank = Vec::with_capacity(h * strips);
        for y in 0..h {
            for s in 0..strips {
                let (a, b) = (lo + s * STRIP, (lo + (s + 1) * STRIP).min(hi));
                let cell = &frame[(y * w + a) * 4..(y * w + b) * 4];
                // One pixel (4 bytes) per step: hashing is a big part of each frame.
                let first = u32::from_ne_bytes([cell[0], cell[1], cell[2], cell[3]]);
                let mut x: u64 = 0xcbf2_9ce4_8422_2325;
                let mut same = true;
                for px in cell.chunks_exact(4) {
                    let v = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
                    same &= v == first;
                    x = (x ^ v as u64)
                        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        .rotate_left(29);
                }
                hash.push(x);
                blank.push(same);
            }
        }
        Self {
            strips,
            hash,
            blank,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Added(usize), // new rows appended
    Same,         // nothing moved
    Lost,         // couldn't find the overlap (scrolled too fast, or upwards)
    Full,         // hit MAX_HEIGHT
}

pub struct Stitcher {
    w: usize,
    h: usize,
    /// Content so far, without the fixed footer (if any).
    pub out: Vec<u8>,
    pub out_h: usize,
    last: Grid,
    /// Rows at the bottom that never scroll (cookie bar, input box, ...);
    /// decided on the first real scroll and added back once at the end.
    footer: Option<usize>,
    footer_px: Vec<u8>,
}

impl Stitcher {
    pub fn new(first: &[u8], w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            out: first.to_vec(),
            out_h: h,
            last: Grid::new(first, w, h),
            footer: None,
            footer_px: Vec::new(),
        }
    }

    /// How far the content moved up between the last kept frame and `cur`.
    /// `Some(0)` means nothing (or almost nothing) moved.
    fn find_shift(&self, cur: &Grid) -> Option<usize> {
        let (h, n, last) = (self.h, cur.strips, &self.last);
        // A cell that is identical at the same spot belongs to something fixed.
        let fixed: Vec<bool> = (0..h * n).map(|k| cur.hash[k] == last.hash[k]).collect();
        let informative = (0..h * n).filter(|&k| !cur.blank[k]).count();
        let changed = (0..h * n).filter(|&k| !cur.blank[k] && !fixed[k]).count();
        // Only a blinking caret or a small animation changed: not a scroll.
        if changed * 50 <= informative.max(1) {
            return Some(0);
        }

        let min_overlap = (h / 8).clamp(4, h.saturating_sub(1).max(1));
        // usable[i]: cells of `cur` in rows 0..i that can take part in a comparison.
        // It bounds how many cells a shift can still consider, so a wrong shift is
        // dropped after a few rows instead of being compared to the end (exact: it
        // only drops shifts that could no longer pass or beat the best).
        let mut usable = vec![0usize; h + 1];
        for i in 0..h {
            let row = (0..n)
                .filter(|&s| !fixed[i * n + s] && !cur.blank[i * n + s])
                .count();
            usable[i + 1] = usable[i] + row;
        }
        // Each vertical strip votes on its own: a part that moves at another speed
        // (VS Code's minimap, a sidebar scrolled separately) then only loses its own
        // vote instead of sinking the whole frame. A shift needs the strips that
        // agree with it (≥ 85 % of their cells match) to hold ≥ 60 % of the
        // compared cells. Its score is the number of matching cells in those strips.
        let (mut cons, mut hits) = (vec![0usize; n], vec![0usize; n]);
        let mut best: Option<(usize, usize)> = None; // (shift, score)
        'shift: for dy in 1..=h.saturating_sub(min_overlap) {
            let rows = h - dy;
            cons.fill(0);
            hits.fill(0);
            let (mut considered, mut score) = (0usize, 0usize);
            for i in 0..rows {
                for s in 0..n {
                    let (c, l) = (i * n + s, (i + dy) * n + s);
                    if fixed[c] || fixed[l] || cur.blank[c] || last.blank[l] {
                        continue;
                    }
                    considered += 1;
                    cons[s] += 1;
                    if cur.hash[c] == last.hash[l] {
                        score += 1;
                        hits[s] += 1;
                    }
                }
                let rest = usable[rows] - usable[i + 1];
                let missed = considered - score;
                // A shift that passes misses at most 15 % of the agreeing 60 % and
                // all of the other 40 %: under half of what it compares. And the
                // compared cells can't grow past considered + rest.
                if missed * 100 > (considered + rest) * 50 {
                    continue 'shift;
                }
                if best.is_some_and(|(_, b)| score + rest <= b) {
                    continue 'shift;
                }
            }
            let (mut agree_cons, mut agree_hits) = (0, 0);
            for s in 0..n {
                if cons[s] > 0 && hits[s] * 100 >= cons[s] * 85 {
                    agree_cons += cons[s];
                    agree_hits += hits[s];
                }
            }
            if agree_hits >= 8
                && agree_cons * 100 >= considered * 60
                && best.is_none_or(|(_, b)| agree_hits > b)
            {
                best = Some((dy, agree_hits));
            }
        }
        best.map(|(dy, _)| dy)
    }

    /// Bottom rows that didn't change at all between the two frames.
    fn fixed_bottom_rows(&self, cur: &Grid) -> usize {
        let n = cur.strips;
        (0..self.h)
            .rev()
            .take_while(|&y| (0..n).all(|s| cur.hash[y * n + s] == self.last.hash[y * n + s]))
            .count()
            .min(self.h / 3)
    }

    pub fn push(&mut self, frame: &[u8]) -> Step {
        let cur = Grid::new(frame, self.w, self.h);
        let dy = match self.find_shift(&cur) {
            None => return Step::Lost,
            Some(0) => return Step::Same,
            Some(dy) => dy,
        };
        let row = self.w * 4;
        let footer = match self.footer {
            Some(f) => f,
            None => {
                // First real scroll: split off the fixed footer from what we have.
                let f = self.fixed_bottom_rows(&cur);
                self.out_h -= f;
                self.footer_px = self.out.split_off(self.out_h * row);
                self.footer = Some(f);
                f
            }
        };
        let dy = dy.min(self.h - footer);
        if self.out_h + dy + footer > MAX_HEIGHT {
            return Step::Full;
        }
        let bottom = self.h - footer;
        self.out
            .extend_from_slice(&frame[(bottom - dy) * row..bottom * row]);
        self.out_h += dy;
        self.last = cur;
        Step::Added(dy)
    }

    pub fn shot(&self) -> Shot {
        let mut rgba = self.out.clone();
        rgba.extend_from_slice(&self.footer_px);
        Shot {
            width: self.w as u32,
            height: (self.out_h + self.footer.unwrap_or(0)) as u32,
            rgba,
        }
    }
}

// ---------------------------------------------------------------------------
// Process entry & arguments
// ---------------------------------------------------------------------------

/// Everything the scroll process needs, passed on the command line.
pub struct Job {
    /// A point on the monitor, in xcap coordinates (its top-left).
    pub monitor: (i32, i32),
    /// Area to capture in monitor pixels: x0, y0, x1, y1.
    pub px: [u32; 4],
    /// The same area and the whole monitor in desktop points: x, y, w, h.
    pub area: [f32; 4],
    pub screen: [f32; 4],
}

fn join<T: ToString>(v: &[T]) -> String {
    v.iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn parse<T: std::str::FromStr, const N: usize>(s: &str) -> Option<[T; N]> {
    let v: Vec<T> = s
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    v.try_into().ok()
}

impl Job {
    pub fn spawn(&self) -> Result<()> {
        std::process::Command::new(std::env::current_exe()?)
            .arg("scroll")
            .arg(join(&[self.monitor.0, self.monitor.1]))
            .arg(join(&self.px))
            .arg(join(&self.area.map(|v| v.round())))
            .arg(join(&self.screen.map(|v| v.round())))
            .spawn()?;
        Ok(())
    }

    fn from_args(args: &[String]) -> Option<Self> {
        let m: [i32; 2] = parse(args.first()?)?;
        Some(Self {
            monitor: (m[0], m[1]),
            px: parse(args.get(1)?)?,
            area: parse(args.get(2)?)?,
            screen: parse(args.get(3)?)?,
        })
    }

    /// Put the control panel beside the area, so it isn't captured itself.
    fn panel_pos(&self) -> [f32; 2] {
        let [ax, ay, aw, ah] = self.area;
        let [sx, sy, sw, sh] = self.screen;
        let [pw, ph] = PANEL;
        let gap = 12.0;
        if ax + aw + gap + pw <= sx + sw {
            [ax + aw + gap, ay]
        } else if ax - gap - pw >= sx {
            [ax - gap - pw, ay]
        } else if ay + ah + gap + ph <= sy + sh {
            [ax, ay + ah + gap]
        } else if ay - gap - ph >= sy {
            [ax, ay - gap - ph]
        } else {
            [sx + sw - pw - 8.0, sy + 8.0] // no room: it may show up in the capture
        }
    }
}

#[derive(Clone, Copy)]
enum Finish {
    Copy,
    Save,
    Pin,
}

pub fn run(args: &[String]) -> Result<()> {
    let job = Job::from_args(args).ok_or_else(|| anyhow!("bad scroll arguments"))?;
    let result: Arc<Mutex<Option<(Finish, Shot)>>> = Arc::new(Mutex::new(None));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pixtack – scrolling capture")
            .with_icon(crate::icon::window_icon())
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false) // no taskbar button
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_inner_size(PANEL)
            .with_position(job.panel_pos()),
        ..Default::default()
    };
    // The pin goes where the area is, in desktop units (pixels on Windows).
    let pin_at = if cfg!(target_os = "macos") {
        (job.area[0].round() as i32, job.area[1].round() as i32)
    } else {
        (
            job.monitor.0 + job.px[0] as i32,
            job.monitor.1 + job.px[1] as i32,
        )
    };
    let app_result = result.clone();
    eframe::run_native(
        "pixtack-scroll",
        options,
        Box::new(move |cc| {
            if let Some(hwnd) = crate::win::Hwnd::of(cc) {
                hwnd.round_corners();
            }
            Ok(Box::new(ScrollApp::new(
                job,
                cc.egui_ctx.clone(),
                app_result,
            )))
        }),
    )
    .map_err(|e| anyhow!("window error: {e}"))?;

    let finished = result.lock().unwrap().take();
    let settings = crate::settings::Settings::load();
    if let Some((how, shot)) = finished {
        match how {
            Finish::Copy => output::copy_to_clipboard(&shot)?,
            Finish::Save => output::save(&shot, &settings)?,
            Finish::Pin => output::spawn_pin(&shot, Some(pin_at))?,
        }
        crate::history::record(&shot, &settings);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Control panel
// ---------------------------------------------------------------------------

/// Capture and stitching, run on a worker thread so frames come as fast as the
/// screen can be grabbed, not at the panel's repaint pace.
struct Capture {
    stitcher: Option<Stitcher>,
    status: String,
    warn: bool,
    frames: usize,
}

/// Shortest time between two grabs, so a still page doesn't keep a core busy.
const MIN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);

impl Capture {
    /// Stitch one grabbed frame (`None`: the grab failed).
    fn tick(&mut self, grabbed: Option<(Vec<u8>, usize, usize)>) {
        let Some((frame, w, h)) = grabbed else {
            self.status = "Couldn't capture the screen".into();
            self.warn = true;
            return;
        };
        // Debugging aid: PIXTACK_SCROLL_DEBUG=<folder> saves every frame and the verdict.
        let debug = std::env::var_os("PIXTACK_SCROLL_DEBUG").map(std::path::PathBuf::from);
        if let Some(dir) = &debug {
            self.frames += 1;
            let shot = Shot {
                width: w as u32,
                height: h as u32,
                rgba: frame.clone(),
            };
            let _ = output::save_png(&shot, &dir.join(format!("frame_{:03}.png", self.frames)));
        }
        let step = self.stitcher.as_mut().map(|st| st.push(&frame));
        if let Some(dir) = &debug {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("log.txt"))
            {
                let _ = writeln!(f, "frame {:03}: {:?}", self.frames, step);
            }
            if let (Some(st), true) = (&self.stitcher, self.frames.is_multiple_of(10)) {
                let _ = output::save_png(&st.shot(), &dir.join("result.png"));
            }
        }
        match step {
            None => {
                self.stitcher = Some(Stitcher::new(&frame, w, h));
                self.status = "Scroll down…".into();
            }
            Some(step) => match step {
                Step::Added(_) | Step::Same => {
                    self.status = "Keep scrolling, or press Copy".into();
                    self.warn = false;
                }
                Step::Lost => {
                    self.status = "Too fast. Scroll back up a little".into();
                    self.warn = true;
                }
                Step::Full => {
                    self.status = "Maximum height reached".into();
                    self.warn = true;
                }
            },
        }
    }
}

/// Capture the monitor and cut out the job's area.
fn grab(job: &Job, monitor: &xcap::Monitor) -> Option<(Vec<u8>, usize, usize)> {
    let img = monitor.capture_image().ok()?;
    let (iw, ih) = (img.width(), img.height());
    let raw = img.into_raw();
    let [x0, y0, x1, y1] = job.px;
    if x1 > iw || y1 > ih || x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in y0 as usize..y1 as usize {
        let start = (y * iw as usize + x0 as usize) * 4;
        out.extend_from_slice(&raw[start..start + w * 4]);
    }
    Some((out, w, h))
}

/// Grab and stitch until `stop`; the panel reads `cap` to show progress.
fn worker(job: Job, cap: Arc<Mutex<Capture>>, stop: Arc<AtomicBool>, ctx: egui::Context) {
    // Give the editor overlay time to disappear.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let monitor = xcap::Monitor::from_point(job.monitor.0, job.monitor.1).ok();
    // Windows: copy just the area (fast); elsewhere, or if that fails, the monitor.
    #[cfg(windows)]
    let area = monitor.as_ref().and_then(|m| {
        let [x0, y0, x1, y1] = job.px.map(|v| v as i32);
        let (mx, my) = (m.x().ok()?, m.y().ok()?);
        crate::win::ScreenArea::new([mx + x0, my + y0, x1 - x0, y1 - y0])
    });
    let (w, h) = (
        job.px[2].saturating_sub(job.px[0]) as usize,
        job.px[3].saturating_sub(job.px[1]) as usize,
    );
    while !stop.load(Ordering::Relaxed) {
        let started = std::time::Instant::now();
        #[cfg(windows)]
        let fast = area.as_ref().and_then(|a| a.grab()).map(|f| (f, w, h));
        #[cfg(not(windows))]
        let fast = None;
        let grabbed = fast.or_else(|| monitor.as_ref().and_then(|m| grab(&job, m)));
        cap.lock().unwrap().tick(grabbed);
        ctx.request_repaint();
        if let Some(rest) = MIN_INTERVAL.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

struct ScrollApp {
    cap: Arc<Mutex<Capture>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    result: Arc<Mutex<Option<(Finish, Shot)>>>,
}

impl ScrollApp {
    fn new(job: Job, ctx: egui::Context, result: Arc<Mutex<Option<(Finish, Shot)>>>) -> Self {
        let cap = Arc::new(Mutex::new(Capture {
            stitcher: None,
            status: "Starting…".into(),
            warn: false,
            frames: 0,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (cap, stop) = (cap.clone(), stop.clone());
            std::thread::spawn(move || worker(job, cap, stop, ctx))
        };
        Self {
            cap,
            stop,
            worker: Some(worker),
            result,
        }
    }

    fn finish(&mut self, ctx: &egui::Context, how: Option<Finish>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        if let (Some(how), Some(st)) = (how, &self.cap.lock().unwrap().stitcher) {
            *self.result.lock().unwrap() = Some((how, st.shot()));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for ScrollApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        // A snapshot of the worker's progress for this frame.
        let (size, status, warn) = {
            let cap = self.cap.lock().unwrap();
            let size = cap.stitcher.as_ref().map(|s| (s.w, s.out_h));
            (size, cap.status.clone(), cap.warn)
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(60));

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return self.finish(ctx, None);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            return self.finish(ctx, Some(Finish::Copy));
        }

        let p = Palette::new(ctx.style().visuals.dark_mode);
        let mut choice: Option<Option<Finish>> = None;
        let frame = egui::Frame::none()
            .fill(p.card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .inner_margin(Margin::symmetric(16.0, 14.0));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            crate::settings_window::style(ui, &p);
            // Drag the panel by its background.
            let bg = ui.interact(ui.max_rect(), ui.id().with("drag"), egui::Sense::drag());
            if bg.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            // Title row: a pulsing "recording" dot, the title, a close button.
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), egui::Sense::hover());
                let pulse = 0.55 + 0.45 * (now * 3.0).sin().abs() as f32;
                ui.painter()
                    .circle_filled(dot.center(), 4.0, p.red.gamma_multiply(pulse));
                ui.label(
                    RichText::new("Scrolling capture")
                        .size(13.0)
                        .strong()
                        .color(p.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if close_button(ui, &p).on_hover_text("Cancel (Esc)").clicked() {
                        choice = Some(None);
                    }
                });
            });
            ui.add_space(8.0);

            // The size so far, large.
            let (w, h) = size.unwrap_or((0, 0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let size = if h == 0 {
                    "—".into()
                } else {
                    format!("{w} × {h}")
                };
                ui.label(RichText::new(size).size(22.0).strong().color(p.text));
                if h > 0 {
                    ui.label(RichText::new("px").size(13.0).color(p.sub));
                }
            });
            ui.add_space(2.0);
            let orange = if ui.visuals().dark_mode {
                Color32::from_rgb(255, 159, 10)
            } else {
                Color32::from_rgb(230, 120, 0)
            };
            let color = if warn { orange } else { p.sub };
            ui.label(RichText::new(&status).size(12.0).color(color));
            ui.add_space(8.0);

            // How close to the tallest image we build.
            let (bar, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 4.0), egui::Sense::hover());
            ui.painter().rect_filled(bar, 2.0, p.track);
            let frac = (h as f32 / MAX_HEIGHT as f32).clamp(0.0, 1.0);
            if frac > 0.0 {
                let mut done = bar;
                done.set_width((bar.width() * frac).max(4.0));
                let fill = if warn { orange } else { p.accent };
                ui.painter().rect_filled(done, 2.0, fill);
            }
            ui.add_space(12.0);

            // Pill buttons, Copy (the default, Enter) in blue.
            let ready = size.is_some();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let bw = (ui.available_width() - 16.0) / 3.0;
                if pill(ui, &p, "Pin", false, bw, ready).clicked() {
                    choice = Some(Some(Finish::Pin));
                }
                if pill(ui, &p, "Save", false, bw, ready).clicked() {
                    choice = Some(Some(Finish::Save));
                }
                if pill(ui, &p, "Copy", true, bw, ready)
                    .on_hover_text("Enter")
                    .clicked()
                {
                    choice = Some(Some(Finish::Copy));
                }
            });
        });
        if let Some(how) = choice {
            self.finish(ctx, how);
        }
    }
}

/// A capsule button: blue for the main action, gray otherwise.
fn pill(
    ui: &mut egui::Ui,
    p: &Palette,
    text: &str,
    primary: bool,
    width: f32,
    enabled: bool,
) -> egui::Response {
    let (fill, color) = if primary {
        (p.accent, Color32::WHITE)
    } else {
        (p.key, p.accent)
    };
    let button = egui::Button::new(RichText::new(text).size(13.5).strong().color(color))
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(16.0)
        .min_size(vec2(width, 32.0));
    ui.add_enabled(enabled, button)
}

/// A round gray ✕, like iOS's close button.
fn close_button(ui: &mut egui::Ui, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
    let fill = if resp.hovered() { p.track } else { p.key };
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 11.0, fill);
    let d = 3.5;
    let c = rect.center();
    let stroke = Stroke::new(1.6_f32, p.sub);
    painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
    painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tall "page" with varied content, and a window of it scrolled to `top`.
    fn page(w: usize, h: usize) -> Vec<u8> {
        let mut seed: u32 = 12345;
        let mut v = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let b = (seed >> 24) as u8;
            v.extend_from_slice(&[b, b.wrapping_mul(3), b ^ 0x5a, 255]);
        }
        v
    }

    fn view(page: &[u8], w: usize, top: usize, h: usize) -> Vec<u8> {
        page[top * w * 4..(top + h) * w * 4].to_vec()
    }

    #[test]
    fn stitches_uneven_scrolls_back_into_the_page() {
        let (w, h, tall) = (300, 200, 1200);
        let src = page(w, tall);
        let mut st = Stitcher::new(&view(&src, w, 0, h), w, h);
        let mut top = 0;
        for step in [0, 7, 60, 150, 1, 170, 90] {
            top += step;
            let got = st.push(&view(&src, w, top, h));
            let want = if step == 0 {
                Step::Same
            } else {
                Step::Added(step)
            };
            assert_eq!(got, want, "scrolled by {step}");
        }
        let shot = st.shot();
        assert_eq!(shot.height as usize, top + h);
        assert!(shot.rgba == src[..(top + h) * w * 4], "pixels differ");
    }

    /// Like VS Code: the right part (a minimap) scrolls at a third of the speed.
    #[test]
    fn a_column_moving_at_its_own_speed_is_ignored() {
        let (w, h, tall) = (640, 300, 1500);
        let (src, map) = (
            page(w, tall),
            page(w, tall).into_iter().rev().collect::<Vec<_>>(),
        );
        let frame = |top: usize| {
            let mut f = view(&src, w, top, h);
            let mtop = top / 3;
            for y in 0..h {
                let (a, b) = ((y * w + 520) * 4, (y * w + w) * 4);
                let m = ((y + mtop) * w + 520) * 4;
                f[a..b].copy_from_slice(&map[m..m + (b - a)]);
            }
            f
        };
        let mut st = Stitcher::new(&frame(0), w, h);
        let mut top = 0;
        for step in [12, 45, 90, 30, 150] {
            top += step;
            assert_eq!(
                st.push(&frame(top)),
                Step::Added(step),
                "scrolled by {step}"
            );
        }
    }

    #[test]
    fn a_jump_past_the_overlap_is_lost() {
        let (w, h) = (300, 200);
        let src = page(w, 800);
        let mut st = Stitcher::new(&view(&src, w, 0, h), w, h);
        assert_eq!(st.push(&view(&src, w, 195, h)), Step::Lost);
    }
}
