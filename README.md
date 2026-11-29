# Pixtack — a Snipaste-style screenshot tool in Rust

Capture a region, mark it up, then copy, save or pin it on top of your other windows.
Also: scrolling capture of long pages, pinning the clipboard, and re-editing pins.

## Quick start (Windows)

Double-click `pixtack.exe`. A blue tray icon appears near the clock (look under the **^**
arrow if Windows hides it). Pixtack now waits in the background:

- **F1**: take a screenshot
- **F3**: pin whatever is on the clipboard (or, inside the editor, pin the selection)
- **Tray icon**: left-click = screenshot; right-click = Capture, Pin clipboard,
  Settings…, Restart, Quit

The hotkeys and more can be changed in [Settings](#settings).

The first time, Windows SmartScreen may say "Windows protected your PC" because the
exe isn't signed. Click **More info → Run anyway**.

## Build & run

```bash
cargo build --release            # → target/release/pixtack.exe
cargo run --release              # start in the background (tray icon, F1 / F3)
cargo run --release -- capture   # take one screenshot right now
```

On Windows the C runtime is built into the exe (`.cargo/config.toml`), so `pixtack.exe`
runs on its own on another PC with no installer. See [Sharing a test build](#sharing-a-test-build).

Linux needs a few system libraries first (Debian/Ubuntu):

```bash
sudo apt install libxcb1-dev libxrandr-dev libdbus-1-dev libpipewire-0.3-dev \
                 libwayland-dev libegl-dev libgtk-3-dev
```

### Commands

| Command | What it does |
|---|---|
| `pixtack` / `pixtack daemon` | stay in the background: F1 capture, F3 pin clipboard, tray icon (Windows) |
| `pixtack capture` | take one screenshot and open the editor |
| `pixtack pin <file.png> [x y]` | pin an image (optionally at x, y) |
| `pixtack pin-clipboard` | pin the clipboard (image, color code or text) |
| `pixtack settings` | open the Settings window |

## Controls

**Choosing what to capture**

| Action | Key / mouse |
|---|---|
| Pick a monitor | move the mouse to it before pressing F1 |
| Capture a window | hover to highlight it, click to take it (empty desktop = whole screen) |
| Select region | drag |
| Color picker | magnifier follows the cursor; **C** copies the color, **Shift** switches HEX / RGB |
| Cancel | Esc or right-click |

**Editing** (after a region is chosen)

The drawing tools are in the bar under the selection. The action icons (undo, redo,
scroll, pin, save, copy text, cancel, copy) are in a column to the right of it. Hover an icon to
see its name and shortcut.

| Action | Key / mouse |
|---|---|
| Resize region | drag the white squares on its edges/corners |
| Move region | **Move** tool (default), drag inside |
| Nudge region | arrow keys = 1 px, Shift+arrows = 10 px |
| Resize by pixel | Ctrl+arrows (Shift for 10 px) |
| Shapes | Rect / Line / Arrow / Pen / Marker, drag inside the region |
| Bend a line or arrow | drag the white dot in its middle |
| Move a mark | drag it (works with any tool; a dashed box shows what's under the mouse) |
| Delete / nudge a mark | click it, then Delete (or Backspace) / arrow keys |
| Edit existing text | **Text** tool, click the text |
| Text | **Text** tool, click and type; Enter = new line, Esc or click away to finish |
| Hide info | **Mosaic** or **Blur**, drag over the area (slider = strength) |
| Erase | **Eraser**, then pick a mode in the small bar under it: **Brush** (dot icon: drag over things; the circle shows its size, wheel = size) or **Area** (rectangle icon: drag a rectangle; everything inside goes). Wipes drawings and parts of mosaic/blur, back to the original screenshot. Only affects what was drawn before it; undo brings it back |
| Change size | mouse wheel (thickness, text size, eraser size, or mosaic/blur strength), also right after drawing |
| Resize / recolor a mark | the mark you just drew stays selected (blue dashed box); click any other mark to select it. Then the mouse wheel, size slider or color button change it. Click empty space to deselect |
| Color picker while editing | hold **Alt** to show the magnifier, Alt+C to copy |
| Undo / Redo | Ctrl+Z / Ctrl+Y (or Ctrl+Shift+Z); moves, bends, deletes and text edits too |
| Copy & close | Enter, Ctrl+C, or double-click |
| Save as PNG | Ctrl+S |
| Pin to screen | F3 |
| Copy the text in it (OCR) | **Text** icon (corners around a T), or Ctrl+T |
| Scrolling capture | **Scroll** icon (see below) |
| Cancel | Esc or right-click |

Clicking the active tool again switches back to **Move**.

**Copy text (OCR)** reads the selection as it looks now, so text under mosaic/blur stays
hidden. It uses Windows' built-in, offline OCR in the languages installed in Windows
(Settings → Time & language → Language & region). The text goes to the clipboard,
"Copied N lines" shows briefly and the editor closes. If nothing is found, the editor
stays open. Windows only.

**Scrolling capture**

Select the area, click the **Scroll** icon, then scroll the window yourself with the
mouse wheel. A small panel next to the area shows the size so far; finish with
Copy / Save / Pin (Enter = Copy, Esc = cancel).

- Fixed parts of a page (sticky header, sidebar, cookie bar) are recognised. A fixed
  footer is added once at the end. A fixed sidebar inside the selection will repeat down
  the image, so select only the part that scrolls for the cleanest result.
- "Too fast" means it lost track: scroll back up a little and it recovers.
- Only grows downward. Max height 16,000 px.

**Pinned image**

| Action | Key / mouse |
|---|---|
| Move | drag |
| Zoom | scroll wheel |
| Edit (annotate the pin) | right-click → **Edit**, or Ctrl+E |
| Copy text (OCR) | right-click → **Copy text**, or Ctrl+T |
| Copy / Save / Reset zoom / Close | right-click menu |
| Copy | Ctrl+C |
| Close | Esc or double-click |

**Edit** reopens the pin in the editor at the same spot, already selected. An image too
big for the screen (e.g. a scrolling capture) opens at real size on a dark background:
the **mouse wheel scrolls** it and **Ctrl + wheel** changes the tool size.

**F3 outside the editor**

Pins whatever is on the clipboard: an image as is, a color code (`#FF5733`,
`rgb(255, 87, 51)`) as a swatch, any other text as a small note.

## Settings

Tray icon → right-click → **Settings…**

| Setting | What it does |
|---|---|
| Hotkeys | Capture (F1) and Pin clipboard (F3). Click **Change**, press the new keys (e.g. Ctrl+Shift+A); Esc cancels, Backspace = no hotkey. Keys another app uses are refused. The pin key also pins the selection inside the editor |
| Folder | where saves go (default: Pictures\Pixtack) |
| Save without asking | Ctrl+S / Save icon saves straight into the folder as `Pixtack_<time>.png` and says where; otherwise the dialog opens in that folder |
| Format | PNG or JPG (with quality). The clipboard is always PNG |
| Start with Windows | starts Pixtack when you sign in (a `Pixtack` value under `HKCU\…\CurrentVersion\Run`, updated if the exe moves) |
| Remember the last tool | the editor opens with the last tool, color, size and eraser mode |

**Save** applies everything straight away, new hotkeys included; **Cancel** changes
nothing. The settings live in `%APPDATA%\Pixtack\settings.toml`, a plain text file you
can also edit (Pixtack picks up changes within a second). The editor's remembered
tool is in `state.toml` next to it.

## Download

Ready-made builds are on the [Releases page](https://github.com/FakhrulNazmi/pixtack/releases):
download `pixtack-<version>-windows-x64.zip`, unzip, and run `pixtack.exe`. Nothing to
install. `HOW-TO-TEST.txt` in the zip explains the basics.

## Making a release

1. Set `version` in `Cargo.toml` and add a `## <version>` section to
   [CHANGELOG.md](CHANGELOG.md) (it becomes the release notes).
2. Commit, then tag and push the tag: `git tag v0.1.0` and `git push origin v0.1.0`.
3. GitHub Actions (`.github/workflows/release.yml`) checks that the tag matches the
   version, runs the tests, builds, and publishes a Release with the zip (exe,
   HOW-TO-TEST, LICENSE, THIRD-PARTY.md) and its SHA-256 checksum.

Tags with a dash (`v0.2.0-rc.1`) become pre-releases, for trying things out.

The app icon is drawn in `src/icon.rs`. After changing it, regenerate
`assets/pixtack.ico` with `cargo test --bin pixtack write_app_icon -- --ignored` (a
test fails if the file and the code differ).

## Sharing a test build

To send someone a build without a release, zip `target/release/pixtack.exe` with
`dist/HOW-TO-TEST.txt`, `LICENSE` and `THIRD-PARTY.md` (after `cargo build --release`)
and send the zip (Google Drive, WhatsApp, USB stick...). The exe is a single file,
about 5.7 MB. The tester unzips it, double-clicks `pixtack.exe`, and follows the text
file.

Things testers may run into:
- **SmartScreen** ("Windows protected your PC"): More info → Run anyway. This shows for
  any unsigned exe; only a paid code-signing certificate removes it.
- **Antivirus**: some antivirus tools are suspicious of unsigned apps with global hotkeys
  and screen capture. Allowing the file fixes it.
- **Email filters** often block `.exe` attachments, even inside a zip. Use a file-sharing
  link instead.
- To quit: right-click the tray icon → Quit.

## Licence

Pixtack is free software: you can redistribute it and/or modify it under the terms of the
[GNU General Public License](LICENSE), version 3 or (at your option) any later version.
In short: anyone may use, share and change it, and anyone who shares a changed version
must share its source code under the same licence.

It's built on open-source Rust crates and fonts under their own (GPL-compatible) licences;
see [THIRD-PARTY.md](THIRD-PARTY.md). After changing dependencies, regenerate that file
with `python scripts/third_party.py`.

## How it's built

| File | Job |
|---|---|
| `main.rs` | commands, Windows DPI setup |
| `editor.rs` | full-screen overlay: selection, tools, magnifier, toolbars, pin editing, tall-image mode |
| `raster.rs` | burns annotations into the exported pixels; clipboard note/swatch images |
| `pin.rs` | borderless always-on-top image window, clipboard pinning |
| `output.rs` | clipboard, PNG save dialog, starting pins and the editor |
| `scroll.rs` | scrolling capture: control panel + stitching |
| `hotkey.rs` | background mode: F1 / F3 hotkeys, tray icon |

Crates: `eframe`/`egui` (UI), `xcap` (capture), `arboard` (clipboard), `rfd` (file dialog),
`image` (PNG), `global-hotkey` (F1/F3), `tray-icon` (tray, Windows), `device_query`
(mouse position, F3 inside the editor), `ab_glyph` (text in exported images).

Tests: `cargo test` (marks: hit-testing, moving, undo/redo, text re-editing).

Debugging scrolling capture: set `PIXTACK_SCROLL_DEBUG=<folder>` to save every frame, a log
of the stitcher's decisions and the stitched result.

## Known limits

- Multi-monitor: F1 captures the monitor the mouse is on (a selection can't span two
  monitors). With mixed display scaling, pins may land a few pixels off.
- Background mode works on Windows and Linux/X11; the tray icon is Windows only. On macOS
  (and Wayland), bind `pixtack capture` to a key in your system shortcut settings instead.
- Errors are written to `%APPDATA%\Pixtack\pixtack.log` (Settings → **Open log
  folder**); the ones you need to know about, like a failed save or a hotkey another
  app uses, also pop up a message.
- After rebuilding, use tray → **Restart** so the background process runs the new exe.
