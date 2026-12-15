//! Two small windows the daemon opens, in the Settings window's style:
//! - `pixtack welcome`: on the very first run, says Pixtack is running, which keys
//!   to press, and asks about starting with Windows and update checks.
//! - `pixtack update <tag>`: a newer version is out (once per version).

use crate::settings::{self, Settings};
use crate::settings_window::{divider, key_cap, note, row, section, style, toggle, Palette};
use anyhow::{anyhow, Result};
use eframe::egui::{self, vec2, Align, Color32, Layout, Margin, RichText, Stroke};

pub const WELCOME_TITLE: &str = "Welcome to Pixtack";

pub fn run_welcome() -> Result<()> {
    window(
        WELCOME_TITLE,
        [440.0, 405.0],
        Box::new(Welcome {
            s: Settings::load(),
            close: false,
        }),
    )
}

pub fn run_update(tag: &str) -> Result<()> {
    window(
        "Pixtack update",
        [420.0, 230.0],
        Box::new(Update {
            tag: tag.to_owned(),
            close: false,
        }),
    )
}

fn window(title: &str, size: [f32; 2], app: Box<dyn eframe::App>) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_icon(crate::icon::window_icon())
            .with_inner_size(size)
            .with_resizable(false)
            .with_maximize_button(false),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("pixtack-welcome", options, Box::new(|_cc| Ok(app)))
        .map_err(|e| anyhow!("window error: {e}"))
}

/// The bottom bar: `add` puts its buttons right-aligned.
fn bottom_bar(ctx: &egui::Context, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::TopBottomPanel::bottom("buttons")
        .frame(
            egui::Frame::none()
                .fill(p.bar)
                .stroke(Stroke::new(1.0_f32, p.border))
                .inner_margin(Margin::symmetric(20.0, 10.0)),
        )
        .show(ctx, |ui| {
            style(ui, p);
            ui.with_layout(Layout::right_to_left(Align::Center), add);
        });
}

fn blue_button(p: &Palette, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .min_size(vec2(76.0, 0.0))
}

fn page(ctx: &egui::Context, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::none()
                .fill(p.bg)
                .inner_margin(Margin::symmetric(20.0, 16.0)),
        )
        .show(ctx, |ui| {
            style(ui, p);
            add(ui);
        });
}

struct Welcome {
    s: Settings,
    close: bool,
}

impl eframe::App for Welcome {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = Palette::new(ctx.style().visuals.dark_mode);
        bottom_bar(ctx, &p, |ui| {
            if ui.add(blue_button(&p, "Done")).clicked() {
                self.close = true;
            }
        });
        page(ctx, &p, |ui| {
            ui.label(RichText::new("Pixtack is running").size(20.0).strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "It waits in the tray near the clock (click the ^ arrow if you \
                     don't see its blue icon).",
                )
                .color(p.sub),
            );

            section(ui, &p, "Shortcuts", |ui| {
                let key = |ui: &mut egui::Ui, hk: &settings::Hotkey| {
                    if hk.is_none() {
                        key_cap(ui, &p, "None", p.sub);
                    } else {
                        key_cap(ui, &p, &hk.to_string(), p.text);
                    }
                };
                row(ui, &p, "Take a screenshot", |ui| {
                    key(ui, &self.s.capture_hotkey)
                });
                divider(ui, &p);
                row(ui, &p, "Pin the clipboard", |ui| {
                    key(ui, &self.s.pin_hotkey)
                });
            });
            note(
                ui,
                "Or left-click the tray icon to capture. Right-click it for Settings.",
                p.sub,
            );

            let before = (self.s.start_with_windows, self.s.check_updates);
            section(ui, &p, "Options", |ui| {
                row(ui, &p, "Start Pixtack when Windows starts", |ui| {
                    toggle(ui, &p, &mut self.s.start_with_windows);
                });
                divider(ui, &p);
                row(ui, &p, "Tell me when a new version is out", |ui| {
                    toggle(ui, &p, &mut self.s.check_updates);
                });
            });
            note(ui, crate::update::PRIVACY_NOTE, p.sub);

            // Saved straight away; the daemon notices and applies it.
            if (self.s.start_with_windows, self.s.check_updates) != before {
                let mut saved = Settings::load();
                saved.start_with_windows = self.s.start_with_windows;
                saved.check_updates = self.s.check_updates;
                if let Err(e) = saved.save_to(&settings::settings_path()) {
                    crate::log::alert(&format!("Pixtack couldn't save the settings:\n\n{e}"));
                }
            }
        });
        if self.close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

struct Update {
    tag: String,
    close: bool,
}

impl eframe::App for Update {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = Palette::new(ctx.style().visuals.dark_mode);
        let version = self.tag.trim_start_matches('v').to_owned();
        bottom_bar(ctx, &p, |ui| {
            if ui.add(blue_button(&p, "Download")).clicked() {
                crate::update::open_url(&crate::update::release_page(&self.tag));
                self.close = true;
            }
            if ui
                .add(egui::Button::new("Later").min_size(vec2(76.0, 0.0)))
                .clicked()
            {
                self.close = true;
            }
        });
        page(ctx, &p, |ui| {
            ui.label(
                RichText::new(format!("Pixtack {version} is available"))
                    .size(18.0)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "You have {}. Download opens the release page: what's new, and \
                     the zip.",
                    crate::update::current()
                ))
                .color(p.sub),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "Installed with Scoop or winget? Update with \"scoop update pixtack\" \
                     or \"winget upgrade FakhrulNazmi.Pixtack\" instead.",
                )
                .size(11.5)
                .color(p.sub),
            );
        });
        if self.close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
