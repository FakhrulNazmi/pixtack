//! A tiny rasterizer that burns annotations into the exported pixels,
//! so what you copy/save matches what you saw on screen.

use crate::output::Shot;

/// Stroke a polyline of round-capped segments with the given width (pixels)
/// and straight-alpha RGBA color. Each pixel is blended at most once, so
/// semi-transparent strokes (the marker) stay even.
pub fn stroke_polyline(shot: &mut Shot, pts: &[[f32; 2]], width: f32, color: [u8; 4]) {
    let alpha = color[3] as f32 / 255.0;
    let rgba = &mut shot.rgba;
    for_each_stroke_pixel(shot.width, shot.height, pts, width, |i| {
        for c in 0..3 {
            let dst = rgba[i + c] as f32;
            rgba[i + c] = (color[c] as f32 * alpha + dst * (1.0 - alpha) + 0.5) as u8;
        }
        rgba[i + 3] = 255;
    });
}

/// The eraser: put `base`'s pixels (same size as `shot`) back along the stroke.
pub fn restore_polyline(shot: &mut Shot, base: &Shot, pts: &[[f32; 2]], width: f32) {
    debug_assert_eq!((shot.width, shot.height), (base.width, base.height));
    let rgba = &mut shot.rgba;
    for_each_stroke_pixel(shot.width, shot.height, pts, width, |i| {
        rgba[i..i + 4].copy_from_slice(&base.rgba[i..i + 4]);
    });
}

/// The eraser's Area mode: put `base`'s pixels back inside [x0, x1) × [y0, y1).
pub fn restore_rect(shot: &mut Shot, base: &Shot, x0: u32, y0: u32, x1: u32, y1: u32) {
    let (x1, y1) = (x1.min(shot.width), y1.min(shot.height));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let w = shot.width as usize;
    for y in y0 as usize..y1 as usize {
        let (from, to) = ((y * w + x0 as usize) * 4, (y * w + x1 as usize) * 4);
        shot.rgba[from..to].copy_from_slice(&base.rgba[from..to]);
    }
}

/// Call `f` once with the byte index of every pixel the stroke covers.
fn for_each_stroke_pixel(
    width_px: u32,
    height_px: u32,
    pts: &[[f32; 2]],
    width: f32,
    mut f: impl FnMut(usize),
) {
    if pts.is_empty() || width_px == 0 || height_px == 0 {
        return;
    }
    let r = (width / 2.0).max(0.5);

    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        minx = minx.min(p[0]);
        miny = miny.min(p[1]);
        maxx = maxx.max(p[0]);
        maxy = maxy.max(p[1]);
    }
    let x0 = ((minx - r).floor() as i32).max(0);
    let y0 = ((miny - r).floor() as i32).max(0);
    let x1 = ((maxx + r).ceil() as i32).min(width_px as i32 - 1);
    let y1 = ((maxy + r).ceil() as i32).min(height_px as i32 - 1);
    if x1 < x0 || y1 < y0 {
        return;
    }

    let mw = (x1 - x0 + 1) as usize;
    let mh = (y1 - y0 + 1) as usize;
    let mut mask = vec![false; mw * mh];

    let mut stamp = |cx: f32, cy: f32| {
        let bx0 = ((cx - r).floor() as i32).max(x0);
        let by0 = ((cy - r).floor() as i32).max(y0);
        let bx1 = ((cx + r).ceil() as i32).min(x1);
        let by1 = ((cy + r).ceil() as i32).min(y1);
        for y in by0..=by1 {
            for x in bx0..=bx1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                if dx * dx + dy * dy <= r * r {
                    mask[(y - y0) as usize * mw + (x - x0) as usize] = true;
                }
            }
        }
    };

    if pts.len() == 1 {
        stamp(pts[0][0], pts[0][1]);
    }
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let step = (r * 0.5).max(0.5);
        let n = (len / step).ceil().max(1.0) as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            stamp(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        }
    }

    for my in 0..mh {
        for mx in 0..mw {
            if mask[my * mw + mx] {
                let (x, y) = (x0 as usize + mx, y0 as usize + my);
                f((y * width_px as usize + x) * 4);
            }
        }
    }
}

fn blend(shot: &mut Shot, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x >= shot.width as i32 || y >= shot.height as i32 {
        return;
    }
    let a = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    let i = (y as usize * shot.width as usize + x as usize) * 4;
    for c in 0..3 {
        let dst = shot.rgba[i + c] as f32;
        shot.rgba[i + c] = (color[c] as f32 * a + dst * (1.0 - a) + 0.5) as u8;
    }
    shot.rgba[i + 3] = 255;
}

/// A round lens: the circle of radius `r` around `center` shows `from` around
/// `src` (pixels of `from`), `zoom` times bigger, with a smooth edge.
pub fn magnify(shot: &mut Shot, from: &Shot, center: [f32; 2], r: f32, src: [f32; 2], zoom: f32) {
    let [cx, cy] = center;
    let (ya, yb) = ((cy - r).floor().max(0.0) as i32, (cy + r).ceil() as i32);
    let (xa, xb) = ((cx - r).floor().max(0.0) as i32, (cx + r).ceil() as i32);
    let (fw, fh) = (from.width as i32, from.height as i32);
    if fw == 0 || fh == 0 {
        return;
    }
    for y in ya..yb.min(shot.height as i32) {
        for x in xa..xb.min(shot.width as i32) {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let coverage = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let sx = ((src[0] + dx / zoom).floor() as i32).clamp(0, fw - 1);
            let sy = ((src[1] + dy / zoom).floor() as i32).clamp(0, fh - 1);
            let i = ((sy * fw + sx) * 4) as usize;
            let c = [from.rgba[i], from.rgba[i + 1], from.rgba[i + 2], 255];
            blend(shot, x, y, c, coverage);
        }
    }
}

/// Fill [x0, x1) × [y0, y1) with a straight-alpha color.
pub fn fill_rect(shot: &mut Shot, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 4]) {
    for y in y0..y1.min(shot.height) {
        for x in x0..x1.min(shot.width) {
            blend(shot, x as i32, y as i32, color, 1.0);
        }
    }
}

/// Fill the ellipse inside (x0, y0)–(x1, y1) (pixel edges), with a smooth edge.
pub fn fill_ellipse(shot: &mut Shot, x0: f32, y0: f32, x1: f32, y1: f32, color: [u8; 4]) {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = (
        ((x1 - x0) / 2.0).abs().max(0.5),
        ((y1 - y0) / 2.0).abs().max(0.5),
    );
    let (ya, yb) = ((cy - ry).floor().max(0.0) as i32, (cy + ry).ceil() as i32);
    let (xa, xb) = ((cx - rx).floor().max(0.0) as i32, (cx + rx).ceil() as i32);
    for y in ya..yb.min(shot.height as i32) {
        for x in xa..xb.min(shot.width as i32) {
            // Distance (in pixels, roughly) from the pixel centre to the edge.
            let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
            let d = (dx * dx + dy * dy).sqrt();
            let coverage = (0.5 + (1.0 - d) * rx.min(ry)).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(shot, x, y, color, coverage);
            }
        }
    }
}

/// Width and height (pixels) of text as `draw_text` lays it out.
pub fn text_size(font: &ab_glyph::FontRef, text: &str, px_size: f32) -> (f32, f32) {
    use ab_glyph::{Font, ScaleFont};
    let scaled = font.as_scaled(px_size);
    let mut width: f32 = 0.0;
    let mut lines = 0;
    for line in text.lines() {
        lines += 1;
        let (mut caret, mut prev) = (0.0, None);
        for ch in line.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                caret += scaled.kern(p, id);
            }
            caret += scaled.h_advance(id);
            prev = Some(id);
        }
        width = width.max(caret);
    }
    let line_h = scaled.height() + scaled.line_gap();
    (width, line_h * lines.max(1) as f32 - scaled.line_gap())
}

/// Draw (possibly multi-line) text with its top-left corner at (x, y).
pub fn draw_text(
    shot: &mut Shot,
    font: &ab_glyph::FontRef,
    text: &str,
    x: f32,
    y: f32,
    px_size: f32,
    color: [u8; 4],
) {
    use ab_glyph::{point, Font, ScaleFont};
    let scaled = font.as_scaled(px_size);
    let mut baseline = y + scaled.ascent();
    for line in text.lines() {
        let mut caret = x;
        let mut prev = None;
        for ch in line.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                caret += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(px_size, point(caret, baseline));
            caret += scaled.h_advance(id);
            prev = Some(id);
            if let Some(outlined) = font.outline_glyph(glyph) {
                let b = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    blend(
                        shot,
                        b.min.x as i32 + gx as i32,
                        b.min.y as i32 + gy as i32,
                        color,
                        cov,
                    );
                });
            }
        }
        baseline += scaled.height() + scaled.line_gap();
    }
}

/// Replace each `block`×`block` square in the region with its average color.
pub fn pixelate(shot: &mut Shot, x0: u32, y0: u32, x1: u32, y1: u32, block: u32) {
    let block = block.max(2);
    let w = shot.width as usize;
    let mut by = y0;
    while by < y1 {
        let ey = (by + block).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let ex = (bx + block).min(x1);
            let mut sum = [0u64; 3];
            let n = ((ex - bx) * (ey - by)) as u64;
            for y in by..ey {
                for x in bx..ex {
                    let i = (y as usize * w + x as usize) * 4;
                    for c in 0..3 {
                        sum[c] += shot.rgba[i + c] as u64;
                    }
                }
            }
            for y in by..ey {
                for x in bx..ex {
                    let i = (y as usize * w + x as usize) * 4;
                    for c in 0..3 {
                        shot.rgba[i + c] = (sum[c] / n) as u8;
                    }
                }
            }
            bx = ex;
        }
        by = ey;
    }
}

/// Blur the region (two box-blur passes each way ≈ a soft Gaussian).
pub fn blur(shot: &mut Shot, x0: u32, y0: u32, x1: u32, y1: u32, radius: usize) {
    let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if rw == 0 || rh == 0 || radius == 0 {
        return;
    }
    let w = shot.width as usize;
    let mut buf: Vec<[f32; 3]> = Vec::with_capacity(rw * rh);
    for y in 0..rh {
        for x in 0..rw {
            let i = ((y0 as usize + y) * w + x0 as usize + x) * 4;
            buf.push([
                shot.rgba[i] as f32,
                shot.rgba[i + 1] as f32,
                shot.rgba[i + 2] as f32,
            ]);
        }
    }

    // Box-blur every row of a `cols`-wide image once. Rows are contiguous in
    // memory, so this is cache friendly; columns are done by transposing first.
    // (Horizontal and vertical passes commute, so the order doesn't change the result.)
    let mut prefix: Vec<[f32; 3]> = Vec::new();
    let mut rows_pass = |buf: &mut [[f32; 3]], cols: usize| {
        prefix.resize(cols + 1, [0.0; 3]);
        for row in buf.chunks_exact_mut(cols) {
            for k in 0..cols {
                for c in 0..3 {
                    prefix[k + 1][c] = prefix[k][c] + row[k][c];
                }
            }
            for k in 0..cols {
                let lo = k.saturating_sub(radius);
                let hi = (k + radius + 1).min(cols);
                let n = (hi - lo) as f32;
                for c in 0..3 {
                    row[k][c] = (prefix[hi][c] - prefix[lo][c]) / n;
                }
            }
        }
    };
    let transpose = |src: &[[f32; 3]], cols: usize, rows: usize| {
        let mut out = vec![[0f32; 3]; src.len()];
        for y in 0..rows {
            for x in 0..cols {
                out[x * rows + y] = src[y * cols + x];
            }
        }
        out
    };

    rows_pass(&mut buf, rw);
    rows_pass(&mut buf, rw);
    let mut t = transpose(&buf, rw, rh);
    rows_pass(&mut t, rh);
    rows_pass(&mut t, rh);
    let buf = transpose(&t, rh, rw);

    for y in 0..rh {
        for x in 0..rw {
            let i = ((y0 as usize + y) * w + x0 as usize + x) * 4;
            let v = buf[y * rw + x];
            for c in 0..3 {
                // + 0.5 then truncate = round for values >= 0, and much faster than
                // f32::round(), which is a library call on baseline x86-64.
                shot.rgba[i + c] = (v[c].clamp(0.0, 255.0) + 0.5) as u8;
            }
        }
    }
}

// ---------- images made from clipboard text (for F3 pins) ----------

/// Run `f` with egui's default UI font (same one the editor shows).
pub fn with_ui_font<R>(f: impl FnOnce(Option<&ab_glyph::FontRef>) -> R) -> R {
    use eframe::egui;
    let fonts = egui::FontDefinitions::default();
    let bytes: Option<&[u8]> = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .and_then(|names| names.first())
        .and_then(|name| fonts.font_data.get(name))
        .map(|data| &data.font[..]);
    let font = bytes.and_then(|b| ab_glyph::FontRef::try_from_slice(b).ok());
    f(font.as_ref())
}

fn filled(width: u32, height: u32, rgb: [u8; 3]) -> Shot {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Shot {
        width,
        height,
        rgba,
    }
}

fn line_width(font: &ab_glyph::FontRef, px: f32, line: &str) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    let scaled = font.as_scaled(px);
    let mut w = 0.0;
    let mut prev = None;
    for ch in line.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, id);
        }
        w += scaled.h_advance(id);
        prev = Some(id);
    }
    w
}

/// `#RGB`, `#RRGGBB` or `rgb(r, g, b)` → colour.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let hex: String = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 => hex.to_string(),
            _ => return None,
        };
        let v = u32::from_str_radix(&hex, 16).ok()?;
        return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    }
    let lower = s.to_ascii_lowercase();
    let inner = lower.strip_prefix("rgb(")?.strip_suffix(')')?;
    let parts: Vec<u8> = inner
        .split(',')
        .map(|p| p.trim().parse::<u8>())
        .collect::<Result<_, _>>()
        .ok()?;
    match parts[..] {
        [r, g, b] => Some([r, g, b]),
        _ => None,
    }
}

/// A colour chip with its code underneath.
pub fn color_swatch(rgb: [u8; 3], label: &str) -> Shot {
    const NOTE: [u8; 3] = [255, 253, 240];
    let (w, chip, h) = (180u32, 90u32, 120u32);
    let mut shot = filled(w, h, NOTE);
    for y in 0..chip {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            shot.rgba[i..i + 3].copy_from_slice(&rgb);
        }
    }
    with_ui_font(|font| {
        if let Some(font) = font {
            let label: String = label.chars().take(24).collect();
            draw_text(
                &mut shot,
                font,
                &label,
                10.0,
                chip as f32 + 6.0,
                17.0,
                [32, 32, 32, 255],
            );
        }
    });
    shot
}

/// Plain text drawn on a small note. Long lines wrap; very long text is cut.
pub fn text_note(text: &str) -> Shot {
    const NOTE: [u8; 3] = [255, 253, 240];
    const INK: [u8; 4] = [32, 32, 32, 255];
    const PX: f32 = 18.0;
    const PAD: f32 = 14.0;
    const MAX_COLS: usize = 90;
    const MAX_LINES: usize = 60;

    let text = text.replace('\t', "    ").replace("\r\n", "\n");
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let chars: Vec<char> = raw.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for chunk in chars.chunks(MAX_COLS) {
            lines.push(chunk.iter().collect());
        }
    }
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        lines.push("…".into());
    }

    with_ui_font(|font| {
        let Some(font) = font else {
            return filled(200, 60, NOTE);
        };
        use ab_glyph::{Font, ScaleFont};
        let scaled = font.as_scaled(PX);
        let line_h = scaled.height() + scaled.line_gap();
        let text_w = lines
            .iter()
            .map(|l| line_width(font, PX, l))
            .fold(0.0f32, f32::max);
        let w = (text_w + PAD * 2.0).ceil().max(60.0) as u32;
        let h = (line_h * lines.len() as f32 + PAD * 2.0).ceil() as u32;
        let mut shot = filled(w, h, NOTE);
        draw_text(&mut shot, font, &lines.join("\n"), PAD, PAD, PX, INK);
        shot
    })
}

#[cfg(test)]
mod restore_tests {
    use super::*;

    #[test]
    fn restore_puts_base_pixels_back_along_the_stroke_only() {
        let solid = |rgb: [u8; 3]| Shot {
            width: 40,
            height: 20,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 20),
        };
        let base = solid([10, 20, 30]);
        let mut shot = solid([200, 0, 0]);
        restore_polyline(&mut shot, &base, &[[10.0, 10.0], [30.0, 10.0]], 6.0);
        let at = |x: usize, y: usize| &shot.rgba[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
        assert_eq!(at(20, 10), &[10, 20, 30, 255]);
        assert_eq!(at(20, 2), &[200, 0, 0, 255]);
        assert_eq!(at(2, 10), &[200, 0, 0, 255]);
    }
}

#[cfg(test)]
mod blur_tests {
    use super::*;

    /// The original blur (column passes in place), kept as the reference.
    fn reference_blur(shot: &mut Shot, x0: u32, y0: u32, x1: u32, y1: u32, radius: usize) {
        let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let w = shot.width as usize;
        let mut buf: Vec<[f32; 3]> = Vec::new();
        for y in 0..rh {
            for x in 0..rw {
                let i = ((y0 as usize + y) * w + x0 as usize + x) * 4;
                buf.push([
                    shot.rgba[i] as f32,
                    shot.rgba[i + 1] as f32,
                    shot.rgba[i + 2] as f32,
                ]);
            }
        }
        let pass = |buf: &mut Vec<[f32; 3]>, start: usize, stride: usize, len: usize| {
            let mut prefix = vec![[0f32; 3]; len + 1];
            for k in 0..len {
                let v = buf[start + k * stride];
                for c in 0..3 {
                    prefix[k + 1][c] = prefix[k][c] + v[c];
                }
            }
            for k in 0..len {
                let lo = k.saturating_sub(radius);
                let hi = (k + radius + 1).min(len);
                let n = (hi - lo) as f32;
                let mut out = [0f32; 3];
                for c in 0..3 {
                    out[c] = (prefix[hi][c] - prefix[lo][c]) / n;
                }
                buf[start + k * stride] = out;
            }
        };
        for _ in 0..2 {
            for y in 0..rh {
                pass(&mut buf, y * rw, 1, rw);
            }
            for x in 0..rw {
                pass(&mut buf, x, rw, rh);
            }
        }
        for y in 0..rh {
            for x in 0..rw {
                let i = ((y0 as usize + y) * w + x0 as usize + x) * 4;
                for c in 0..3 {
                    shot.rgba[i + c] = buf[y * rw + x][c].round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    fn noisy(w: u32, h: u32) -> Shot {
        let mut seed: u32 = 12345;
        let rgba = (0..w * h * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as u8
            })
            .collect();
        Shot {
            width: w,
            height: h,
            rgba,
        }
    }

    #[test]
    fn fast_blur_matches_the_original() {
        for (x0, y0, x1, y1, r) in [
            (10, 5, 150, 90, 6),
            (0, 0, 160, 100, 15),
            (40, 30, 47, 33, 3),
        ] {
            let mut a = noisy(160, 100);
            let mut b = a.clone();
            blur(&mut a, x0, y0, x1, y1, r);
            reference_blur(&mut b, x0, y0, x1, y1, r);
            let worst = a
                .rgba
                .iter()
                .zip(&b.rgba)
                .map(|(p, q)| p.abs_diff(*q))
                .max()
                .unwrap();
            assert!(
                worst <= 1,
                "region {x0},{y0}-{x1},{y1} r{r}: differs by {worst}"
            );
        }
    }
}
