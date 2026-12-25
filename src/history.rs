//! Capture history: the last few captures, kept as PNGs on this PC, and the
//! "Recent captures" window to copy, pin, edit or save one again.
//!
//! Each capture is `<id>-<w>x<h>.png` plus a small `<id>-<w>x<h>.thumb.png` for the
//! window, in `%LOCALAPPDATA%\Pixtack\history`. `id` is the time in milliseconds,
//! so the names sort by age and the window needs no index file.

use crate::output::{self, Shot};
use crate::settings::Settings;
use crate::settings_window::{style, Palette};
use anyhow::{anyhow, Result};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Layout, Margin, Rect, RichText, Sense, Stroke,
};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const TITLE: &str = "Pixtack – Recent captures";

/// A card's content width, and its width with the frame (margin 8 + border 1).
const CARD_INNER: f32 = 200.0;
const CARD_OUTER: f32 = CARD_INNER + 18.0;

/// Longest side of a thumbnail, in pixels.
const THUMB: u32 = 320;

/// `%LOCALAPPDATA%\Pixtack\history`: screenshots are big, so not in the roaming
/// `%APPDATA%`. Elsewhere, next to the settings.
pub fn dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(local) => PathBuf::from(local).join("Pixtack").join("history"),
        None => crate::settings::config_dir().join("history"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// When it was taken, in milliseconds since 1970.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub image: PathBuf,
    pub thumb: PathBuf,
}

impl Entry {
    fn at(dir: &Path, id: u64, width: u32, height: u32) -> Self {
        let stem = format!("{id}-{width}x{height}");
        Entry {
            id,
            width,
            height,
            image: dir.join(format!("{stem}.png")),
            thumb: dir.join(format!("{stem}.thumb.png")),
        }
    }

    /// `"<id>-<w>x<h>"` back into its parts.
    fn parse(dir: &Path, stem: &str) -> Option<Self> {
        let (id, size) = stem.split_once('-')?;
        let (w, h) = size.split_once('x')?;
        Some(Entry::at(
            dir,
            id.parse().ok()?,
            w.parse().ok()?,
            h.parse().ok()?,
        ))
    }

    pub fn load(&self) -> Result<Shot> {
        output::load_png(&self.image)
    }

    /// Delete it (and its thumbnail).
    pub fn remove(&self) {
        let _ = std::fs::remove_file(&self.image);
        let _ = std::fs::remove_file(&self.thumb);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The captures in `dir`, newest first.
pub fn list_in(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<Entry> = read
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".png")?;
            if stem.ends_with(".thumb") {
                return None;
            }
            Entry::parse(dir, stem)
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.id));
    v
}

/// Keep only the newest `limit` captures in `dir`.
pub fn prune_in(dir: &Path, limit: usize) {
    for old in list_in(dir).into_iter().skip(limit) {
        old.remove();
    }
}

/// Delete every capture in `dir`.
pub fn clear_in(dir: &Path) {
    prune_in(dir, 0);
}

/// The top of `shot` (at most 4:3 landscape-tall, so a long scrolling capture
/// shows its start instead of a thin strip), at most `THUMB` pixels a side.
fn thumbnail(shot: &Shot) -> Option<image::RgbaImage> {
    let img = image::RgbaImage::from_raw(shot.width, shot.height, shot.rgba.clone())?;
    let h = shot.height.min((shot.width * 3 / 4).max(1)).max(1);
    let top = image::imageops::crop_imm(&img, 0, 0, shot.width, h).to_image();
    let scale = (THUMB as f32 / shot.width.max(h) as f32).min(1.0);
    let (tw, th) = (
        ((shot.width as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
    );
    Some(image::imageops::thumbnail(&top, tw, th))
}

/// Write `shot` (and its thumbnail) into `dir`, then keep the newest `limit`.
pub fn add_in(dir: &Path, shot: &Shot, limit: usize) -> Result<Entry> {
    std::fs::create_dir_all(dir)?;
    // Two captures in the same millisecond still get their own names.
    let mut id = now_ms();
    let newest = list_in(dir).first().map_or(0, |e| e.id);
    if id <= newest {
        id = newest + 1;
    }
    let entry = Entry::at(dir, id, shot.width, shot.height);
    // Written under another name first, so the window never lists half a file.
    let write = |path: &Path, shot: &Shot| -> Result<()> {
        let tmp = path.with_extension("tmp");
        output::save_png(shot, &tmp)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    };
    if let Some(t) = thumbnail(shot) {
        let (width, height) = t.dimensions();
        let small = Shot {
            width,
            height,
            rgba: t.into_raw(),
        };
        write(&entry.thumb, &small)?;
    }
    write(&entry.image, shot)?;
    prune_in(dir, limit);
    Ok(entry)
}

/// Keep a finished capture, if the settings say so. Errors are only logged:
/// history must never get in the way of the capture itself.
pub fn record(shot: &Shot, settings: &Settings) {
    if !settings.keep_history {
        return;
    }
    if let Err(e) = add_in(&dir(), shot, settings.history_limit as usize) {
        crate::log::error!("could not add the capture to the history: {e:#}");
    }
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
fn age(id: u64, now: u64) -> String {
    let s = now.saturating_sub(id) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(crate::icon::window_icon())
            .with_inner_size([720.0, 540.0])
            .with_min_inner_size([460.0, 360.0])
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "pixtack-history",
        options,
        Box::new(|cc| {
            let hwnd = crate::win::Hwnd::of(cc);
            Ok(Box::new(HistoryWindow::new(dir(), Settings::load(), hwnd)))
        }),
    )
    .map_err(|e| anyhow!("window error: {e}"))
}

struct Card {
    entry: Entry,
    /// Loaded on first show; `None` inside = the thumbnail couldn't be read.
    tex: Option<Option<egui::TextureHandle>>,
}

/// What a card asked for this frame.
enum Do {
    Copy,
    Pin,
    Edit,
    Save,
    Delete,
}

struct HistoryWindow {
    dir: PathBuf,
    settings: Settings,
    hwnd: Option<crate::win::Hwnd>,
    cards: Vec<Card>,
    /// When the folder was last read (seconds, egui time): new captures show up.
    listed_at: f64,
    /// "Clear all" was clicked once; a second click within this time clears.
    confirm_clear_until: f64,
    notice: Option<(String, f64)>,
}

impl HistoryWindow {
    fn new(dir: PathBuf, settings: Settings, hwnd: Option<crate::win::Hwnd>) -> Self {
        let mut w = Self {
            dir,
            settings,
            hwnd,
            cards: Vec::new(),
            listed_at: 0.0,
            confirm_clear_until: 0.0,
            notice: None,
        };
        w.relist();
        w
    }

    /// Read the folder again, keeping the thumbnails already loaded.
    fn relist(&mut self) {
        let mut old = std::mem::take(&mut self.cards);
        self.cards = list_in(&self.dir)
            .into_iter()
            .map(|entry| {
                let tex = old
                    .iter_mut()
                    .find(|c| c.entry == entry)
                    .and_then(|c| c.tex.take());
                Card { entry, tex }
            })
            .collect();
    }

    fn say(&mut self, ctx: &egui::Context, text: &str) {
        let now = ctx.input(|i| i.time);
        self.notice = Some((text.to_owned(), now + 1.6));
    }

    fn texture(ctx: &egui::Context, card: &mut Card) -> Option<egui::TextureHandle> {
        card.tex
            .get_or_insert_with(|| {
                let shot = output::load_png(&card.entry.thumb).ok()?;
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [shot.width as usize, shot.height as usize],
                    &shot.rgba,
                );
                let name = format!("thumb-{}", card.entry.id);
                Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
            })
            .clone()
    }

    fn act(&mut self, ctx: &egui::Context, i: usize, what: Do) {
        let entry = self.cards[i].entry.clone();
        if let Do::Delete = what {
            entry.remove();
            self.cards.remove(i);
            return;
        }
        let shot = match entry.load() {
            Ok(s) => s,
            Err(e) => {
                crate::log::alert(&format!("Pixtack couldn't open that capture:\n\n{e:#}"));
                return;
            }
        };
        let result = match what {
            Do::Copy => {
                output::copy_in_background(shot);
                self.say(ctx, "Copied");
                Ok(())
            }
            Do::Pin => output::spawn_pin(&shot, None),
            Do::Edit => {
                // The editor opens over the screen with the image where this window is.
                let [x, y, _, _] = self.hwnd.and_then(|h| h.rect()).unwrap_or([100, 100, 0, 0]);
                output::spawn_edit(&shot, x + 24, y + 48)
            }
            Do::Save => output::save_dialog(&shot, &self.settings, self.hwnd),
            Do::Delete => unreachable!(),
        };
        if let Err(e) = result {
            crate::log::alert(&format!("Pixtack couldn't do that:\n\n{e:#}"));
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        // Pick up captures taken while the window is open.
        if now - self.listed_at > 1.0 {
            self.listed_at = now;
            self.relist();
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let p = Palette::new(ctx.style().visuals.dark_mode);

        egui::TopBottomPanel::bottom("buttons")
            .frame(
                egui::Frame::none()
                    .fill(p.bar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(20.0, 10.0)),
            )
            .show(ctx, |ui| {
                style(ui, &p);
                ui.horizontal(|ui| {
                    if ui.button("Open folder").clicked() {
                        let _ = std::fs::create_dir_all(&self.dir);
                        #[cfg(windows)]
                        let _ = std::process::Command::new("explorer")
                            .arg(&self.dir)
                            .spawn();
                    }
                    let confirming = now < self.confirm_clear_until;
                    let clear = if confirming {
                        egui::Button::new(RichText::new("Click again to delete all").color(p.red))
                    } else {
                        egui::Button::new("Clear all")
                    };
                    if ui.add_enabled(!self.cards.is_empty(), clear).clicked() {
                        if confirming {
                            clear_in(&self.dir);
                            self.cards.clear();
                            self.confirm_clear_until = 0.0;
                        } else {
                            self.confirm_clear_until = now + 3.0;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = format!(
                            "{} of the last {}",
                            self.cards.len(),
                            self.settings.history_limit
                        );
                        ui.label(RichText::new(text).color(p.sub));
                    });
                });
            });

        let mut todo: Option<(usize, Do)> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg))
            .show(ctx, |ui| {
                style(ui, &p);
                if self.cards.is_empty() {
                    ui.centered_and_justified(|ui| {
                        let text = if self.settings.keep_history {
                            "No captures yet.\nThe ones you take from now on show up here."
                        } else {
                            "History is off.\nTurn on \"Keep recent captures\" in Settings."
                        };
                        ui.label(RichText::new(text).size(14.0).color(p.sub));
                    });
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::none()
                            .inner_margin(Margin::same(16.0))
                            .show(ui, |ui| {
                                // Rows of as many cards as fit the width.
                                let gap = 12.0;
                                ui.spacing_mut().item_spacing = vec2(gap, gap);
                                let cols = ((ui.available_width() + gap) / (CARD_OUTER + gap))
                                    .floor()
                                    .max(1.0) as usize;
                                let now_ms = now_ms();
                                for row in (0..self.cards.len()).collect::<Vec<_>>().chunks(cols) {
                                    ui.horizontal(|ui| {
                                        for &i in row {
                                            if let Some(what) = self.card(ui, &p, i, now_ms) {
                                                todo = Some((i, what));
                                            }
                                        }
                                    });
                                }
                            });
                    });
            });
        if let Some((i, what)) = todo {
            self.act(ctx, i, what);
        }

        // A short message ("Copied") at the bottom.
        if let Some((text, until)) = self.notice.clone() {
            if now < until {
                egui::Area::new(egui::Id::new("notice"))
                    .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -64.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_black_alpha(200))
                            .rounding(14.0)
                            .inner_margin(Margin::symmetric(14.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(text).color(Color32::WHITE).strong());
                            });
                    });
            } else {
                self.notice = None;
            }
        }
    }

    /// One capture: its thumbnail (click = copy), when it was taken, and buttons.
    fn card(&mut self, ui: &mut egui::Ui, p: &Palette, i: usize, now_ms: u64) -> Option<Do> {
        const W: f32 = CARD_INNER;
        const H: f32 = 140.0;
        let mut what = None;
        let ctx = ui.ctx().clone();
        let tex = Self::texture(&ctx, &mut self.cards[i]);
        let entry = &self.cards[i].entry;
        egui::Frame::none()
            .fill(p.card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .rounding(10.0)
            .inner_margin(Margin::same(8.0))
            .show(ui, |ui| {
                ui.set_width(W);
                ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
                ui.vertical(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
                    let painter = ui.painter();
                    painter.rect_filled(rect, 6.0, p.key);
                    match tex {
                        Some(t) => {
                            let size = t.size_vec2();
                            let scale = (W / size.x).min(H / size.y).min(1.0);
                            let r = Rect::from_center_size(rect.center(), size * scale);
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            painter.image(t.id(), r, uv, Color32::WHITE);
                        }
                        None => {
                            painter.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                "No preview",
                                egui::FontId::proportional(12.0),
                                p.sub,
                            );
                        }
                    }
                    if resp.hovered() {
                        painter.rect_stroke(rect, 6.0, Stroke::new(2.0_f32, p.accent));
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.on_hover_text("Click to copy").clicked() {
                        what = Some(Do::Copy);
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(age(entry.id, now_ms))
                                .size(12.0)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!("{} × {}", entry.width, entry.height))
                                .size(11.5)
                                .color(p.sub),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().button_padding = vec2(7.0, 2.0);
                        ui.spacing_mut().interact_size.y = 22.0;
                        let small = |t: &str| egui::Button::new(RichText::new(t).size(12.0));
                        if ui.add(small("Pin")).clicked() {
                            what = Some(Do::Pin);
                        }
                        if ui.add(small("Edit")).clicked() {
                            what = Some(Do::Edit);
                        }
                        if ui.add(small("Save…")).clicked() {
                            what = Some(Do::Save);
                        }
                        let del =
                            egui::Button::new(RichText::new("Delete").size(12.0).color(p.red));
                        if ui.add(del).clicked() {
                            what = Some(Do::Delete);
                        }
                    });
                });
            });
        what
    }
}

impl eframe::App for HistoryWindow {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(w: u32, h: u32, v: u8) -> Shot {
        Shot {
            width: w,
            height: h,
            rgba: vec![v; (w * h * 4) as usize],
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pixtack-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn keeps_the_newest_captures_up_to_the_limit() {
        let dir = temp_dir("history-limit");
        for k in 0..5 {
            add_in(&dir, &shot(40, 30, k * 10), 3).unwrap();
        }
        let list = list_in(&dir);
        assert_eq!(list.len(), 3);
        assert!(list.windows(2).all(|w| w[0].id > w[1].id), "newest first");
        // The newest is the last one written, pixels intact.
        let newest = list[0].load().unwrap();
        assert_eq!((newest.width, newest.height), (40, 30));
        assert_eq!(newest.rgba[0], 40);
        // Pruned captures take their thumbnails with them.
        let files = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(files, 6, "3 images + 3 thumbnails");
        clear_in(&dir);
        assert!(list_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tall_capture_gets_a_thumbnail_of_its_top() {
        let t = thumbnail(&shot(1000, 16_000, 255)).unwrap();
        assert_eq!(t.dimensions(), (320, 240));
        let t = thumbnail(&shot(100, 50, 255)).unwrap();
        assert_eq!(t.dimensions(), (100, 50), "small ones aren't enlarged");
    }

    #[test]
    fn other_files_in_the_folder_are_ignored() {
        let dir = temp_dir("history-other");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join("123-4x4.tmp"), "x").unwrap();
        std::fs::write(dir.join("abc-4x4.png"), "x").unwrap();
        add_in(&dir, &shot(4, 4, 1), 50).unwrap();
        assert_eq!(list_in(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ages_read_like_a_person_would_say_them() {
        let now = 10_000_000_000;
        assert_eq!(age(now - 5_000, now), "just now");
        assert_eq!(age(now - 5 * 60_000, now), "5 min ago");
        assert_eq!(age(now - 3 * 3_600_000, now), "3 h ago");
        assert_eq!(age(now - 30 * 3_600_000, now), "yesterday");
        assert_eq!(age(now - 4 * 86_400_000, now), "4 days ago");
    }

    #[test]
    fn the_window_lists_and_deletes() {
        let dir = temp_dir("history-window");
        add_in(&dir, &shot(8, 8, 1), 50).unwrap();
        add_in(&dir, &shot(8, 8, 2), 50).unwrap();
        let mut w = HistoryWindow::new(dir.clone(), Settings::default(), None);
        assert_eq!(w.cards.len(), 2);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(720.0, 540.0))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| w.frame(ctx));
        assert!(
            w.cards.iter().all(|c| matches!(c.tex, Some(Some(_)))),
            "thumbnails load"
        );
        w.act(&ctx, 0, Do::Delete);
        assert_eq!(list_in(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
