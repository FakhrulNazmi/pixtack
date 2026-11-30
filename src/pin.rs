//! A pin: a borderless, always-on-top window showing one image.
//! Drag to move, scroll to zoom, right-click for a menu (Edit reopens the editor),
//! Ctrl+E to edit, Ctrl+T to copy its text (OCR), Esc / double-click to close.

use crate::output::{self, Shot, PIN_PREFIX};
use crate::raster;
use anyhow::{anyhow, Result};
use eframe::egui::{self, pos2, vec2, Color32, Key, Rect, Stroke, TextureHandle, TextureOptions};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

/// `at`: the pin's top-left on the desktop (pixels on Windows, points on macOS).
pub fn run_from_file(path: &str, at: Option<(i32, i32)>) -> Result<()> {
    let path = Path::new(path);
    let shot = output::load_png(path)?;

    // Temp files written by the editor are ours to clean up.
    let is_temp = path.starts_with(std::env::temp_dir())
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(PIN_PREFIX));
    if is_temp {
        let _ = std::fs::remove_file(path);
    }

    run_shot(shot, at)
}

/// F3 outside the editor: pin the clipboard.
/// Image → pinned as is; color code → swatch; other text → a note.
pub fn run_from_clipboard() -> Result<()> {
    let mut clipboard = arboard::Clipboard::new()?;
    let shot = if let Ok(img) = clipboard.get_image() {
        Shot {
            width: img.width as u32,
            height: img.height as u32,
            rgba: img.bytes.into_owned(),
        }
    } else {
        let text = clipboard.get_text().unwrap_or_default();
        let text = text.trim();
        if text.is_empty() {
            return Ok(()); // nothing to pin
        }
        match raster::parse_color(text) {
            Some(rgb) => raster::color_swatch(rgb, text),
            None => raster::text_note(text),
        }
    };
    if shot.width == 0 || shot.height == 0 {
        return Ok(());
    }
    run_shot(shot, None)
}

fn run_shot(shot: Shot, at: Option<(i32, i32)>) -> Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Pixtack – pinned")
        .with_icon(crate::icon::window_icon())
        .with_decorations(false)
        .with_resizable(false)
        .with_taskbar(false) // no taskbar button
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_inner_size([shot.width as f32, shot.height as f32]);
    // A pin appears exactly where it was captured. On Windows that's set in pixels
    // once the window exists (points differ between monitors with other scaling).
    if let (Some((x, y)), false) = (at, cfg!(windows)) {
        viewport = viewport.with_position([x as f32, y as f32]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "pixtack-pin",
        options,
        Box::new(move |cc| {
            if let (Some((x, y)), Some(hwnd)) = (at, crate::win::Hwnd::of(cc)) {
                hwnd.place(x, y, None);
            }
            Ok(Box::new(Pin::new(shot)))
        }),
    )
    .map_err(|e| anyhow!("window error: {e}"))
}

struct Pin {
    shot: Shot,
    texture: Option<TextureHandle>,
    zoom: f32,
    sized: bool,
    /// Pixels per point it was sized for: dragged onto a monitor with other scaling,
    /// it's resized so the image stays at its real pixels.
    sized_ppp: f32,
    /// OCR running in the background; it sends back the message to show.
    ocr_job: Option<Receiver<String>>,
    /// A short message in the corner ("Copied 3 lines"), and until when.
    notice: Option<(String, f64)>,
    /// Hands memory back to Windows while the pin sits idle.
    idle: crate::trim::IdleTrim,
}

impl Pin {
    fn new(shot: Shot) -> Self {
        Self {
            shot,
            texture: None,
            zoom: 1.0,
            sized: false,
            sized_ppp: 0.0,
            ocr_job: None,
            notice: None,
            idle: Default::default(),
        }
    }

    /// Close this pin and reopen its image in the editor, at the same spot.
    fn edit(&self, ctx: &egui::Context) {
        let Some(rect) = ctx.input(|i| i.viewport().inner_rect) else {
            crate::log::error!("edit: unknown pin position");
            return;
        };
        let ppp = ctx.pixels_per_point();
        let (x, y) = ((rect.min.x * ppp).round() as i32, (rect.min.y * ppp).round() as i32);
        match output::spawn_edit(&self.shot, x, y) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => crate::log::alert(&format!("Pixtack couldn't open the editor:\n\n{e:#}")),
        }
    }

    /// Read the pin's text on a background thread and copy it to the clipboard.
    fn copy_text(&mut self, ctx: &egui::Context) {
        if self.ocr_job.is_some() || !crate::ocr::AVAILABLE {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (shot, ctx2) = (self.shot.clone(), ctx.clone());
        std::thread::spawn(move || {
            let msg = match crate::ocr::recognize(&shot) {
                Ok(t) if t.lines > 0 => match output::copy_text(&t.text) {
                    Ok(()) => t.summary(),
                    Err(e) => format!("Copy failed: {e}"),
                },
                Ok(t) => t.summary(),
                Err(e) => e.to_string(),
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
        self.ocr_job = Some(rx);
        self.notice = Some(("Reading text…".to_owned(), f64::INFINITY));
    }

    fn poll_ocr(&mut self, ctx: &egui::Context, now: f64) {
        if let Some(rx) = &self.ocr_job {
            match rx.try_recv() {
                Ok(msg) => {
                    let secs = if msg.starts_with("Copied") { 1.5 } else { 4.0 };
                    self.notice = Some((msg, now + secs));
                    self.ocr_job = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.ocr_job = None,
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

    fn resize(&self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        let size = vec2(self.shot.width as f32, self.shot.height as f32) / ppp * self.zoom;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }
}

impl eframe::App for Pin {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.idle.frame(ctx);
        if self.texture.is_none() {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [self.shot.width as usize, self.shot.height as usize],
                &self.shot.rgba,
            );
            self.texture = Some(ctx.load_texture("pinned", img, TextureOptions::LINEAR));
        }
        // Show at 1:1 physical pixels regardless of display scaling.
        if !self.sized {
            self.sized = true;
            // Long scroll captures: shrink to fit the screen (scroll to zoom in).
            if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
                let ppp = ctx.pixels_per_point();
                let size = vec2(self.shot.width as f32, self.shot.height as f32) / ppp;
                let fit = (monitor.y * 0.9 / size.y).min(monitor.x * 0.9 / size.x);
                self.zoom = fit.min(1.0);
            }
            self.resize(ctx);
        }
        // Moved onto a monitor with other scaling: keep the image at its real pixels.
        let ppp = ctx.pixels_per_point();
        if ppp != self.sized_ppp {
            self.sized_ppp = ppp;
            self.resize(ctx);
        }

        let (esc, copy, scroll) = ctx.input(|i| {
            (
                i.key_pressed(Key::Escape),
                (i.modifiers.command && i.key_pressed(Key::C))
                    || i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.raw_scroll_delta.y,
            )
        });
        if esc {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if copy {
            output::copy_in_background(self.shot.clone());
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::E)) {
            self.edit(ctx);
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::T)) {
            self.copy_text(ctx);
        }
        let now = ctx.input(|i| i.time);
        self.poll_ocr(ctx, now);
        if scroll != 0.0 {
            let factor = if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 };
            self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
            self.resize(ctx);
        }

        let tex_id = self.texture.as_ref().unwrap().id();
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let (resp, painter) =
                    ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
                painter.image(
                    tex_id,
                    resp.rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                painter.rect_stroke(
                    resp.rect.shrink(0.5),
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_rgb(0, 174, 255)),
                );
                if let Some((msg, _)) = &self.notice {
                    let font = egui::FontId::proportional(13.0);
                    let galley = painter.layout_no_wrap(msg.clone(), font, Color32::WHITE);
                    let at = resp.rect.left_bottom() + vec2(6.0, -6.0 - galley.size().y);
                    let bg = Rect::from_min_size(at, galley.size()).expand(4.0);
                    painter.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
                    painter.galley(at, galley, Color32::WHITE);
                }

                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if resp.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                resp.context_menu(|ui| {
                    if ui
                        .button("Edit")
                        .on_hover_text("Open the toolbar to annotate this image (Ctrl+E)")
                        .clicked()
                    {
                        ui.close_menu();
                        self.edit(ctx);
                    }
                    ui.separator();
                    if ui.button("Copy").clicked() {
                        output::copy_in_background(self.shot.clone());
                        ui.close_menu();
                    }
                    if crate::ocr::AVAILABLE
                        && ui
                            .button("Copy text")
                            .on_hover_text("Read the text in this image and copy it (Ctrl+T)")
                            .clicked()
                    {
                        ui.close_menu();
                        self.copy_text(ctx);
                    }
                    if ui.button("Save as…").clicked() {
                        ui.close_menu();
                        if let Err(e) = output::save_dialog(&self.shot, &crate::settings::Settings::load()) {
                            crate::log::alert(&format!("Pixtack couldn't save the image:\n\n{e:#}"));
                        }
                    }
                    if ui.button("Reset zoom").clicked() {
                        self.zoom = 1.0;
                        self.resize(ctx);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Close").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
    }
}
