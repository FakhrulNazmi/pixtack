//! Settings (`settings.toml`, edited in the Settings window) and what the
//! editor remembers between captures (`state.toml`), both in `%APPDATA%\Pixtack`.
//!
//! The files are flat `key = value` lines (a small subset of TOML), read and
//! written here without a TOML library. Unknown keys are ignored and broken
//! values fall back to the defaults, so a bad file never stops the app.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ---------- the settings ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Png,
    Jpg,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpg => "jpg",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub capture_hotkey: Hotkey,
    pub pin_hotkey: Hotkey,
    /// Opens the Recent captures window.
    pub history_hotkey: Hotkey,
    /// Where saves go; empty = Pictures\Pixtack.
    pub save_folder: String,
    /// Ctrl+S saves straight into the folder instead of asking.
    pub save_without_asking: bool,
    pub format: Format,
    pub jpg_quality: u8,
    pub start_with_windows: bool,
    /// The editor opens with the last tool, color and size.
    pub remember_tool: bool,
    /// Pins get a thin blue outline (so they stand out from the screen behind).
    pub pin_border: bool,
    /// Ask GitHub once a day whether a newer version is out (see `update.rs`).
    pub check_updates: bool,
    /// Keep the last captures in the history folder (see `history.rs`).
    pub keep_history: bool,
    /// How many captures the history keeps.
    pub history_limit: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            capture_hotkey: Hotkey::key("F1"),
            pin_hotkey: Hotkey::key("F3"),
            // F2 alone would block renaming in Explorer; Ctrl+F1 is rarely used.
            history_hotkey: Hotkey::parse("Ctrl+F1").unwrap_or_default(),
            save_folder: String::new(),
            save_without_asking: false,
            format: Format::Png,
            jpg_quality: 90,
            // On: otherwise F1 silently stops working after a restart.
            start_with_windows: true,
            remember_tool: true,
            pin_border: true,
            check_updates: true,
            keep_history: true,
            history_limit: 50,
        }
    }
}

impl Settings {
    /// The settings file's contents.
    pub fn to_text(&self) -> String {
        let mut out = String::from("# Pixtack settings. Edit in Settings (tray menu), or here.\n");
        let mut put = |k: &str, v: Value| out.push_str(&format!("{k} = {}\n", v.to_text()));
        put(
            "capture_hotkey",
            Value::Str(self.capture_hotkey.to_string()),
        );
        put("pin_hotkey", Value::Str(self.pin_hotkey.to_string()));
        put(
            "history_hotkey",
            Value::Str(self.history_hotkey.to_string()),
        );
        put("save_folder", Value::Str(self.save_folder.clone()));
        put("save_without_asking", Value::Bool(self.save_without_asking));
        put("format", Value::Str(self.format.ext().into()));
        put("jpg_quality", Value::Int(self.jpg_quality as i64));
        put("start_with_windows", Value::Bool(self.start_with_windows));
        put("remember_tool", Value::Bool(self.remember_tool));
        put("pin_border", Value::Bool(self.pin_border));
        put("check_updates", Value::Bool(self.check_updates));
        put("keep_history", Value::Bool(self.keep_history));
        put("history_limit", Value::Int(self.history_limit as i64));
        out
    }

    /// Read settings from text; anything missing or broken keeps its default.
    pub fn from_text(text: &str) -> Self {
        let map = parse(text);
        let d = Settings::default();
        let hotkey = |k: &str, dflt: Hotkey| {
            map.get(k)
                .and_then(Value::str)
                .and_then(Hotkey::parse)
                .unwrap_or(dflt)
        };
        let boolean = |k: &str, dflt: bool| map.get(k).and_then(Value::bool).unwrap_or(dflt);
        Settings {
            capture_hotkey: hotkey("capture_hotkey", d.capture_hotkey),
            pin_hotkey: hotkey("pin_hotkey", d.pin_hotkey),
            history_hotkey: hotkey("history_hotkey", d.history_hotkey),
            save_folder: map
                .get("save_folder")
                .and_then(Value::str)
                .unwrap_or_default()
                .to_owned(),
            save_without_asking: boolean("save_without_asking", d.save_without_asking),
            format: match map.get("format").and_then(Value::str) {
                Some(f) if f.eq_ignore_ascii_case("jpg") || f.eq_ignore_ascii_case("jpeg") => {
                    Format::Jpg
                }
                _ => Format::Png,
            },
            jpg_quality: map
                .get("jpg_quality")
                .and_then(Value::int)
                .map_or(d.jpg_quality, |q| q.clamp(10, 100) as u8),
            start_with_windows: boolean("start_with_windows", d.start_with_windows),
            remember_tool: boolean("remember_tool", d.remember_tool),
            pin_border: boolean("pin_border", d.pin_border),
            check_updates: boolean("check_updates", d.check_updates),
            keep_history: boolean("keep_history", d.keep_history),
            history_limit: map
                .get("history_limit")
                .and_then(Value::int)
                .map_or(d.history_limit, |n| n.clamp(5, 500) as u32),
        }
    }

    pub fn load() -> Self {
        Self::load_from(&settings_path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|t| Self::from_text(&t))
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        write_atomic(path, &self.to_text())
    }

    /// The folder saves go to (the setting, or Pictures\Pixtack).
    pub fn save_dir(&self) -> PathBuf {
        if self.save_folder.trim().is_empty() {
            default_save_dir()
        } else {
            PathBuf::from(self.save_folder.trim())
        }
    }
}

// ---------- what the editor remembers ----------

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub tool: String,
    pub color: [u8; 4],
    pub width: f32,
    pub eraser_area: bool,
    /// The Marker highlights a dragged box instead of following the mouse.
    pub marker_area: bool,
    /// The Shape tool draws ellipses.
    pub ellipse: bool,
    /// The Shape tool draws filled shapes.
    pub filled: bool,
    /// "Plain", "Outline" or "Box".
    pub text_style: String,
    /// Custom colours picked lately, newest first.
    pub recent_colors: Vec<[u8; 4]>,
}

impl State {
    pub fn to_text(&self) -> String {
        let [r, g, b, a] = self.color;
        format!(
            "# What the Pixtack editor remembers between captures.\n\
             tool = {}\ncolor = \"#{r:02X}{g:02X}{b:02X}{a:02X}\"\nwidth = {}\neraser_area = {}\nmarker_area = {}\n\
             ellipse = {}\nfilled = {}\ntext_style = {}\nrecent_colors = \"{}\"\n",
            Value::Str(self.tool.clone()).to_text(),
            self.width,
            self.eraser_area,
            self.marker_area,
            self.ellipse,
            self.filled,
            Value::Str(self.text_style.clone()).to_text(),
            self.recent_colors
                .iter()
                .map(|&c| hex_color(c))
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    /// None when the file is missing or unusable.
    pub fn from_text(text: &str) -> Option<Self> {
        let map = parse(text);
        Some(State {
            tool: map.get("tool")?.str()?.to_owned(),
            color: parse_hex_color(map.get("color")?.str()?)?,
            width: map.get("width")?.float()?.clamp(1.0, 12.0) as f32,
            eraser_area: map
                .get("eraser_area")
                .and_then(Value::bool)
                .unwrap_or(false),
            marker_area: map
                .get("marker_area")
                .and_then(Value::bool)
                .unwrap_or(false),
            ellipse: map.get("ellipse").and_then(Value::bool).unwrap_or(false),
            filled: map.get("filled").and_then(Value::bool).unwrap_or(false),
            text_style: map
                .get("text_style")
                .and_then(Value::str)
                .unwrap_or("Plain")
                .to_owned(),
            // Older files have none; bad entries are skipped.
            recent_colors: map
                .get("recent_colors")
                .and_then(Value::str)
                .map(|s| {
                    s.split(',')
                        .filter_map(|c| parse_hex_color(c.trim()))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    pub fn load() -> Option<Self> {
        Self::from_text(&std::fs::read_to_string(state_path()).ok()?)
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&state_path(), &self.to_text())
    }
}

/// "#RRGGBB" or "#RRGGBBAA".
fn parse_hex_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if hex.len() == 8 { byte(6)? } else { 255 },
    ])
}

fn hex_color([r, g, b, a]: [u8; 4]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

// ---------- files ----------

/// `%APPDATA%\Pixtack` (Windows) or `~/.config/pixtack`.
pub fn config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Pixtack");
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.unwrap_or_else(std::env::temp_dir).join("pixtack")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.toml")
}

fn state_path() -> PathBuf {
    config_dir().join("state.toml")
}

/// Pictures\Pixtack (following a Pictures folder moved to OneDrive etc.).
pub fn default_save_dir() -> PathBuf {
    pictures_dir().join("Pixtack")
}

#[cfg(windows)]
fn pictures_dir() -> PathBuf {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath};
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    let ok =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, 0, std::ptr::null_mut(), &mut raw) } == 0;
    let mut path = None;
    if ok && !raw.is_null() {
        let len = (0..).take_while(|&i| unsafe { *raw.add(i) } != 0).count();
        let wide = unsafe { std::slice::from_raw_parts(raw, len) };
        path = Some(PathBuf::from(String::from_utf16_lossy(wide)));
    }
    unsafe { CoTaskMemFree(raw as *const _) };
    path.unwrap_or_else(home_pictures)
}

#[cfg(not(windows))]
fn pictures_dir() -> PathBuf {
    home_pictures()
}

fn home_pictures() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Pictures")
}

/// Write via a temp file and a rename, so a crash never leaves half a file.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

// ---------- hotkeys ----------

/// A key plus modifiers, written like "F1" or "Ctrl+Shift+A". No key = no hotkey.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Canonical key name ("A", "7", "F1", "PageUp"...), or "" for none.
    pub key: String,
}

/// Keys a hotkey can use, besides A–Z, 0–9 and F1–F24.
const NAMED_KEYS: [&str; 11] = [
    "Insert",
    "Delete",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Space",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
];

impl Hotkey {
    pub fn key(name: &str) -> Self {
        Hotkey {
            key: name.to_owned(),
            ..Default::default()
        }
    }

    pub fn is_none(&self) -> bool {
        self.key.is_empty()
    }

    /// Parse "Ctrl+Shift+A"; "" means no hotkey. None if it isn't valid.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return Some(Hotkey::default());
        }
        let mut hk = Hotkey::default();
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (key, mods) = parts.split_last()?;
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hk.ctrl = true,
                "alt" => hk.alt = true,
                "shift" => hk.shift = true,
                "win" | "super" | "meta" => hk.win = true,
                _ => return None,
            }
        }
        hk.key = canonical_key(key)?;
        Some(hk)
    }

    /// Letters, digits, Space and arrows alone would block normal typing.
    pub fn needs_modifier(&self) -> bool {
        let plain = !(self.ctrl || self.alt || self.win);
        let typing_key =
            self.key.len() == 1 || self.key == "Space" || self.key.starts_with("Arrow");
        plain && typing_key && !self.is_none()
    }

    /// From a key press in an egui window (the Settings window's "Change").
    pub fn from_egui(key: eframe::egui::Key, m: eframe::egui::Modifiers) -> Option<Self> {
        Some(Hotkey {
            ctrl: m.ctrl,
            alt: m.alt,
            shift: m.shift,
            win: false, // egui never sees the Windows key; Windows reserves most Win+ keys anyway
            key: canonical_key(key.name())?,
        })
    }

    /// Whether this hotkey was just pressed in an egui window.
    pub fn pressed_in(&self, i: &eframe::egui::InputState) -> bool {
        let Some(key) = eframe::egui::Key::from_name(&self.key) else {
            return false;
        };
        let m = i.modifiers;
        !self.is_none()
            && i.key_pressed(key)
            && m.ctrl == self.ctrl
            && m.alt == self.alt
            && m.shift == self.shift
    }

    /// The hotkey for `global_hotkey` (None for no hotkey).
    #[cfg(not(target_os = "macos"))]
    pub fn to_global(&self) -> Option<global_hotkey::hotkey::HotKey> {
        use global_hotkey::hotkey::{HotKey, Modifiers};
        let mut mods = Modifiers::empty();
        mods.set(Modifiers::CONTROL, self.ctrl);
        mods.set(Modifiers::ALT, self.alt);
        mods.set(Modifiers::SHIFT, self.shift);
        mods.set(Modifiers::SUPER, self.win);
        let code = key_code(&self.key)?;
        Some(HotKey::new((!mods.is_empty()).then_some(mods), code))
    }
}

impl std::fmt::Display for Hotkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_none() {
            return Ok(());
        }
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.win, "Win+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// "a" → "A", "f1" → "F1", "pageup" → "PageUp"; None for unsupported keys.
fn canonical_key(name: &str) -> Option<String> {
    let name = name.trim();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return c
            .is_ascii_alphanumeric()
            .then(|| c.to_ascii_uppercase().to_string());
    }
    if let Some(n) = name
        .strip_prefix(['F', 'f'])
        .and_then(|n| n.parse::<u8>().ok())
    {
        return (1..=24).contains(&n).then(|| format!("F{n}"));
    }
    NAMED_KEYS
        .iter()
        .find(|k| k.eq_ignore_ascii_case(name))
        .map(|k| k.to_string())
}

#[cfg(not(target_os = "macos"))]
fn key_code(key: &str) -> Option<global_hotkey::hotkey::Code> {
    use global_hotkey::hotkey::Code::*;
    const LETTERS: [global_hotkey::hotkey::Code; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [global_hotkey::hotkey::Code; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    const FKEYS: [global_hotkey::hotkey::Code; 24] = [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
        F21, F22, F23, F24,
    ];
    let c = key.chars().next()?;
    Some(match key {
        _ if key.len() == 1 && c.is_ascii_uppercase() => LETTERS[(c as u8 - b'A') as usize],
        _ if key.len() == 1 && c.is_ascii_digit() => DIGITS[(c as u8 - b'0') as usize],
        _ if key.starts_with('F') && key.len() > 1 => {
            FKEYS[key[1..].parse::<usize>().ok()?.checked_sub(1)?]
        }
        "Insert" => Insert,
        "Delete" => Delete,
        "Home" => Home,
        "End" => End,
        "PageUp" => PageUp,
        "PageDown" => PageDown,
        "Space" => Space,
        "ArrowUp" => ArrowUp,
        "ArrowDown" => ArrowDown,
        "ArrowLeft" => ArrowLeft,
        "ArrowRight" => ArrowRight,
        _ => return None,
    })
}

// ---------- the key = value format ----------

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Bool(bool),
    Int(i64),
    Float(f64),
}

impl Value {
    fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn float(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    fn to_text(&self) -> String {
        match self {
            Value::Str(s) => {
                let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{escaped}\"")
            }
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
        }
    }

    fn from_text(t: &str) -> Option<Value> {
        let t = t.trim();
        if let Some(inner) = t.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next()? {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        other => out.push(other), // \\ and \"
                    }
                } else {
                    out.push(c);
                }
            }
            return Some(Value::Str(out));
        }
        match t {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => t.parse::<i64>().map(Value::Int).ok().or_else(|| {
                t.parse::<f64>()
                    .ok()
                    .filter(|f| f.is_finite())
                    .map(Value::Float)
            }),
        }
    }
}

/// `key = value` lines; `#` starts a comment line. Bad lines are skipped.
fn parse(text: &str) -> HashMap<String, Value> {
    // Notepad and PowerShell may start UTF-8 files with a byte-order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_owned(), Value::from_text(v)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = Settings {
            capture_hotkey: Hotkey::parse("Ctrl+Shift+A").unwrap(),
            pin_hotkey: Hotkey::default(),
            history_hotkey: Hotkey::parse("Alt+H").unwrap(),
            save_folder: r#"C:\Users\Me "Quoted"\Pictures"#.into(),
            save_without_asking: true,
            format: Format::Jpg,
            jpg_quality: 75,
            start_with_windows: false,
            remember_tool: false,
            pin_border: false,
            check_updates: false,
            keep_history: false,
            history_limit: 20,
        };
        assert_eq!(Settings::from_text(&s.to_text()), s);
    }

    #[test]
    fn missing_broken_and_unknown_values_fall_back_to_defaults() {
        assert_eq!(Settings::from_text(""), Settings::default());
        let s = Settings::from_text(
            "capture_hotkey = \"Ctrl+Banana\"\nformat = 7\njpg_quality = 500\n\
             future_option = \"x\"\nthis line is junk\nsave_without_asking = yes\n\
             remember_tool = false\n",
        );
        assert_eq!(s.capture_hotkey, Hotkey::key("F1"));
        assert_eq!(s.format, Format::Png);
        assert_eq!(s.jpg_quality, 100);
        assert!(!s.save_without_asking);
        assert!(!s.remember_tool);
        assert_eq!(
            Settings::load_from(Path::new("Z:/no/such/file.toml")),
            Settings::default()
        );
    }

    #[test]
    fn a_byte_order_mark_doesnt_hide_the_first_setting() {
        let s = Settings::from_text(
            "\u{feff}capture_hotkey = \"Ctrl+Shift+F9\"\r\npin_hotkey = \"F10\"\r\n",
        );
        assert_eq!(s.capture_hotkey.to_string(), "Ctrl+Shift+F9");
        assert_eq!(s.pin_hotkey.to_string(), "F10");
    }

    #[test]
    fn hotkeys_parse_and_print() {
        for text in [
            "F1",
            "Ctrl+Shift+A",
            "Alt+F12",
            "Ctrl+Alt+Shift+Win+7",
            "Ctrl+PageUp",
            "",
        ] {
            assert_eq!(Hotkey::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(
            Hotkey::parse(" ctrl + shift + a ").unwrap().to_string(),
            "Ctrl+Shift+A"
        );
        assert_eq!(Hotkey::parse("f3").unwrap(), Hotkey::key("F3"));
        for junk in ["Ctrl+", "Hyper+A", "F25", "Ctrl+Banana", "+"] {
            assert_eq!(Hotkey::parse(junk), None, "{junk}");
        }
    }

    #[test]
    fn typing_keys_need_a_modifier() {
        assert!(Hotkey::parse("A").unwrap().needs_modifier());
        assert!(Hotkey::parse("Shift+5").unwrap().needs_modifier());
        assert!(!Hotkey::parse("Ctrl+A").unwrap().needs_modifier());
        assert!(!Hotkey::parse("F1").unwrap().needs_modifier());
        assert!(!Hotkey::default().needs_modifier());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn hotkeys_convert_for_registering() {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};
        assert_eq!(
            Hotkey::key("F1").to_global(),
            Some(HotKey::new(None, Code::F1))
        );
        assert_eq!(
            Hotkey::parse("Ctrl+Shift+A").unwrap().to_global(),
            Some(HotKey::new(
                Some(Modifiers::CONTROL | Modifiers::SHIFT),
                Code::KeyA
            ))
        );
        assert_eq!(
            Hotkey::key("7").to_global(),
            Some(HotKey::new(None, Code::Digit7))
        );
        assert_eq!(
            Hotkey::key("F24").to_global(),
            Some(HotKey::new(None, Code::F24))
        );
        assert_eq!(Hotkey::default().to_global(), None);
    }

    #[test]
    fn state_round_trip_and_bad_state() {
        let st = State {
            tool: "Eraser".into(),
            color: [255, 40, 40, 255],
            width: 4.5,
            eraser_area: true,
            marker_area: true,
            ellipse: true,
            filled: true,
            text_style: "Box".into(),
            recent_colors: vec![[1, 2, 3, 255], [200, 100, 50, 255]],
        };
        assert_eq!(State::from_text(&st.to_text()), Some(st));
        // Files from 0.1.x have no recent colors; bad ones are skipped.
        let old = State::from_text("tool = \"Pen\"\ncolor = \"#FF0000\"\nwidth = 3").unwrap();
        assert!(old.recent_colors.is_empty());
        assert_eq!(old.text_style, "Plain");
        let bad = "tool = \"Pen\"\ncolor = \"#FF0000\"\nwidth = 3\nrecent_colors = \"#12,#00FF00\"";
        assert_eq!(
            State::from_text(bad).unwrap().recent_colors,
            vec![[0, 255, 0, 255]]
        );
        assert_eq!(
            State::from_text("tool = \"Pen\"\ncolor = \"nonsense\"\nwidth = 3"),
            None
        );
        assert_eq!(State::from_text(""), None);
    }

    #[test]
    fn files_are_written_whole() {
        let dir =
            std::env::temp_dir().join(format!("pixtack-settings-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let s = Settings {
            jpg_quality: 42,
            ..Default::default()
        };
        write_atomic(&path, &s.to_text()).unwrap();
        assert_eq!(Settings::load_from(&path).jpg_quality, 42);
        assert!(!path.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn default_save_folder_is_pictures_pixtack() {
        let d = Settings::default().save_dir();
        assert!(d.ends_with("Pixtack"), "{d:?}");
        let custom = Settings {
            save_folder: r"D:\Shots ".into(),
            ..Default::default()
        };
        assert_eq!(custom.save_dir(), PathBuf::from(r"D:\Shots"));
    }
}
