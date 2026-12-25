# Pixtack

Screenshot, mark up and pin images on top of your screen. Small, fast, free and open source.

[![Latest release](https://img.shields.io/github/v/release/FakhrulNazmi/pixtack)](https://github.com/FakhrulNazmi/pixtack/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/FakhrulNazmi/pixtack/total)](https://github.com/FakhrulNazmi/pixtack/releases)
[![Licence: GPL-3.0-or-later](https://img.shields.io/github/license/FakhrulNazmi/pixtack)](LICENSE)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-blue)

<p align="center">
  <img src="assets/demo.gif" alt="A settings page marked up step by step: email blurred, an arrow, a box, numbered steps 1 and 2" width="800">
  <br><sub>Marked up with Pixtack: blur, arrow, box, numbered steps and an ellipse.</sub>
</p>

Press **F1**, drag over what you want, and it's ready to copy, save, or **pin**: a pin
is the image in its own little always-on-top window, so you can keep a reference in
view while you work.

- **Capture** a region, a window or a whole screen, on any monitor, with a magnifier
  and color picker
- **Mark it up**: rectangles, ellipses, lines, arrows (straight or bent), pen, marker,
  text, **numbered steps** (1, 2, 3…), mosaic and blur to hide details, and an eraser
- **Change it afterwards**: move, resize, recolor or duplicate anything you drew, one
  shape or several at once
- **Pin** it to the screen, zoom it, move it, edit it again later
- **Scrolling capture** of long pages
- **Copy the text** out of a screenshot (OCR, offline), or **read a QR code** in it
- **Pin the clipboard**: an image, a color code as a swatch, or text as a note
- **Recent captures**: the last 50 are kept on your PC, to copy, pin, edit or save again
- A 2.9 MB download: one exe, no installer, starts instantly, no account, nothing about
  you sent anywhere (the only connection is an optional daily update check, see
  [PRIVACY.md](PRIVACY.md))

<!--
  SCREENSHOTS go here, 2 or 3 of them (for example: marking up with steps and arrows,
  a few pins on the desktop, the color picker). Save them in assets/, then add:
  <p align="center">
    <img src="assets/markup.png" alt="Marking up a screenshot" width="49%">
    <img src="assets/pins.png" alt="Pins on the desktop" width="49%">
  </p>
-->

## Why Pixtack

- **Open source** (GPL-3.0-or-later): read the code, build it yourself, or change it.
- **Private by design**: no account, no telemetry, no cloud. Even text recognition runs
  on your PC with Windows' own OCR. Nothing you capture leaves your computer unless you
  paste or save it somewhere.
- **Tiny and quick**: a 2.8 MB download, about 17 MB of memory while it waits in the
  background, and the capture overlay is up about 50 ms after you press F1.
- **Pins stay useful**: zoom and move them, copy their text, or right-click → Edit to
  reopen one in the editor and mark it up some more.
- **What it doesn't do (yet)**: screen recording, GIFs and uploading to sharing sites.
  If you need those, ShareX is a good open-source choice.

## Download

Get `pixtack-<version>-windows-x64.zip` from the
[Releases page](https://github.com/FakhrulNazmi/pixtack/releases), unzip it, and run
`pixtack.exe`. Nothing to install. Windows 10 or 11.

The first time, Windows SmartScreen may say "Windows protected your PC" because the
exe isn't signed. Click **More info → Run anyway**.

## Quick start

Double-click `pixtack.exe`. A blue tray icon with a pin appears near the clock (look
under the **^** arrow if Windows hides it). Pixtack now waits in the background:

- **F1**: take a screenshot
- **F3**: pin whatever is on the clipboard (or, inside the editor, pin the selection)
- **Ctrl+F1**: open Recent captures
- **Tray icon**: left-click = screenshot; right-click = Capture, Pin clipboard,
  Recent captures…, Settings…, Restart, Quit

The first time, a small welcome window shows these keys. Pixtack then starts when you
sign in to Windows; the hotkeys and more can be changed in [Settings](#settings).

## Controls

**Choosing what to capture**

| Action | Key / mouse |
|---|---|
| Several monitors | F1 covers all of them: select on any monitor, or across two |
| Capture a window | hover to highlight it, click to take it (empty desktop = that whole monitor) |
| Select region | drag |
| Color picker | magnifier follows the cursor; **C** copies the color, **Shift** switches HEX / RGB |
| Cancel | Esc or right-click |

**Editing** (after a region is chosen)

The drawing tools are in the bar under the selection. The action icons (undo, redo,
scroll, pin, save, copy text, cancel, copy) are in a column to the right of it. Hover an
icon to see its name and shortcut.

| Action | Key / mouse |
|---|---|
| Resize region (crop) | drag the white squares on its edges/corners; while marking up, this crops the image (Ctrl+Z undoes it) |
| Move region | **Move** tool (default), drag inside |
| Nudge region | arrow keys = 1 px, Shift+arrows = 10 px |
| Resize region by pixel | Ctrl+arrows (Shift for 10 px). With a box selected, Ctrl+arrows resize the box instead |
| Shapes | Shape (rectangle or ellipse, outline or filled: pick in the small bar under it) / Line / Arrow / Pen / Marker, drag inside the region |
| Zoom bubble | **Zoom** tool (magnifying glass): click a spot to show it twice as big in a round lens beside it, or drag from the spot to where the lens goes. The size slider / wheel sets the lens size |
| Numbered steps | **Numbered steps** tool (circle with a 1): click to drop 1, 2, 3…; drag to place it exactly. A new step is one higher than the highest so far |
| Squares, circles, straight lines | hold **Shift** while drawing a rectangle, ellipse, line or arrow (lines snap to 45°) |
| Bend a line or arrow | drag the white dot in its middle |
| Move one end of a line or arrow | select it, then drag the blue dot at that end (**Shift**: snap to 45°; a bend keeps its shape) |
| Resize a shape or text | select it, then drag the blue squares: a rectangle, ellipse, mosaic or blur has them on its corners and edges, text on its corners (bigger or smaller text). **Shift** on a corner keeps a square or circle |
| Move a mark | drag it (works with any tool; a dashed box shows what's under the mouse) |
| Delete / nudge a mark | click it, then Delete (or Backspace) / arrow keys |
| Select several marks | **Shift**+click marks, or **Shift**+drag a rectangle with the **Move** tool (selects what it touches); Ctrl+A selects all. Then drag, recolor, resize with the wheel, nudge or delete them together |
| Duplicate | Ctrl+D copies the selected marks a little down and right (a copied step gets the next number) |
| Edit existing text | **Text** tool, click the text |
| Text | **Text** tool, click and type; Enter = new line, Esc or click away to finish |
| Text style | the small bar under **Text**: plain, outlined, or on a box, so text stays readable on busy screenshots. Also changes the selected text |
| Highlight | **Marker**, then pick a mode in the small bar under it: **Freehand** (wave icon: follows the mouse) or **Area** (box icon: drag a box, it's covered in see-through colour) |
| Hide info | **Mosaic** or **Blur**, drag over the area (slider = strength) |
| Erase | **Eraser**, then pick a mode in the small bar under it: **Brush** (dot icon: drag over things; the circle shows its size, wheel = size) or **Area** (rectangle icon: drag a rectangle; everything inside goes). Wipes drawings and parts of mosaic/blur, back to the original screenshot. Only affects what was drawn before it; undo brings it back |
| Change size | mouse wheel (thickness, text size 13–200 pt, eraser size, or mosaic/blur strength), also right after drawing |
| Resize / recolor a mark | the mark you just drew stays selected (blue dashed box); click any other mark to select it. Then the mouse wheel, size slider or color button change it. Click empty space to deselect |
| Colors | click the color button: 10 ready colors in one click, your last 3 custom colors, and **Custom…** for any color |
| Color picker while editing | hold **Alt** to show the magnifier, Alt+C to copy |
| Undo / Redo | Ctrl+Z / Ctrl+Y (or Ctrl+Shift+Z); moves, bends, deletes, text edits and crops too |
| Copy & close | Enter, Ctrl+C, or double-click |
| Save (PNG or JPG) | Ctrl+S |
| Pin to screen | F3 |
| Copy the text in it (OCR) | **Text** icon (corners around a T), or Ctrl+T |
| Read a QR code | **QR** icon: copies what the QR code(s) in the selection say (a link, Wi-Fi details…), offline |
| Scrolling capture | **Scroll** icon (see below) |
| Cancel | Esc or right-click. With marks selected, the first Esc only deselects them |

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
| Hide or show the blue border | right-click → **Hide border** / **Show border** (this pin only) |
| Copy | Ctrl+C |
| Close | Esc or double-click |

On Windows the right-click menu is a normal Windows menu, so it shows in full even on
a small or zoomed-out pin, with each item's shortcut next to it.

**Edit** reopens the pin in the editor at the same spot, already selected. An image too
big for the screen (e.g. a scrolling capture) opens at real size on a dark background:
the **mouse wheel scrolls** it and **Ctrl + wheel** changes the tool size.

**F3 outside the editor**

Pins whatever is on the clipboard: an image as is, a color code (`#FF5733`,
`rgb(255, 87, 51)`) as a swatch, any other text as a small note.

**Recent captures**

Every capture you copy, save or pin (scrolling captures too) is also kept in
`%LOCALAPPDATA%\Pixtack\history`, the newest 50 by default. **Ctrl+F1** (or tray menu →
**Recent captures…**) shows them: click one to copy it, or **Pin**, **Edit**, **Save…**,
**Delete**. **Clear all** empties the history. Turn it off, or keep 20 or 100, in
Settings → History.

## Settings

Tray icon → right-click → **Settings…**

| Setting | What it does |
|---|---|
| Hotkeys | Capture (F1), Pin clipboard (F3) and Recent captures (Ctrl+F1). Click **Change**, press the new keys (e.g. Ctrl+Shift+A); Esc cancels, Backspace = no hotkey. Keys another app uses are refused. The pin key also pins the selection inside the editor |
| Folder | where saves go (default: Pictures\Pixtack) |
| Save without asking | Ctrl+S / Save icon saves straight into the folder as `Pixtack_<time>.png` and says where; otherwise the dialog opens in that folder |
| Format | PNG or JPG (with quality). The clipboard is always PNG |
| Start with Windows | starts Pixtack when you sign in (on by default; a `Pixtack` value under `HKCU\…\CurrentVersion\Run`, updated if the exe moves) |
| Remember the last tool | the editor opens with the last tool, color, size and eraser mode |
| Tell me when a new version is out | once a day, checks GitHub for the newest version number (nothing else is sent, see [PRIVACY.md](PRIVACY.md)). A newer one is announced once in a small window and stays in the tray menu as **Update available** |
| Keep recent captures | keeps your last captures (20, 50 or 100) in `%LOCALAPPDATA%\Pixtack\history` for **Recent captures…** in the tray menu (on by default). Turning it off keeps what's there; **Clear all** in that window deletes it |
| Blue outline around pins | new pins get a thin blue border (on by default). Untick it for borderless pins; right-click a pin to change just that one |

**Save** applies everything straight away, new hotkeys included; **Cancel** changes
nothing. The settings live in `%APPDATA%\Pixtack\settings.toml`, a plain text file you
can also edit (Pixtack picks up changes within a second). The editor's remembered
tool is in `state.toml` next to it.

## Command line

| Command | What it does |
|---|---|
| `pixtack` / `pixtack daemon` | stay in the background: hotkeys and tray icon |
| `pixtack capture` | take one screenshot and open the editor |
| `pixtack pin <file.png> [x y]` | pin an image (optionally at x, y) |
| `pixtack pin-clipboard` | pin the clipboard (image, color code or text) |
| `pixtack settings` | open the Settings window |

`pixtack capture` is handy to bind to a key in another launcher, or on systems where
background mode isn't available.

## Known limits

- Multi-monitor with different display scaling (e.g. 150 % and 100 %): the screenshot
  and pins stay pixel-exact, but the toolbar is sized for one of the monitors.
  On macOS, F1 still captures only the monitor the mouse is on.
- Windows is the main platform. It also builds for Linux (X11: hotkeys work, no tray
  icon) and macOS (bind `pixtack capture` to a key in your system shortcut settings);
  OCR and Start with Windows are Windows only.
- After replacing the exe with a newer one, use tray → **Restart** so the background
  process runs the new version.

## Problems and ideas

Errors are written to `%APPDATA%\Pixtack\pixtack.log` (Settings → **Open log folder**);
the ones you need to know about, like a failed save or a hotkey another app uses, also
pop up a message. When reporting a problem in
[Issues](https://github.com/FakhrulNazmi/pixtack/issues), please attach that file.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) for how to build,
test and send changes.

## Privacy

Pixtack doesn't collect or send anything. Screenshots stay on your PC unless you save
or copy them somewhere yourself. See [PRIVACY.md](PRIVACY.md).

## Licence

Pixtack is free software: you can redistribute it and/or modify it under the terms of the
[GNU General Public License](LICENSE), version 3 or (at your option) any later version.
In short: anyone may use, share and change it, and anyone who shares a changed version
must share its source code under the same licence.

It's built on open-source Rust crates, fonts and icons under their own
(GPL-compatible) licences: [THIRD-PARTY.md](THIRD-PARTY.md) lists them, and
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) has their full licence texts.
