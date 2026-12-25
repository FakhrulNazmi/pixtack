//! `pixtack settings`: the Settings window (tray menu → Settings…).
//! It edits a copy of the settings and writes `settings.toml` on Save; the
//! daemon notices and applies them (new hotkeys work straight away).

use crate::settings::{self, Format, Hotkey, Settings};
use anyhow::{anyhow, Result};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Key, Layout, Margin, Rect, RichText, Rounding, Sense,
    Stroke, Vec2,
};
use std::path::PathBuf;

/// The window title (the daemon finds an open window by it).
pub const TITLE: &str = "Pixtack settings";

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(crate::icon::window_icon())
            .with_inner_size([540.0, 570.0])
            .with_min_inner_size([460.0, 400.0])
            .with_resizable(true),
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
    History,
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
            Which::History => &mut self.s.history_hotkey,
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
        let all = [
            (Which::Capture, &self.s.capture_hotkey, "Capture"),
            (Which::Pin, &self.s.pin_hotkey, "Pin clipboard"),
            (Which::History, &self.s.history_hotkey, "Recent captures"),
        ];
        for (w, other, other_name) in all {
            if w != which && hk == other {
                return Err(format!("{hk} is already used for {other_name}"));
            }
        }
        (self.check)(hk)
    }

    fn save(&mut self) {
        match self.s.save_to(&self.path) {
            Ok(()) => self.close = true,
            Err(e) => self.save_error = Some(format!("Couldn't save the settings: {e}")),
        }
    }

    /// One hotkey row: name, the keys as a key cap, and Change.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, p: &Palette, which: Which, name: &str) {
        let waiting = self.changing == Some(which);
        let hk = self.hotkey_mut(which).clone();
        let mut clicked = false;
        row(ui, p, name, |ui| {
            let button = if waiting { "Cancel" } else { "Change" };
            clicked = ui.button(button).clicked();
            let (text, color) = if waiting {
                ("Press the new keys…".to_owned(), p.accent)
            } else if hk.is_none() {
                ("None".to_owned(), p.sub)
            } else {
                (hk.to_string(), p.text)
            };
            key_cap(ui, p, &text, color);
        });
        if clicked {
            self.changing = if waiting { None } else { Some(which) };
            self.hotkey_error = None;
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        self.take_key_press(ctx);
        let p = Palette::new(ctx.style().visuals.dark_mode);

        // The bar at the bottom: always visible, however far the page is scrolled.
        egui::TopBottomPanel::bottom("buttons")
            .frame(
                egui::Frame::none()
                    .fill(p.bar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(20.0, 10.0)),
            )
            .show(ctx, |ui| {
                style(ui, &p);
                if let Some(e) = &self.save_error {
                    ui.colored_label(p.red, e);
                }
                ui.horizontal(|ui| {
                    if ui.button("Reset to defaults").clicked() {
                        self.s = Settings::default();
                        self.changing = None;
                        self.hotkey_error = None;
                        self.save_error = None;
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
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let save =
                            egui::Button::new(RichText::new("Save").color(Color32::WHITE).strong())
                                .fill(p.accent)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(76.0, 0.0));
                        if ui.add(save).clicked() {
                            self.save();
                        }
                        if ui
                            .add(egui::Button::new("Cancel").min_size(vec2(76.0, 0.0)))
                            .clicked()
                        {
                            self.close = true;
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg))
            .show(ctx, |ui| {
                style(ui, &p);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::none()
                            .inner_margin(Margin {
                                left: 20.0,
                                right: 20.0,
                                top: 6.0,
                                bottom: 16.0,
                            })
                            .show(ui, |ui| self.sections(ui, &p));
                    });
            });
    }

    fn sections(&mut self, ui: &mut egui::Ui, p: &Palette) {
        section(ui, p, "Hotkeys", |ui| {
            self.hotkey_row(ui, p, Which::Capture, "Capture");
            divider(ui, p);
            self.hotkey_row(ui, p, Which::Pin, "Pin clipboard");
            divider(ui, p);
            self.hotkey_row(ui, p, Which::History, "Recent captures");
        });
        if self.changing.is_some() {
            note(ui, "Esc = cancel, Backspace = no hotkey", p.sub);
        } else if let Some(e) = &self.hotkey_error {
            note(ui, e, p.red);
        } else {
            note(ui, "In the editor, the pin key pins the selection.", p.sub);
        }

        section(ui, p, "Saving", |ui| {
            row(ui, p, "Folder", |ui| {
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
                let hint = settings::default_save_dir().display().to_string();
                ui.add(
                    egui::TextEdit::singleline(&mut self.s.save_folder)
                        .hint_text(hint)
                        .desired_width(ui.available_width().min(260.0)),
                );
            });
            divider(ui, p);
            row(ui, p, "Save without asking", |ui| {
                toggle(ui, p, &mut self.s.save_without_asking);
            });
            divider(ui, p);
            row(ui, p, "Format", |ui| {
                segmented(
                    ui,
                    p,
                    &mut self.s.format,
                    &[(Format::Png, "PNG"), (Format::Jpg, "JPG")],
                );
            });
            if self.s.format == Format::Jpg {
                divider(ui, p);
                row(ui, p, "JPG quality", |ui| {
                    ui.add(egui::Slider::new(&mut self.s.jpg_quality, 10..=100));
                });
            }
        });
        note(
            ui,
            "Without asking, Ctrl+S saves straight into the folder.",
            p.sub,
        );

        section(ui, p, "General", |ui| {
            row(ui, p, "Start Pixtack when Windows starts", |ui| {
                toggle(ui, p, &mut self.s.start_with_windows);
            });
            divider(ui, p);
            row(ui, p, "Remember the last tool, color and size", |ui| {
                toggle(ui, p, &mut self.s.remember_tool);
            });
            divider(ui, p);
            row(ui, p, "Tell me when a new version is out", |ui| {
                toggle(ui, p, &mut self.s.check_updates);
            });
        });
        note(ui, crate::update::PRIVACY_NOTE, p.sub);

        section(ui, p, "History", |ui| {
            row(ui, p, "Keep recent captures", |ui| {
                toggle(ui, p, &mut self.s.keep_history);
            });
            if self.s.keep_history {
                divider(ui, p);
                row(ui, p, "How many", |ui| {
                    segmented(
                        ui,
                        p,
                        &mut self.s.history_limit,
                        &[(20, "20"), (50, "50"), (100, "100")],
                    );
                });
            }
        });
        note(
            ui,
            "Kept on this PC only. Open them from the tray: Recent captures.",
            p.sub,
        );

        section(ui, p, "Pins", |ui| {
            row(ui, p, "Blue outline around pins", |ui| {
                toggle(ui, p, &mut self.s.pin_border);
            });
        });
        note(
            ui,
            "Right-click a pin to change it for that pin only.",
            p.sub,
        );
    }
}

/// Colors in the style of macOS System Settings, light or dark.
pub(crate) struct Palette {
    pub(crate) bg: Color32,
    pub(crate) bar: Color32,
    pub(crate) card: Color32,
    pub(crate) border: Color32,
    pub(crate) line: Color32,
    pub(crate) text: Color32,
    pub(crate) sub: Color32,
    pub(crate) accent: Color32,
    pub(crate) track: Color32,
    pub(crate) key: Color32,
    pub(crate) red: Color32,
}

impl Palette {
    pub(crate) fn new(dark: bool) -> Self {
        let c = Color32::from_rgb;
        if dark {
            Palette {
                bg: c(30, 30, 30),
                bar: c(38, 38, 40),
                card: c(44, 44, 46),
                border: c(58, 58, 60),
                line: c(56, 56, 58),
                text: c(245, 245, 247),
                sub: c(152, 152, 157),
                accent: c(10, 132, 255),
                track: c(72, 72, 74),
                key: c(58, 58, 60),
                red: c(255, 105, 97),
            }
        } else {
            Palette {
                bg: c(236, 236, 236),
                bar: c(246, 246, 246),
                card: c(255, 255, 255),
                border: c(218, 218, 220),
                line: c(229, 229, 234),
                text: c(29, 29, 31),
                sub: c(134, 134, 139),
                accent: c(0, 122, 255),
                track: c(214, 214, 218),
                key: c(242, 242, 247),
                red: c(215, 58, 73),
            }
        }
    }
}

/// Rounded buttons and fields, the palette's text color.
pub(crate) fn style(ui: &mut egui::Ui, p: &Palette) {
    let s = ui.style_mut();
    s.spacing.item_spacing = vec2(8.0, 0.0);
    s.spacing.button_padding = vec2(12.0, 4.0);
    s.spacing.interact_size.y = 26.0;
    s.visuals.override_text_color = Some(p.text);
    s.visuals.extreme_bg_color = p.key; // text fields
    s.visuals.selection.bg_fill = p.accent;
    s.visuals.slider_trailing_fill = true;
    let w = &mut s.visuals.widgets;
    for v in [
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.noninteractive,
    ] {
        v.rounding = Rounding::same(6.0);
    }
    w.inactive.weak_bg_fill = p.card;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.hovered.weak_bg_fill = p.key;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.active.weak_bg_fill = p.track;
    w.hovered.expansion = 0.0;
    w.active.expansion = 0.0;
}

/// A small gray title, then the rows in a rounded card.
pub(crate) fn section(
    ui: &mut egui::Ui,
    p: &Palette,
    title: &str,
    add_rows: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(title).size(12.5).strong().color(p.sub));
    });
    ui.add_space(4.0);
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(10.0)
        .inner_margin(Margin::symmetric(14.0, 2.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_rows(ui);
        });
}

/// One setting: its name on the left, its control on the right.
pub(crate) fn row(
    ui: &mut egui::Ui,
    p: &Palette,
    label: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    let size = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_size(size);
        ui.add(egui::Label::new(RichText::new(label).color(p.text)).selectable(false));
        ui.with_layout(Layout::right_to_left(Align::Center), add_control);
    });
}

/// The thin line between two rows of a card.
pub(crate) fn divider(ui: &mut egui::Ui, p: &Palette) {
    let r = ui.available_rect_before_wrap();
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.line));
    ui.add_space(1.0);
}

/// Small gray (or red) text under a card.
pub(crate) fn note(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.add_space(5.0);
    egui::Frame::none()
        .inner_margin(Margin {
            left: 6.0,
            right: 6.0,
            top: 0.0,
            bottom: 0.0,
        })
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(color));
        });
}

/// A macOS-style on/off switch.
pub(crate) fn toggle(ui: &mut egui::Ui, p: &Palette, on: &mut bool) -> egui::Response {
    let size = vec2(38.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let painter = ui.painter();
    let r = rect.height() / 2.0;
    painter.rect_filled(rect, r, mix(p.track, p.accent, t));
    let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
    let knob = pos2(x, rect.center().y);
    painter.circle_filled(
        knob + vec2(0.0, 0.5),
        r - 2.0,
        Color32::from_black_alpha(40),
    );
    painter.circle_filled(knob, r - 2.0, Color32::WHITE);
    resp
}

/// Two or more options side by side, the chosen one raised (like PNG | JPG).
fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    p: &Palette,
    value: &mut T,
    options: &[(T, &str)],
) {
    const SEG: Vec2 = vec2(56.0, 22.0);
    let size = vec2(SEG.x * options.len() as f32 + 4.0, SEG.y + 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 7.0, p.track);
    for (k, (option, label)) in options.iter().enumerate() {
        let at = rect.min + vec2(2.0 + SEG.x * k as f32, 2.0);
        let seg = Rect::from_min_size(at, SEG);
        let resp = ui.interact(seg, ui.id().with(("segment", k)), Sense::click());
        if resp.clicked() {
            *value = *option;
        }
        let chosen = *value == *option;
        if chosen {
            ui.painter().rect_filled(seg, 5.0, p.card);
        }
        ui.painter().text(
            seg.center(),
            Align2::CENTER_CENTER,
            *label,
            egui::FontId::proportional(13.0),
            if chosen { p.text } else { p.sub },
        );
    }
}

/// Keys shown as a small key cap, e.g. F1 or Ctrl+Shift+A.
pub(crate) fn key_cap(ui: &mut egui::Ui, p: &Palette, text: &str, color: Color32) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), egui::FontId::proportional(13.0), color);
    let size = vec2(galley.size().x + 18.0, 24.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect(rect, 5.0, p.key, Stroke::new(1.0_f32, p.border));
    let at = rect.center() - galley.size() / 2.0;
    ui.painter().galley(at, galley, color);
}

/// `a` to `b` by `t` (0 to 1).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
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
        run(&mut w, &ctx, vec![key(Key::F1, Modifiers::CTRL)]);
        assert_eq!(
            w.s.pin_hotkey.to_string(),
            "F3",
            "Ctrl+F1 is Recent captures'"
        );
        assert!(w
            .hotkey_error
            .as_deref()
            .unwrap()
            .contains("Recent captures"));

        w.changing = Some(Which::History);
        run(&mut w, &ctx, vec![key(Key::H, Modifiers::ALT)]);
        assert_eq!(w.s.history_hotkey.to_string(), "Alt+H");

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
