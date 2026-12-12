//! Errors go to `%APPDATA%\Pixtack\pixtack.log` (release builds have no console),
//! and the ones the user should know about also pop up a message box.
//!
//! Every Pixtack process (daemon, capture, pins, settings) appends to the same file;
//! each line says which one: `2026-11-29 14:03:05 capture[1234] could not ...`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Past this size the log is renamed to `pixtack.old.log` and a new one starts.
const MAX_BYTES: u64 = 1024 * 1024;

static ROLE: OnceLock<String> = OnceLock::new();

/// Log an error (also printed to the console, if there is one).
macro_rules! error {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
pub(crate) use error;

pub fn path() -> PathBuf {
    crate::settings::config_dir().join("pixtack.log")
}

/// Call once at start: names this process in the log and logs crashes.
pub fn init(role: &str) {
    let _ = ROLE.set(role.to_owned());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("crashed: {info}"));
        // The daemon has no window to lose; for the others, say what happened.
        if ROLE.get().is_some_and(|r| r != "daemon") {
            show_box(&format!(
                "Pixtack stopped because of an error:\n\n{info}\n\nDetails are in {}",
                path().display()
            ));
        }
        default_hook(info);
    }));
}

/// Append one line to the log.
pub fn write(msg: &str) {
    eprintln!("{msg}");
    if cfg!(test) {
        return; // tests never touch the real log
    }
    let role = ROLE.get().map_or("pixtack", String::as_str);
    let _ = append(
        &path(),
        &format!("{} {role}[{}] {}", now(), std::process::id(), one_line(msg)),
    );
}

/// Log, and show a message box the user has to acknowledge.
pub fn alert(msg: &str) {
    write(msg);
    if !cfg!(test) {
        show_box(msg);
    }
}

/// Like `alert`, but doesn't wait for the box to be closed (for the daemon,
/// whose tray and hotkeys must keep working meanwhile).
pub fn alert_later(msg: String) {
    write(&msg);
    if !cfg!(test) {
        std::thread::spawn(move || show_box(&msg));
    }
}

/// Message-box text has blank lines; keep each log entry on one line.
fn one_line(msg: &str) -> String {
    msg.split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(path, path.with_file_name("pixtack.old.log"));
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    // One write per line, so lines from different processes don't interleave.
    f.write_all(format!("{line}\n").as_bytes())
}

#[cfg(windows)]
fn show_box(msg: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(msg), wide("Pixtack"));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
fn show_box(_msg: &str) {} // already printed by `write`

/// Local time as "2026-11-29 14:03:05".
#[cfg(windows)]
fn now() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(not(windows))]
fn now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("t={secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_lines_and_starts_over_when_too_big() {
        let dir = std::env::temp_dir().join(format!("pixtack-log-test-{}", std::process::id()));
        let path = dir.join("pixtack.log");
        append(&path, "first").unwrap();
        append(&path, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");

        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        append(&path, "after rotation").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after rotation\n");
        assert!(dir.join("pixtack.old.log").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn log_entries_are_one_line() {
        assert_eq!(
            one_line("Pixtack couldn't save:\n\nAccess is denied.\n"),
            "Pixtack couldn't save: | Access is denied."
        );
    }

    #[test]
    fn timestamps_look_like_dates() {
        let t = now();
        #[cfg(windows)]
        assert!(
            t.len() == 19 && t.as_bytes()[4] == b'-' && t.as_bytes()[13] == b':',
            "{t}"
        );
        #[cfg(not(windows))]
        assert!(t.starts_with("t="));
    }
}
