//! `pixtack daemon`: sit in the background and open the editor on the capture
//! hotkey (F1 by default). Each capture runs as its own process, which keeps the
//! daemon tiny and sidesteps "only one event loop per process" limits.
//! On Windows it also shows a tray icon: Capture, Pin clipboard, Settings…,
//! Restart, Quit. Hotkeys come from the settings and are reloaded when they change.

use crate::settings::Settings;
use anyhow::Result;
#[cfg(not(target_os = "macos"))]
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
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

/// Starts editors, pins and the Settings window as separate processes.
#[cfg(not(target_os = "macos"))]
struct Launcher {
    exe: std::path::PathBuf,
    running: Option<Child>,
    settings_window: Option<Child>,
    history_window: Option<Child>,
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
            Err(e) => crate::log::error!("could not start capture: {e}"),
        }
    }

    fn pin_clipboard(&mut self) {
        // In the editor, the pin hotkey pins the current selection: the hotkey
        // never reaches the editor's window, so tell the editor directly.
        if self.editor_open() {
            crate::editor::request_pin();
            return;
        }
        // Each pin is its own window, so several can be open at once.
        if let Err(e) = Command::new(&self.exe).arg("pin-clipboard").spawn() {
            crate::log::error!("could not pin clipboard: {e}");
        }
    }

    /// Open the Recent captures window, or bring it forward if it's open.
    fn history(&mut self) {
        let open = self
            .history_window
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
        if open {
            #[cfg(windows)]
            bring_to_front(crate::history::TITLE);
            return;
        }
        match Command::new(&self.exe).arg("history").spawn() {
            Ok(child) => self.history_window = Some(child),
            Err(e) => crate::log::error!("could not open recent captures: {e}"),
        }
    }

    #[cfg(windows)]
    fn settings_open(&mut self) -> bool {
        self.settings_window
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }
}

/// The hotkeys currently registered.
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct Registered {
    capture: Option<HotKey>,
    pin: Option<HotKey>,
    history: Option<HotKey>,
}

#[cfg(not(target_os = "macos"))]
impl Registered {
    /// Register the settings' hotkeys. `retry`: after a restart the old daemon
    /// may still be letting go of them, so try for a couple of seconds.
    fn register(manager: &GlobalHotKeyManager, s: &Settings, retry: bool) -> Self {
        let one = |hk: &crate::settings::Hotkey| {
            let key = hk.to_global()?;
            let mut tries = 0;
            loop {
                match manager.register(key) {
                    Ok(()) => return Some(key),
                    Err(_) if retry && tries < 20 => {
                        tries += 1;
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    Err(e) => {
                        crate::log::error!("could not register {hk}: {e}");
                        return None;
                    }
                }
            }
        };
        let capture = one(&s.capture_hotkey);
        // The same key twice can't be registered; capture wins.
        let pin = if s.pin_hotkey == s.capture_hotkey {
            None
        } else {
            one(&s.pin_hotkey)
        };
        let history = if s.history_hotkey == s.capture_hotkey || s.history_hotkey == s.pin_hotkey {
            None
        } else {
            one(&s.history_hotkey)
        };
        Registered {
            capture,
            pin,
            history,
        }
    }

    /// Say which wanted hotkeys couldn't be registered (another app holds them).
    fn report_missing(&self, s: &Settings) {
        let missing: Vec<String> = [
            (&s.capture_hotkey, self.capture.is_some(), "Capture"),
            (&s.pin_hotkey, self.pin.is_some(), "Pin clipboard"),
            (&s.history_hotkey, self.history.is_some(), "Recent captures"),
        ]
        .into_iter()
        .filter(|(hk, ok, _)| !hk.is_none() && !ok)
        .map(|(hk, _, name)| format!("{hk} ({name})"))
        .collect();
        if !missing.is_empty() {
            crate::log::alert_later(format!(
                "These hotkeys are used by another app, so Pixtack can't use them:\n\n{}\n\n\
                 Choose others in Settings (right-click the tray icon).",
                missing.join("\n")
            ));
        }
    }

    fn unregister(&mut self, manager: &GlobalHotKeyManager) {
        for key in [self.capture.take(), self.pin.take(), self.history.take()]
            .into_iter()
            .flatten()
        {
            let _ = manager.unregister(key);
        }
    }
}

/// When the settings file was last changed (None if there's none).
#[cfg(windows)]
fn settings_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::settings::settings_path())
        .and_then(|m| m.modified())
        .ok()
}

#[cfg(not(target_os = "macos"))]
pub fn run() -> Result<()> {
    let manager = GlobalHotKeyManager::new()?;
    // First run: no settings file yet. Write the defaults (so this happens once)
    // and, once the tray icon is up, say hello.
    let settings_file = crate::settings::settings_path();
    let first_run = !settings_file.exists();
    if first_run {
        if let Some(dir) = settings_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = Settings::default().save_to(&settings_file) {
            crate::log::error!("could not write the first settings: {e}");
        }
    }
    #[allow(unused_mut)] // reloaded on Windows
    let mut settings = Settings::load();
    let mut keys = Registered::register(&manager, &settings, true);
    keys.report_missing(&settings);
    #[cfg(windows)]
    startup::apply(settings.start_with_windows);
    println!(
        "Pixtack is running. {} = capture, {} = pin clipboard.",
        settings.capture_hotkey, settings.pin_hotkey
    );

    let mut launcher = Launcher {
        exe: std::env::current_exe()?,
        running: None,
        settings_window: None,
        history_window: None,
    };
    let on_hotkey = |launcher: &mut Launcher, keys: &Registered, ev: GlobalHotKeyEvent| {
        if ev.state != HotKeyState::Pressed {
            return;
        }
        if keys.capture.is_some_and(|k| k.id() == ev.id) {
            launcher.capture();
        } else if keys.pin.is_some_and(|k| k.id() == ev.id) {
            launcher.pin_clipboard();
        } else if keys.history.is_some_and(|k| k.id() == ev.id) {
            launcher.history();
        }
    };
    let rx = GlobalHotKeyEvent::receiver();

    #[cfg(windows)]
    {
        use crate::settings::Hotkey;
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, PostQuitMessage, SetTimer, TranslateMessage, MSG,
        };

        let mut mtime = settings_mtime();
        // "Capture\tF1": the text after the tab is shown right-aligned as the key.
        let label = |name: &str, hk: &Hotkey| {
            if hk.is_none() {
                name.to_owned()
            } else {
                format!("{name}\t{hk}")
            }
        };
        let tooltip = |s: &Settings| {
            let parts: Vec<String> = [
                (&s.capture_hotkey, "capture"),
                (&s.pin_hotkey, "pin clipboard"),
            ]
            .into_iter()
            .filter(|(hk, _)| !hk.is_none())
            .map(|(hk, name)| format!("{hk} {name}"))
            .collect();
            if parts.is_empty() {
                "Pixtack".to_owned()
            } else {
                format!("Pixtack: {}", parts.join(", "))
            }
        };

        let capture_item = MenuItem::new(label("Capture", &settings.capture_hotkey), true, None);
        let pin_item = MenuItem::new(label("Pin clipboard", &settings.pin_hotkey), true, None);
        let history_item = MenuItem::new(
            label("Recent captures…", &settings.history_hotkey),
            true,
            None,
        );
        let settings_item = MenuItem::new("Settings…", true, None);
        let restart_item = MenuItem::new("Restart", true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &capture_item,
            &pin_item,
            &history_item,
            &PredefinedMenuItem::separator(),
            &settings_item,
            &restart_item,
            &quit_item,
        ])?;
        let tray = TrayIconBuilder::new()
            .with_icon(tray_image()?)
            .with_tooltip(tooltip(&settings))
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(false)
            .build()?;

        if first_run {
            if let Err(e) = Command::new(&launcher.exe).arg("welcome").spawn() {
                crate::log::error!("could not show the welcome window: {e}");
            }
        }
        // A newer version: an item at the top of the menu, and once per version
        // a small window saying so.
        let updates = crate::update::watch();
        let update_item = MenuItem::new("", true, None);
        let mut update_tag: Option<String> = None;

        let menu_rx = MenuEvent::receiver();
        let tray_rx = TrayIconEvent::receiver();
        let mut restart = false;
        // Wake up twice a second to notice the Settings window closing or the
        // settings file changing.
        unsafe { SetTimer(std::ptr::null_mut(), 0, 500, None) };
        let mut paused = false;

        // Hotkeys, the tray and the timer all arrive as window messages, so pump them.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while let Ok(ev) = rx.try_recv() {
                on_hotkey(&mut launcher, &keys, ev);
            }
            while let Ok(tag) = updates.try_recv() {
                let version = tag.trim_start_matches('v');
                update_item.set_text(format!("Update available: {version}…"));
                if update_tag.is_none() {
                    let _ = menu.insert(&update_item, 0);
                    let _ = menu.insert(&PredefinedMenuItem::separator(), 1);
                }
                let _ =
                    tray.set_tooltip(Some(format!("{} (update available)", tooltip(&settings))));
                if crate::update::first_time(&tag) {
                    let _ = Command::new(&launcher.exe).arg("update").arg(&tag).spawn();
                }
                update_tag = Some(tag);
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
                if ev.id == *update_item.id() {
                    if let Some(tag) = &update_tag {
                        crate::update::open_url(&crate::update::release_page(tag));
                    }
                } else if ev.id == *capture_item.id() {
                    launcher.capture();
                } else if ev.id == *pin_item.id() {
                    launcher.pin_clipboard();
                } else if ev.id == *history_item.id() {
                    launcher.history();
                } else if ev.id == *settings_item.id() {
                    if launcher.settings_open() {
                        bring_to_front(crate::settings_window::TITLE);
                    } else {
                        // Let go of the hotkeys while it's open, so pressing them
                        // in "Change" reaches the window instead of capturing.
                        keys.unregister(&manager);
                        paused = true;
                        match Command::new(&launcher.exe).arg("settings").spawn() {
                            Ok(child) => launcher.settings_window = Some(child),
                            Err(e) => crate::log::error!("could not open settings: {e}"),
                        }
                    }
                } else if ev.id == *restart_item.id() || ev.id == *quit_item.id() {
                    restart = ev.id == *restart_item.id();
                    unsafe { PostQuitMessage(0) };
                }
            }

            // Settings window closed, or the file changed: reload and re-register.
            let window_closed = paused && !launcher.settings_open();
            if window_closed || (!paused && settings_mtime() != mtime) {
                paused = false;
                mtime = settings_mtime();
                let old = std::mem::replace(&mut settings, Settings::load());
                keys.unregister(&manager);
                keys = Registered::register(&manager, &settings, false);
                keys.report_missing(&settings);
                capture_item.set_text(label("Capture", &settings.capture_hotkey));
                pin_item.set_text(label("Pin clipboard", &settings.pin_hotkey));
                history_item.set_text(label("Recent captures…", &settings.history_hotkey));
                let mut tip = tooltip(&settings);
                if update_tag.is_some() {
                    tip.push_str(" (update available)");
                }
                let _ = tray.set_tooltip(Some(tip));
                if old.start_with_windows != settings.start_with_windows {
                    startup::apply(settings.start_with_windows);
                }
            }
        }

        // Free the icon and hotkeys first so the new daemon can take them.
        keys.unregister(&manager);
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
            on_hotkey(&mut launcher, &keys, ev);
        }
        keys.unregister(&manager);
        drop(manager);
        Ok(())
    }
}

/// Show an already open window of ours (by title) instead of opening a second one.
#[cfg(windows)]
fn bring_to_front(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

/// "Start Pixtack when Windows starts": a value under the registry's Run key.
#[cfg(windows)]
pub mod startup {
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Pixtack";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// What goes in the Run value: the exe, quoted (paths often have spaces).
    pub fn command(exe: &std::path::Path) -> String {
        format!("\"{}\" daemon", exe.display())
    }

    /// Add or remove the Run value. While on, it's rewritten at every start,
    /// so it follows the exe if the folder was moved.
    pub fn apply(on: bool) {
        let (key, name) = (wide(RUN), wide(NAME));
        unsafe {
            if on {
                let Ok(exe) = std::env::current_exe() else {
                    return;
                };
                let data = wide(&command(&exe));
                let r = RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    data.as_ptr() as *const _,
                    (data.len() * 2) as u32,
                );
                if r != 0 {
                    crate::log::alert_later(format!(
                        "Pixtack couldn't turn on \"Start with Windows\" (registry error {r})."
                    ));
                }
            } else {
                // Not there is fine too.
                RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
            }
        }
    }

    #[cfg(test)]
    #[test]
    fn run_command_quotes_the_path() {
        let exe = std::path::Path::new(r"C:\My Apps\pixtack.exe");
        assert_eq!(command(exe), r#""C:\My Apps\pixtack.exe" daemon"#);
    }
}

/// The tray icon: the app icon (white pin on a blue square), see `icon.rs`.
#[cfg(windows)]
fn tray_image() -> Result<tray_icon::Icon> {
    const N: u32 = 32;
    Ok(tray_icon::Icon::from_rgba(crate::icon::app_rgba(N), N, N)?)
}
