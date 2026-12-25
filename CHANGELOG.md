# Changelog

What changed in each version of Pixtack. The newest is at the top. Releases are on
[GitHub](https://github.com/FakhrulNazmi/pixtack/releases); each `## x.y.z` section
becomes that release's notes.

## 1.5.0

- **Recent captures:** every capture you copy, save or pin (scrolling ones too) is also
  kept on your PC, the last 50 by default. Press **Ctrl+F1** or pick **Recent captures…**
  in the tray menu: click one to copy it, or pin, edit, save or delete it. Settings →
  History turns it off or keeps 20 or 100. It never leaves your PC (see PRIVACY.md).
- **Scrolling capture, faster and new look:** about 7× more frames a second, so you can
  scroll much faster before "Too fast". Works in VS Code (its minimap no longer breaks
  it). The panel is redesigned: rounded, a live size readout and progress bar, and
  follows light or dark mode.
- **Zoom bubble:** a new tool that shows a spot twice as big in a round lens beside it.
  Click the spot, or drag from it to where the lens goes.
- **Read QR code:** a new button copies what the QR codes in the selection say (a link,
  Wi-Fi details…), offline.
- **Marker: Freehand or Area.** A small bar under the Marker picks freehand highlighting
  or dragging a see-through box over text. New pencil and highlighter icons.
- **Undo a crop:** resizing the selection while marking up can now be undone.
- **Fixed:** Save as from a pin's menu opened behind the pin.

## 1.4.0

- **Welcome window:** the first time Pixtack starts, a small window says it's running in
  the tray, shows the capture and pin keys, and has two switches: start with Windows,
  and update notifications.
- **Starts with Windows by default**, so F1 keeps working after a restart. Your own
  choice is kept if you already saved settings.
- **Update notifications:** once a day Pixtack checks GitHub for a newer version (only
  the version number; see PRIVACY.md). When there is one, a small window says so once,
  and the tray menu shows "Update available". Turn it off in Settings > General.

## 1.3.3

- **New Settings look:** the Settings window is laid out like macOS System Settings:
  sections in rounded cards, one setting per row with its control on the right, on/off
  switches instead of checkboxes and a PNG | JPG switch. Save and Cancel stay at the
  bottom, however far you scroll. Follows Windows' light or dark mode.

## 1.3.2

- **Hide a pin's border:** Settings > Pins > "Blue outline around pins" turns the thin
  blue outline off for new pins. Right-click a pin > Hide border / Show border switches
  it for that pin.
- **Pin menu no longer cut off:** on Windows a pin's right-click menu is a native menu,
  so it shows in full on small or zoomed-out pins. It lists each item's shortcut.
- Scrolling no longer zooms a pin while its right-click menu is open.

## 1.3.1

- **Esc deselects first:** with shapes selected, Esc only deselects them; the next Esc
  cancels. No more losing a drawing when you just meant to deselect.
- **Bigger text from the slider:** the size slider and mouse wheel now reach 200 pt for
  text, the same as dragging its corners (13 to 200 pt). Sizes up to 28 pt are unchanged.
- **Docs:** the README and HOW-TO-TEST list the controls added in 1.2.0 and 1.3.0.

## 1.3.0

- **Resize text:** a picked text has grips on its corners; drag one to make the text
  bigger or smaller (8 to 200 pt). The opposite corner stays where it is.
- **Numbered steps:** a new tool drops numbered circles, 1, 2, 3…, for "click here, then
  here" instructions. Each one is a number higher than the highest so far.
- **Pick several shapes:** Shift+click shapes, or Shift+drag a rectangle with the Move tool,
  to pick several; Ctrl+A picks them all. Drag, recolor, resize with the wheel, nudge with
  the arrow keys or delete them together.
- **Duplicate:** Ctrl+D copies the picked shapes a little down and to the right. A copied
  step gets the next number.

## 1.2.0

- **Resize shapes:** a picked rectangle, ellipse, mosaic or blur has grips on its corners
  and edges; drag one to resize it. Shift on a corner keeps it a square or circle, and
  Ctrl + arrow keys resize it from the keyboard.
- **Line and arrow ends:** a picked line or arrow has a dot at each end; drag one to move
  just that end (Shift: snap to 45°). A bent line keeps its bend.

## 1.1.0

- **All monitors:** F1 covers every monitor. Select on any of them, or across two;
  hovering an empty desktop highlights that monitor. Toolbars stay on the selection's monitor.
- **Pins on other monitors:** a pin opens exactly where it was captured on any monitor,
  and stays sharp at its real size when dragged to a monitor with different scaling.

## 1.0.0

The first stable release: screenshot, annotate, pin and scrolling capture are complete.

- **Filled shapes:** the bar under the Shape button has Outline and Filled, for solid
  rectangles and ellipses in the current color.
- **Less memory for pins:** a pin (or the Settings window) hands its start-up memory
  back to Windows right after it appears, and again after 2 idle seconds: about 5 MB
  instead of 120 MB each.
- **Smoother F1:** the screen no longer blinks when the capture overlay opens, there's no
  fade-in, and the window under the mouse is highlighted from the first frame (it used
  to stay fully dimmed until the mouse moved).

## 0.1.2

- The color button opens a palette: 10 common colors (red, orange, yellow, green,
  blue, purple, pink, black, grey, white) in one click, your last 3 custom colors,
  and Custom… for the full picker. Esc or a click outside closes it.
- **Ellipse**: the Rectangle button is now a Shape button with rectangle and ellipse
  in a small bar under it.
- Hold **Shift** while drawing for a perfect square or circle, or a line/arrow snapped to 45°.
- **Text styles** in a small bar under the Text button: plain, outlined, or on a box,
  so text stays readable on busy screenshots.

## 0.1.1

- Pins and the scrolling-capture panel no longer get their own taskbar buttons.
- The editor uses less memory: it keeps one copy of the screenshot instead of two
  (163 MB → 150 MB with a 1080p screen), and mosaic/blur redraw only the area that
  changed, so dragging them is lighter.

## 0.1.0

The first release.

- **Capture** (F1 or the tray icon): click a window or drag a region. A magnifier
  shows the pixels and the color under the cursor; C copies the color.
- **Annotate**: rectangle, line, arrow (bendable), pen, marker, text, mosaic and blur,
  and an eraser (brush or area) that wipes away drawings and parts of mosaic/blur.
  Move, resize and recolor marks after drawing; undo and redo.
- **Copy, save or pin** the result. Pins stay on top of everything; drag to move,
  wheel to zoom, right-click → Edit to draw on them again.
- **Pin the clipboard** (F3): an image, a color code as a swatch, or text as a note.
- **Scrolling capture**: scroll a page yourself and Pixtack stitches it into one long
  image. Handles sticky headers, sidebars and cookie bars.
- **Copy text (OCR)** from a selection or a pin (Ctrl+T), offline, using Windows'
  built-in OCR.
- **Settings** (tray menu): change the hotkeys, a save folder with "save without
  asking", PNG or JPG, start with Windows, and remember the last tool, color and size.
- A tray icon with Capture, Pin clipboard, Settings, Restart and Quit.
- Errors go to a log file (Settings → Open log folder); failures you need to know
  about, like a failed save, show a message. Hovering only highlights windows you
  can actually see, with their exact edges.
- One small exe (about 5.9 MB), nothing to install. Windows 10 and 11.
