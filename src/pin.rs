//! A borderless, always-on-top window showing one image (Snipaste's "pin").
//! Drag to move, scroll to zoom, right-click for a menu (Edit reopens the editor),
//! Ctrl+E to edit, Esc / double-click to close.

use crate::output::{self, Shot, PIN_PREFIX};
use crate::raster;
use anyhow::{anyhow, Result};
use eframe::egui::{self, pos2, vec2, Color32, Key, Rect, Stroke, TextureHandle, TextureOptions};
use std::path::Path;

pub fn run_from_file(path: &str, at: Option<(f32, f32)>) -> Result<()> {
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

/// F3 outside the editor: pin the clipboard, like Snipaste.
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

fn run_shot(shot: Shot, at: Option<(f32, f32)>) -> Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Pixtack – pinned")
        .with_decorations(false)
        .with_resizable(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_inner_size([shot.width as f32, shot.height as f32]);
    // Snipaste-style: a pin appears exactly where it was captured.
    if let Some((x, y)) = at {
        viewport = viewport.with_position([x, y]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "pixtack-pin",
        options,
        Box::new(move |_cc| Ok(Box::new(Pin::new(shot)))),
    )
    .map_err(|e| anyhow!("window error: {e}"))
}

struct Pin {
    shot: Shot,
    texture: Option<TextureHandle>,
    zoom: f32,
    sized: bool,
}

impl Pin {
    fn new(shot: Shot) -> Self {
        Self {
            shot,
            texture: None,
            zoom: 1.0,
            sized: false,
        }
    }

    /// Close this pin and reopen its image in the editor, at the same spot.
    fn edit(&self, ctx: &egui::Context) {
        let Some(rect) = ctx.input(|i| i.viewport().inner_rect) else {
            eprintln!("edit: unknown pin position");
            return;
        };
        let ppp = ctx.pixels_per_point();
        let (x, y) = ((rect.min.x * ppp).round() as i32, (rect.min.y * ppp).round() as i32);
        match output::spawn_edit(&self.shot, x, y) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => eprintln!("edit failed: {e}"),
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
                    if ui.button("Save as…").clicked() {
                        ui.close_menu();
                        if let Err(e) = output::save_dialog(&self.shot) {
                            eprintln!("save failed: {e}");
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
