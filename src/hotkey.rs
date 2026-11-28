//! `pixtack daemon`: sit in the background and open the editor on F1.
//! Each capture runs as its own process, which keeps the daemon tiny and
//! sidesteps "only one event loop per process" limits.
//! On Windows it also shows a tray icon: Capture, Pin clipboard, Restart, Quit.

use anyhow::Result;
#[cfg(not(target_os = "macos"))]
use global_hotkey::{
    hotkey::{Code, HotKey},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
#[cfg(not(target_os = "macos"))]
use std::process::{Child, Command};

#[cfg(target_os = "macos")]
pub fn run() -> Result<()> {
    eprintln!(
        "Daemon mode isn't supported on macOS yet (hotkeys need the app run loop).\n\
         Bind `pixtack capture` to a key with the Shortcuts app instead."
    );
    Ok(())
}

/// Starts editors and pins as separate processes.
#[cfg(not(target_os = "macos"))]
struct Launcher {
    exe: std::path::PathBuf,
    running: Option<Child>,
}

#[cfg(not(target_os = "macos"))]
impl Launcher {
    fn editor_open(&mut self) -> bool {
        self.running
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
            || crate::editor::editor_is_open()
    }

    fn capture(&mut self) {
        // Ignore while an editor is already open.
        if self.editor_open() {
            return;
        }
        match Command::new(&self.exe).arg("capture").spawn() {
            Ok(child) => self.running = Some(child),
            Err(e) => eprintln!("could not start capture: {e}"),
        }
    }

    fn pin_clipboard(&mut self) {
        // In the editor, F3 pins the current selection; the editor sees the
        // key itself, so don't also pin the clipboard.
        if self.editor_open() {
            return;
        }
        // Each pin is its own window, so several can be open at once.
        if let Err(e) = Command::new(&self.exe).arg("pin-clipboard").spawn() {
            eprintln!("could not pin clipboard: {e}");
        }
    }
}

/// Register a hotkey, retrying briefly: after a restart the old daemon may
/// still be letting go of it.
#[cfg(not(target_os = "macos"))]
fn register(manager: &GlobalHotKeyManager, key: HotKey) -> Result<()> {
    let mut tries = 0;
    loop {
        match manager.register(key) {
            Ok(()) => return Ok(()),
            Err(_) if tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn run() -> Result<()> {
    let manager = GlobalHotKeyManager::new()?;
    let capture_key = HotKey::new(None, Code::F1);
    register(&manager, capture_key)?;
    let pin_key = HotKey::new(None, Code::F3);
    register(&manager, pin_key)?;
    println!("Pixtack is running. F1 = capture, F3 = pin clipboard.");

    let mut launcher = Launcher {
        exe: std::env::current_exe()?,
        running: None,
    };
    let on_hotkey =|launcher: &mut Launcher, ev: GlobalHotKeyEvent| {
        if ev.state != HotKeyState::Pressed {
            return;
        }
        if ev.id == capture_key.id() {
            launcher.capture();
        } else if ev.id == pin_key.id() {
            launcher.pin_clipboard();
        }
    };
    let rx = GlobalHotKeyEvent::receiver();

    #[cfg(windows)]
    {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, PostQuitMessage, TranslateMessage, MSG,
        };

        let capture_item = MenuItem::new("Capture\tF1", true, None);
        let pin_item = MenuItem::new("Pin clipboard\tF3", true, None);
        let restart_item = MenuItem::new("Restart", true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &capture_item,
            &pin_item,
            &PredefinedMenuItem::separator(),
            &restart_item,
            &quit_item,
        ])?;
        let tray = TrayIconBuilder::new()
            .with_icon(tray_image()?)
            .with_tooltip("Pixtack: F1 capture, F3 pin clipboard")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let menu_rx = MenuEvent::receiver();
        let tray_rx = TrayIconEvent::receiver();
        let mut restart = false;

        // Hotkeys and the tray both arrive as window messages, so pump them.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while let Ok(ev) = rx.try_recv() {
                on_hotkey(&mut launcher, ev);
            }
            while let Ok(ev) = tray_rx.try_recv() {
                // Left click on the icon = capture (right click opens the menu).
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = ev
                {
                    launcher.capture();
                }
            }
            while let Ok(ev) = menu_rx.try_recv() {
                if ev.id == *capture_item.id() {
                    launcher.capture();
                } else if ev.id == *pin_item.id() {
                    launcher.pin_clipboard();
                } else if ev.id == *restart_item.id() || ev.id == *quit_item.id() {
                    restart = ev.id == *restart_item.id();
                    unsafe { PostQuitMessage(0) };
                }
            }
        }

        // Free the icon and hotkeys first so the new daemon can take them.
        drop(tray);
        drop(manager);
        if restart {
            Command::new(&launcher.exe).arg("daemon").spawn()?;
        }
        Ok(())
    }

    // Linux (X11): events arrive on a background thread; just block.
    #[cfg(not(windows))]
    {
        while let Ok(ev) = rx.recv() {
            on_hotkey(&mut launcher, ev);
        }
        drop(manager);
        Ok(())
    }
}

/// The tray icon, drawn in code: a blue rounded square with white crop corners.
#[cfg(windows)]
fn tray_image() -> Result<tray_icon::Icon> {
    const N: i32 = 32;
    let mut rgba = vec![0u8; (N * N * 4) as usize];
    let radius = 7;
    for y in 0..N {
        for x in 0..N {
            // Distance outside the rounded corner, if in a corner zone.
            let cx = x.clamp(radius, N - 1 - radius);
            let cy = y.clamp(radius, N - 1 - radius);
            let (dx, dy) = ((x - cx) as f32, (y - cy) as f32);
            if (dx * dx + dy * dy).sqrt() > radius as f32 {
                continue; // transparent
            }
            // Crop marks: an L in each corner, inset 7px, 3px thick, 8px long.
            let (ix, iy) = (x.min(N - 1 - x), y.min(N - 1 - y));
            let in_l = (7..15).contains(&ix) && (7..10).contains(&iy)
                || (7..10).contains(&ix) && (7..15).contains(&iy);
            let c = if in_l { [255, 255, 255] } else { [0, 174, 255] };
            let i = ((y * N + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Ok(tray_icon::Icon::from_rgba(rgba, N as u32, N as u32)?)
}
