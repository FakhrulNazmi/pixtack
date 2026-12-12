//! Scrolling capture: the user scrolls a window by hand while we keep
//! grabbing the selected area and stitch the new rows onto a tall image.
//!
//! Runs as its own process (`pixtack scroll …`), started by the editor after its
//! overlay has closed, so nothing of ours covers the content being captured.

use crate::output::{self, Shot};
use anyhow::{anyhow, Result};
use eframe::egui::{self, vec2, Color32, RichText};
use std::sync::{Arc, Mutex};

/// Tallest image we build. Kept under 16384, a common GPU texture size limit, so
/// pins and the editor can still display it (1000 px wide ≈ 64 MB).
const MAX_HEIGHT: usize = 16_000;
const PANEL: [f32; 2] = [290.0, 150.0];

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
                let mut x: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a
                for &byte in cell {
                    x ^= byte as u64;
                    x = x.wrapping_mul(0x0100_0000_01b3);
                }
                hash.push(x);
                blank.push(cell.chunks_exact(4).all(|p| p == &cell[..4]));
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
        let mut best: Option<(usize, usize)> = None; // (shift, score)
        for dy in 1..=h.saturating_sub(min_overlap) {
            let (mut considered, mut score) = (0usize, 0usize);
            for i in 0..h - dy {
                for s in 0..n {
                    let (c, l) = (i * n + s, (i + dy) * n + s);
                    if fixed[c] || fixed[l] || cur.blank[c] || last.blank[l] {
                        continue;
                    }
                    considered += 1;
                    if cur.hash[c] == last.hash[l] {
                        score += 1;
                    }
                }
            }
            // Need strong agreement (≥ 85 % of the moving, informative cells).
            if considered >= 8
                && score * 100 >= considered * 85
                && best.is_none_or(|(_, s)| score > s)
            {
                best = Some((dy, score));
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
        Box::new(move |_cc| Ok(Box::new(ScrollApp::new(job, app_result)))),
    )
    .map_err(|e| anyhow!("window error: {e}"))?;

    let finished = result.lock().unwrap().take();
    match finished {
        Some((Finish::Copy, shot)) => output::copy_to_clipboard(&shot)?,
        Some((Finish::Save, shot)) => output::save(&shot, &crate::settings::Settings::load())?,
        Some((Finish::Pin, shot)) => output::spawn_pin(&shot, Some(pin_at))?,
        None => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Control panel
// ---------------------------------------------------------------------------

struct ScrollApp {
    job: Job,
    stitcher: Option<Stitcher>,
    status: String,
    warn: bool,
    next_grab: f64,
    frames: usize,
    result: Arc<Mutex<Option<(Finish, Shot)>>>,
}

impl ScrollApp {
    fn new(job: Job, result: Arc<Mutex<Option<(Finish, Shot)>>>) -> Self {
        Self {
            job,
            stitcher: None,
            status: "Starting…".into(),
            warn: false,
            next_grab: 0.3, // give the editor overlay time to disappear
            frames: 0,
            result,
        }
    }

    /// Capture the monitor and cut out our area.
    fn grab(&self) -> Option<(Vec<u8>, usize, usize)> {
        let monitor = xcap::Monitor::from_point(self.job.monitor.0, self.job.monitor.1).ok()?;
        let img = monitor.capture_image().ok()?;
        let (iw, ih) = (img.width(), img.height());
        let raw = img.into_raw();
        let [x0, y0, x1, y1] = self.job.px;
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

    fn tick(&mut self) {
        let Some((frame, w, h)) = self.grab() else {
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
                self.status = "Scroll down slowly…".into();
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

    fn finish(&mut self, ctx: &egui::Context, how: Option<Finish>) {
        if let (Some(how), Some(st)) = (how, &self.stitcher) {
            *self.result.lock().unwrap() = Some((how, st.shot()));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for ScrollApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        if now >= self.next_grab {
            self.tick();
            self.next_grab = now + 0.12;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(60));

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return self.finish(ctx, None);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            return self.finish(ctx, Some(Finish::Copy));
        }

        let mut choice: Option<Option<Finish>> = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            // Drag the panel by its background.
            let bg = ui.interact(ui.max_rect(), ui.id().with("drag"), egui::Sense::drag());
            if bg.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            ui.label(RichText::new("Scrolling capture").strong());
            let size = self
                .stitcher
                .as_ref()
                .map(|s| format!("{} × {} px", s.w, s.out_h))
                .unwrap_or_else(|| "—".into());
            ui.label(size);
            let color = if self.warn {
                Color32::from_rgb(230, 120, 40)
            } else {
                ui.visuals().weak_text_color()
            };
            ui.label(RichText::new(&self.status).color(color));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                if ui.button("Copy").on_hover_text("Enter").clicked() {
                    choice = Some(Some(Finish::Copy));
                }
                if ui.button("Save").clicked() {
                    choice = Some(Some(Finish::Save));
                }
                if ui.button("Pin").clicked() {
                    choice = Some(Some(Finish::Pin));
                }
                if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    choice = Some(None);
                }
            });
        });
        if let Some(how) = choice {
            self.finish(ctx, how);
        }
    }
}
