//! `pixtack settings`: the Settings window (tray menu → Settings…).
//! It edits a copy of the settings and writes `settings.toml` on Save; the
//! daemon notices and applies them (new hotkeys work straight away).

use crate::settings::{self, Format, Hotkey, Settings};
use anyhow::{anyhow, Result};
use eframe::egui::{self, Color32, Key, RichText};
use std::path::PathBuf;

/// The window title (the daemon finds an open window by it).
pub const TITLE: &str = "Pixtack settings";

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(crate::icon::window_icon())
            .with_inner_size([470.0, 450.0])
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(
        "pixtack-settings",
        options,
        Box::new(|_cc| {
            Ok(Box::new(Window::new(
                Settings::load(),
                settings::settings_path(),
                hotkey_free,
            )))
        }),
    )
    .map_err(|e| anyhow!("window error: {e}"))
}

/// Is this hotkey free to use? (Registers it for a moment.) The daemon lets go
/// of its own hotkeys while this window is open, so those count as free.
fn hotkey_free(hk: &Hotkey) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let Some(key) = hk.to_global() else {
            return Ok(());
        };
        let manager = global_hotkey::GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        match manager.register(key) {
            Ok(()) => {
                let _ = manager.unregister(key);
                Ok(())
            }
            Err(_) => Err(format!("{hk} is already used by another app")),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = hk;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Which {
    Capture,
    Pin,
}

struct Window {
    /// The settings being edited (written on Save).
    s: Settings,
    path: PathBuf,
    /// Waiting for the new keys of this hotkey.
    changing: Option<Which>,
    /// A problem with the last key pressed, shown under the hotkeys.
    hotkey_error: Option<String>,
    save_error: Option<String>,
    check: fn(&Hotkey) -> Result<(), String>,
    close: bool,
    /// Hands memory back to Windows while the window sits idle.
    idle: crate::trim::IdleTrim,
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.idle.frame(ctx);
        self.frame(ctx);
        if self.close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl Window {
    fn new(s: Settings, path: PathBuf, check: fn(&Hotkey) -> Result<(), String>) -> Self {
        Window {
            s,
            path,
            changing: None,
            hotkey_error: None,
            save_error: None,
            check,
            close: false,
            idle: Default::default(),
        }
    }

    fn hotkey_mut(&mut self, which: Which) -> &mut Hotkey {
        match which {
            Which::Capture => &mut self.s.capture_hotkey,
            Which::Pin => &mut self.s.pin_hotkey,
        }
    }

    /// While changing a hotkey, the next key press (with its modifiers) becomes it.
    /// Esc cancels, Backspace/Delete removes the hotkey.
    fn take_key_press(&mut self, ctx: &egui::Context) {
        let Some(which) = self.changing else { return };
        // Take the key events, so buttons don't also react to them.
        let pressed: Vec<(Key, egui::Modifiers)> = ctx.input_mut(|i| {
            let keys = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect();
            i.events
                .retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            keys
        });
        for (key, mods) in pressed {
            match key {
                Key::Escape => {}
                Key::Backspace | Key::Delete if !(mods.ctrl || mods.alt || mods.shift) => {
                    *self.hotkey_mut(which) = Hotkey::default();
                    self.hotkey_error = None;
                }
                _ => {
                    let Some(hk) = Hotkey::from_egui(key, mods) else {
                        self.hotkey_error =
                            Some(format!("{} can't be used as a hotkey", key.name()));
                        continue; // keep waiting for a usable key
                    };
                    match self.check_new(which, &hk) {
                        Ok(()) => {
                            *self.hotkey_mut(which) = hk;
                            self.hotkey_error = None;
                        }
                        Err(e) => self.hotkey_error = Some(e),
                    }
                }
            }
            self.changing = None;
            return;
        }
    }

    fn check_new(&self, which: Which, hk: &Hotkey) -> Result<(), String> {
        if hk.needs_modifier() {
            return Err(format!(
                "Add Ctrl or Alt to {} (it would block typing)",
                hk.key
            ));
        }
        let (other, other_name) = match which {
            Which::Capture => (&self.s.pin_hotkey, "Pin clipboard"),
            Which::Pin => (&self.s.capture_hotkey, "Capture"),
        };
        if hk == other {
            return Err(format!("{hk} is already used for {other_name}"));
        }
        (self.check)(hk)
    }

    fn save(&mut self) {
        match self.s.save_to(&self.path) {
            Ok(()) => self.close = true,
            Err(e) => self.save_error = Some(format!("Couldn't save the settings: {e}")),
        }
    }

    fn hotkey_row(&mut self, ui: &mut egui::Ui, which: Which, name: &str) {
        ui.label(name);
        let waiting = self.changing == Some(which);
        let hk = self.hotkey_mut(which).clone();
        let text = if waiting {
            RichText::new("Press the new keys…").italics()
        } else if hk.is_none() {
            RichText::new("None").weak()
        } else {
            RichText::new(hk.to_string()).strong()
        };
        ui.add_sized([170.0, 24.0], egui::Label::new(text).selectable(false));
        let button = if waiting { "Cancel" } else { "Change" };
        if ui.button(button).clicked() {
            self.changing = if waiting { None } else { Some(which) };
            self.hotkey_error = None;
        }
        ui.end_row();
    }

    fn frame(&mut self, ctx: &egui::Context) {
        self.take_key_press(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.heading("Hotkeys");
            egui::Grid::new("hotkeys")
                .num_columns(3)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    self.hotkey_row(ui, Which::Capture, "Capture");
                    self.hotkey_row(ui, Which::Pin, "Pin clipboard");
                });
            if self.changing.is_some() {
                ui.label(
                    RichText::new("Esc = cancel, Backspace = no hotkey")
                        .weak()
                        .small(),
                );
            }
            if let Some(e) = &self.hotkey_error {
                ui.colored_label(Color32::from_rgb(235, 87, 87), e);
            }
            ui.separator();

            ui.heading("Saving");
            ui.horizontal(|ui| {
                ui.label("Folder");
                let hint = settings::default_save_dir().display().to_string();
                ui.add(
                    egui::TextEdit::singleline(&mut self.s.save_folder)
                        .hint_text(hint)
                        .desired_width(290.0),
                );
                if ui.button("Browse…").clicked() {
                    let mut dialog = rfd::FileDialog::new();
                    let current = self.s.save_dir();
                    if current.is_dir() {
                        dialog = dialog.set_directory(current);
                    }
                    if let Some(dir) = dialog.pick_folder() {
                        self.s.save_folder = dir.display().to_string();
                    }
                }
            });
            ui.checkbox(
                &mut self.s.save_without_asking,
                "Save without asking (Ctrl+S saves straight into the folder)",
            );
            ui.horizontal(|ui| {
                ui.label("Format");
                ui.radio_value(&mut self.s.format, Format::Png, "PNG");
                ui.radio_value(&mut self.s.format, Format::Jpg, "JPG");
                ui.add_enabled_ui(self.s.format == Format::Jpg, |ui| {
                    ui.label("   quality");
                    ui.add(egui::Slider::new(&mut self.s.jpg_quality, 10..=100));
                });
            });
            ui.separator();

            ui.heading("Startup");
            ui.checkbox(
                &mut self.s.start_with_windows,
                "Start Pixtack when Windows starts",
            );
            ui.separator();

            ui.heading("Editor");
            ui.checkbox(
                &mut self.s.remember_tool,
                "Remember the last tool, color and size",
            );
            ui.separator();

            ui.heading("Pins");
            ui.checkbox(
                &mut self.s.pin_border,
                "Blue outline around pins (right-click a pin to toggle it there)",
            );

            ui.add_space(8.0);
            if let Some(e) = &self.save_error {
                ui.colored_label(Color32::from_rgb(235, 87, 87), e);
            }
            ui.horizontal(|ui| {
                if ui.button("Reset to defaults").clicked() {
                    self.s = Settings::default();
                    self.changing = None;
                    self.hotkey_error = None;
                }
                if ui
                    .button("Open log folder")
                    .on_hover_text("pixtack.log: errors, useful when reporting a problem")
                    .clicked()
                {
                    let dir = settings::config_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(windows)]
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Save").strong()))
                        .clicked()
                    {
                        self.save();
                    }
                    if ui.button("Cancel").clicked() {
                        self.close = true;
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2};

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "pixtack-settings-window-{}-{name}.toml",
            std::process::id()
        ))
    }

    fn window(path: PathBuf) -> Window {
        Window::new(Settings::default(), path, |_| Ok(()))
    }

    fn run(w: &mut Window, ctx: &egui::Context, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(470.0, 450.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| w.frame(ctx));
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Click wherever `label` is: find it by clicking down the window's rows.
    fn click_text(
        w: &mut Window,
        ctx: &egui::Context,
        x_range: std::ops::Range<i32>,
        done: impl Fn(&Window) -> bool,
    ) -> bool {
        let click = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for y in (0..450).step_by(5) {
            for x in x_range.clone().step_by(8) {
                let p = Pos2::new(x as f32, y as f32);
                run(w, ctx, vec![Event::PointerMoved(p)]);
                run(w, ctx, vec![click(p, true)]);
                run(w, ctx, vec![click(p, false)]);
                if done(w) {
                    return true;
                }
            }
        }
        false
    }

    const CTRL_SHIFT: Modifiers = Modifiers {
        alt: false,
        ctrl: true,
        shift: true,
        mac_cmd: false,
        command: true,
    };

    #[test]
    fn change_a_hotkey_with_the_mouse_and_keyboard_then_save() {
        let ctx = egui::Context::default();
        let path = temp_path("change");
        let mut w = window(path.clone());
        run(&mut w, &ctx, vec![]);
        // Click the first "Change" button (the Capture row).
        assert!(click_text(&mut w, &ctx, 300..470, |w| w.changing
            == Some(Which::Capture)));
        run(&mut w, &ctx, vec![key(Key::A, CTRL_SHIFT)]);
        assert_eq!(w.changing, None);
        assert_eq!(w.s.capture_hotkey.to_string(), "Ctrl+Shift+A");
        w.save();
        assert!(w.close);
        assert_eq!(
            Settings::load_from(&path).capture_hotkey.to_string(),
            "Ctrl+Shift+A"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn refuses_typing_keys_and_duplicates() {
        let ctx = egui::Context::default();
        let mut w = window(temp_path("refuse"));
        w.changing = Some(Which::Capture);
        run(&mut w, &ctx, vec![key(Key::A, Modifiers::NONE)]);
        assert_eq!(w.s.capture_hotkey.to_string(), "F1", "plain A refused");
        assert!(w.hotkey_error.as_deref().unwrap().contains("Ctrl or Alt"));

        w.changing = Some(Which::Capture);
        run(&mut w, &ctx, vec![key(Key::F3, Modifiers::NONE)]);
        assert_eq!(w.s.capture_hotkey.to_string(), "F1", "F3 is Pin's");
        assert!(w.hotkey_error.as_deref().unwrap().contains("Pin clipboard"));

        w.changing = Some(Which::Pin);
        run(&mut w, &ctx, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert!(w.s.pin_hotkey.is_none(), "Backspace = no hotkey");

        w.changing = Some(Which::Pin);
        run(&mut w, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(w.changing, None);
        assert!(w.s.pin_hotkey.is_none(), "Esc changes nothing");
    }

    #[test]
    fn a_hotkey_in_use_elsewhere_is_refused() {
        let ctx = egui::Context::default();
        let mut w = Window::new(Settings::default(), temp_path("busy"), |hk| {
            Err(format!("{hk} is already used by another app"))
        });
        w.changing = Some(Which::Capture);
        run(&mut w, &ctx, vec![key(Key::F9, Modifiers::NONE)]);
        assert_eq!(w.s.capture_hotkey.to_string(), "F1");
        assert_eq!(
            w.hotkey_error.as_deref(),
            Some("F9 is already used by another app")
        );
    }
}
