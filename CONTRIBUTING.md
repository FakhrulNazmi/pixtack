# Contributing to Pixtack

Thanks for helping. Bug reports, ideas and pull requests are all welcome.

## Reporting a bug

Open an [issue](https://github.com/FakhrulNazmi/pixtack/issues) with:
- your Windows version and display setup (number of monitors, scaling such as 125%),
- what you did, what you expected, and what happened (a screenshot helps),
- `pixtack.log`: right-click the tray icon → Settings… → **Open log folder**.

## Building

Install Rust (stable) from https://rustup.rs, then:

```bash
cargo build --release            # → target/release/pixtack.exe
cargo run --release              # start in the background (tray icon, F1 / F3)
cargo run --release -- capture   # take one screenshot right now
```

On Windows the C runtime is built into the exe (`.cargo/config.toml`), so
`pixtack.exe` runs on its own on another PC with no installer.

After rebuilding, use tray → **Restart** so the background process runs the new exe.

Linux needs a few system libraries first (Debian/Ubuntu):

```bash
sudo apt install libxcb1-dev libxrandr-dev libdbus-1-dev libpipewire-0.3-dev \
                 libwayland-dev libegl-dev libgtk-3-dev
```

## Testing

```bash
cargo fmt
cargo test --release
cargo clippy --release -- -D warnings
```

The editor tests drive the real UI with simulated mouse and keyboard input, so
behaviour (drawing, selecting, undo, the eraser, settings) can be tested without a
screen. A few ignored tests are tools rather than checks:

| Command | What it does |
|---|---|
| `cargo test --bin pixtack list_windows -- --ignored --nocapture` | lists every window and whether hovering in capture mode would highlight it |
| `cargo test --bin pixtack write_app_icon -- --ignored` | regenerates `assets/pixtack.ico` after changing the icon in `src/icon.rs` (a normal test fails if they differ) |
| `PIXTACK_DEMO_BG=<shot.png> PIXTACK_DEMO_OUT=<folder> cargo test --bin pixtack write_readme_demo -- --ignored` | marks a screenshot up step by step with the real export code and saves each step as a PNG (the frames of `assets/demo.gif`) |

Debugging scrolling capture: set `PIXTACK_SCROLL_DEBUG=<folder>` to save every frame, a
log of the stitcher's decisions and the stitched result.

## Sending a change

1. Fork the repository and make a branch.
2. Keep the change focused; add or update a test when you change behaviour.
3. Run `cargo fmt`, `cargo test` and `cargo clippy` (CI checks all three on Windows for every push).
4. If you added or updated a dependency, run `python scripts/third_party.py` and commit
   the regenerated `THIRD-PARTY.md` and `THIRD-PARTY-LICENSES.txt` (CI checks they're up
   to date). New dependencies must have a GPL-3.0-compatible licence (MIT, Apache-2.0,
   BSD, Zlib, ISC and similar are fine).
5. Add a line to the top section of [CHANGELOG.md](CHANGELOG.md) for anything users
   will notice.
6. Open a pull request saying what it changes and how you tested it.

Pixtack aims to stay small and start instantly, so a change that adds a lot to the
exe size or startup time needs a good reason. Mention the size difference
(`target/release/pixtack.exe`) for changes that add dependencies.

## Licence of contributions

Pixtack is licensed under the [GNU GPL v3.0 or later](LICENSE). By sending a
contribution you agree that it is licensed under the same terms. There's no separate
contributor agreement to sign.

## How it's built

Each command (`capture`, `pin`, `scroll`, `settings`...) runs as its own process; the
background process (`daemon`) owns the tray icon and hotkeys and starts the others.

| File | Job |
|---|---|
| `main.rs` | commands, Windows DPI setup |
| `editor/mod.rs` | full-screen overlay: the editor's state, selection, history, picking, text, dragging |
| `editor/capture.rs` | grabbing the monitors and opening the overlay (also for pin editing and tall images) |
| `editor/marks.rs` | the marks (shapes, text, steps…): geometry, hit-testing, drawing them on screen |
| `editor/render.rs` | the exported image with marks burnt in; mosaic / blur |
| `editor/ui.rs` | the frame loop: keyboard, mouse, canvas, magnifier, toolbars |
| `editor/toolbar.rs` | toolbar icons, buttons and the colour palette |
| `editor/tests.rs` | editor tests, driving the real UI with simulated input |
| `raster.rs` | burns annotations into the exported pixels; clipboard note/swatch images |
| `pin.rs` | borderless always-on-top image window, clipboard pinning |
| `output.rs` | clipboard, saving (PNG/JPG, dialog or straight into a folder), starting pins and the editor |
| `scroll.rs` | scrolling capture: control panel + stitching |
| `ocr.rs` | copy text: Windows' built-in OCR |
| `hotkey.rs` | background mode: hotkeys, tray icon, Start with Windows |
| `settings.rs` | settings and the editor's remembered tool, saved as small TOML files |
| `settings_window.rs` | the Settings window |
| `log.rs` | error log and message boxes |
| `icon.rs` | the app icon and Pin button, drawn from a vector shape |

Main crates: `eframe`/`egui` (UI), `xcap` (capture), `arboard` (clipboard), `rfd` (file
dialog), `image` (PNG), `jpeg-encoder` (JPG), `global-hotkey` (hotkeys), `tray-icon`
(tray), `windows`/`windows-sys` (OCR and Windows APIs), `device_query` (mouse
position), `ab_glyph` (text in exported images).

## Making a release

For maintainers:

1. Set `version` in `Cargo.toml` and add a `## <version>` section to
   [CHANGELOG.md](CHANGELOG.md) (it becomes the release notes).
2. Commit, then tag and push the tag: `git tag v0.1.0` and `git push origin v0.1.0`.
3. GitHub Actions (`.github/workflows/release.yml`) checks that the tag matches the
   version, runs the tests, builds, and publishes a Release with the zip (exe,
   HOW-TO-TEST, LICENSE, THIRD-PARTY.md, THIRD-PARTY-LICENSES.txt) and its SHA-256
   checksum.

Tags with a dash (`v0.2.0-rc.1`) become pre-releases, for trying things out.

To send someone a build without a release, zip `target/release/pixtack.exe` with
`dist/HOW-TO-TEST.txt`, `LICENSE`, `THIRD-PARTY.md` and `THIRD-PARTY-LICENSES.txt`. Use
a file-sharing link: email filters often block `.exe` files, even zipped. Some
antivirus tools distrust unsigned apps with global hotkeys and screen capture;
allowing the file fixes it.
