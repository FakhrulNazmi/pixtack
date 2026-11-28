// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod editor;
mod hotkey;
mod output;
mod pin;
mod raster;
mod scroll;

use anyhow::{anyhow, Result};

const USAGE: &str = "\
snip — screenshot, annotate, pin

USAGE:
    snip                 start in the background with a tray icon (same as `snip daemon`)
    snip daemon          stay in the background: F1 = capture, F3 = pin clipboard
    snip capture         take one screenshot now and open the editor
    snip pin <file.png> [x y]  pin an image on top of all windows (optionally at x, y)
    snip pin-clipboard   pin whatever is on the clipboard (image, text or color)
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
    match args.get(1).map(String::as_str) {
        // Double-clicking the exe starts the background mode (tray icon, F1/F3).
        None | Some("daemon") => hotkey::run(),
        Some("capture") => editor::run(),
        Some("pin-clipboard") => pin::run_from_clipboard(),
        Some("scroll") => scroll::run(&args[2..]),
        Some("edit") => editor::run_edit(&args[2..]),
        Some("pin") => {
            let path = args
                .get(2)
                .ok_or_else(|| anyhow!("usage: snip pin <image.png>"))?;
            let at = match (args.get(3), args.get(4)) {
                (Some(x), Some(y)) => x.parse().ok().zip(y.parse().ok()),
                _ => None,
            };
            pin::run_from_file(path, at)
        }
        Some(_) => {
            eprint!("{USAGE}");
            Ok(())
        }
    }
}
