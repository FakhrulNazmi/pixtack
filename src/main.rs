// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Plain index loops and chunks_exact(4) over RGBA pixels read better here.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]

mod editor;
mod history;
mod hotkey;
mod icon;
mod log;
mod ocr;
mod output;
mod pin;
mod qr;
mod raster;
mod scroll;
mod settings;
mod settings_window;
mod trim;
mod update;
mod welcome;
mod win;

use anyhow::{anyhow, Result};

const USAGE: &str = "\
Pixtack — screenshot, annotate, pin

USAGE:
    pixtack                 start in the background with a tray icon (same as `pixtack daemon`)
    pixtack daemon          stay in the background: F1 = capture, F3 = pin clipboard
                            (hotkeys can be changed in Settings)
    pixtack capture         take one screenshot now and open the editor
    pixtack pin <file.png> [x y]  pin an image on top of all windows (optionally at x, y)
    pixtack pin-clipboard   pin whatever is on the clipboard (image, text or color)
    pixtack settings        open the Settings window
    pixtack history         open the Recent captures window
";

fn main() -> Result<()> {
    // Use real pixel coordinates on every monitor (mouse, monitors, windows),
    // before anything else asks Windows for them.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();
    let command = args.get(1).map_or("daemon", String::as_str);
    log::init(command);
    let result = run(command, &args);
    if let Err(e) = &result {
        // Release builds have no console: log it and say so.
        log::alert(&format!("Pixtack couldn't {}:\n\n{e:#}", doing(command)));
    }
    result
}

/// What a command was doing, for "Pixtack couldn't …".
fn doing(command: &str) -> &'static str {
    match command {
        "capture" => "finish the screenshot",
        "pin" => "pin the image",
        "pin-clipboard" => "pin the clipboard",
        "scroll" => "finish the scrolling capture",
        "edit" => "open the editor",
        "settings" => "open Settings",
        "history" => "open Recent captures",
        "welcome" => "show the welcome window",
        "update" => "show the update window",
        _ => "start",
    }
}

fn run(command: &str, args: &[String]) -> Result<()> {
    match command {
        // Double-clicking the exe starts the background mode (tray icon, F1/F3).
        "daemon" => hotkey::run(),
        "capture" => editor::run(),
        "pin-clipboard" => pin::run_from_clipboard(),
        "scroll" => scroll::run(&args[2..]),
        "edit" => editor::run_edit(&args[2..]),
        "settings" => settings_window::run(),
        "history" => history::run(),
        "welcome" => welcome::run_welcome(),
        "update" => welcome::run_update(args.get(2).map_or("", String::as_str)),
        "pin" => {
            let path = args
                .get(2)
                .ok_or_else(|| anyhow!("usage: pixtack pin <image.png>"))?;
            let at = match (args.get(3), args.get(4)) {
                (Some(x), Some(y)) => x.parse().ok().zip(y.parse().ok()),
                _ => None,
            };
            pin::run_from_file(path, at)
        }
        _ => {
            eprint!("{USAGE}");
            Ok(())
        }
    }
}
