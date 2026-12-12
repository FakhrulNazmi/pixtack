//! OCR: read the text in an image with Windows' built-in, offline engine
//! (`Windows.Media.Ocr`). It uses the languages installed in Windows, so there's
//! nothing to download and almost nothing added to the exe.
//!
//! `recognize` blocks (usually well under a second), so call it off the UI thread.

use crate::output::Shot;
use anyhow::Result;

/// Shown when Windows has no language with OCR support installed.
pub const NO_LANGUAGE: &str =
    "No OCR language installed. Add one in Settings → Time & language → Language & region.";

/// Whether OCR works on this platform (the UI hides it otherwise).
pub const AVAILABLE: bool = cfg!(windows);

pub struct OcrText {
    pub text: String,
    pub lines: usize,
}

impl OcrText {
    /// "Copied 3 lines" / "No text found", for the status message.
    pub fn summary(&self) -> String {
        match self.lines {
            0 => "No text found".to_owned(),
            1 => "Copied 1 line".to_owned(),
            n => format!("Copied {n} lines"),
        }
    }
}

/// Recognise the text in `shot`, one output line per line of text, top to bottom.
#[cfg(windows)]
pub fn recognize(shot: &Shot) -> Result<OcrText> {
    use anyhow::anyhow;
    use windows::Media::Ocr::OcrEngine;

    let engine =
        OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| anyhow!(NO_LANGUAGE))?;
    let max = OcrEngine::MaxImageDimension()?.max(1000);
    let img = fit_for_ocr(shot, max);

    let mut lines = Vec::new();
    for (y0, y1) in strip_cuts(&img, max) {
        let strip = crop_rows(&img, y0, y1);
        let result = engine.RecognizeAsync(&to_bitmap(&strip)?)?.get()?;
        for line in result.Lines()? {
            let text = tidy_line(&line.Text()?.to_string());
            if !text.is_empty() {
                lines.push(text);
            }
        }
    }
    Ok(OcrText {
        lines: lines.len(),
        text: lines.join("\n"),
    })
}

#[cfg(not(windows))]
pub fn recognize(_shot: &Shot) -> Result<OcrText> {
    anyhow::bail!("OCR is only available on Windows")
}

/// RGBA `Shot` → a BGRA `SoftwareBitmap` the engine can read.
#[cfg(windows)]
fn to_bitmap(shot: &Shot) -> Result<windows::Graphics::Imaging::SoftwareBitmap> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;

    let mut bgra = shot.rgba.clone();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bgra)?;
    let buffer = writer.DetachBuffer()?;
    Ok(SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        shot.width as i32,
        shot.height as i32,
    )?)
}

// ---------- image preparation (plain Rust, tested on every platform) ----------

/// Scale small images up (Windows OCR misses text under ~10 px high) and images
/// wider than the engine's limit down. Height is handled by `strip_cuts`.
fn fit_for_ocr(shot: &Shot, max: u32) -> Shot {
    let short = shot.width.min(shot.height);
    let mut factor = if short < 120 {
        3.0
    } else if short < 400 {
        2.0
    } else {
        1.0
    };
    factor = f32::min(factor, max as f32 / shot.width as f32);
    if (factor - 1.0).abs() < 1e-3 {
        return shot.clone();
    }
    let w = ((shot.width as f32 * factor).round() as u32).clamp(1, max);
    let h = ((shot.height as f32 * factor).round() as u32).max(1);
    resize(shot, w, h)
}

/// Bilinear resize.
fn resize(shot: &Shot, w: u32, h: u32) -> Shot {
    let (sw, sh) = (shot.width as usize, shot.height as usize);
    let sx = sw as f32 / w as f32;
    let sy = sh as f32 / h as f32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (sh - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..w as usize {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (sw - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            let at = |xx: usize, yy: usize, c: usize| shot.rgba[(yy * sw + xx) * 4 + c] as f32;
            for c in 0..4 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                rgba[(y * w as usize + x) * 4 + c] = (top * (1.0 - ty) + bottom * ty + 0.5) as u8;
            }
        }
    }
    Shot {
        width: w,
        height: h,
        rgba,
    }
}

/// Split the rows into strips no taller than `max`. Each cut goes on the
/// quietest row in the last quarter of the strip, so lines of text aren't cut.
fn strip_cuts(shot: &Shot, max: u32) -> Vec<(u32, u32)> {
    let mut cuts = Vec::new();
    let mut start = 0;
    while shot.height - start > max {
        let lo = start + max * 3 / 4;
        let hi = start + max; // exclusive end of the strip
                              // Quietest row; on a tie take the lowest one, for the biggest strip.
        let cut = (lo..hi)
            .min_by_key(|&y| (row_busyness(shot, y), std::cmp::Reverse(y)))
            .unwrap_or(hi);
        cuts.push((start, cut));
        start = cut;
    }
    cuts.push((start, shot.height));
    cuts
}

/// How many pixels in row `y` differ clearly from the row's most common shade.
/// 0 = a blank row (background only).
fn row_busyness(shot: &Shot, y: u32) -> u32 {
    let w = shot.width as usize;
    let row = &shot.rgba[y as usize * w * 4..(y as usize + 1) * w * 4];
    let luma = |px: &[u8]| (px[0] as u32 * 3 + px[1] as u32 * 6 + px[2] as u32) / 10;
    let mut hist = [0u32; 32];
    for px in row.chunks_exact(4) {
        hist[(luma(px) / 8) as usize] += 1;
    }
    let bg = hist
        .iter()
        .enumerate()
        .max_by_key(|(_, n)| **n)
        .map_or(0, |(i, _)| i) as i32;
    row.chunks_exact(4)
        .filter(|px| ((luma(px) / 8) as i32 - bg).abs() > 2)
        .count() as u32
}

fn crop_rows(shot: &Shot, y0: u32, y1: u32) -> Shot {
    let stride = shot.width as usize * 4;
    Shot {
        width: shot.width,
        height: y1 - y0,
        rgba: shot.rgba[y0 as usize * stride..y1 as usize * stride].to_vec(),
    }
}

// ---------- text clean-up ----------

/// Windows puts a space between every "word", and for Chinese/Japanese every
/// character is a word. Drop spaces that sit between two CJK characters.
fn tidy_line(line: &str) -> String {
    let chars: Vec<char> = line.trim().chars().collect();
    let mut out = String::with_capacity(line.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' && i > 0 && i + 1 < chars.len() && is_cjk(chars[i - 1]) && is_cjk(chars[i + 1])
        {
            continue;
        }
        out.push(c);
    }
    out
}

/// Chinese, Japanese kana and CJK punctuation (not Korean, which uses spaces).
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F   // CJK punctuation
        | 0x3040..=0x30FF // Hiragana, Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0xFF00..=0xFFEF // full-width forms
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(width: u32, height: u32) -> Shot {
        Shot {
            width,
            height,
            rgba: [255u8; 4].repeat((width * height) as usize),
        }
    }

    fn draw(shot: &mut Shot, text: &str, x: f32, y: f32, px: f32) {
        crate::raster::with_ui_font(|font| {
            let font = font.expect("egui's default font");
            crate::raster::draw_text(shot, font, text, x, y, px, [20, 20, 20, 255]);
        });
    }

    /// Run OCR, or return None (and say why) where it can't run, e.g. a CI
    /// machine without an OCR language.
    fn try_recognize(shot: &Shot) -> Option<OcrText> {
        match recognize(shot) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("skipping OCR check: {e}");
                assert!(
                    !AVAILABLE || e.to_string() == NO_LANGUAGE,
                    "OCR failed: {e}"
                );
                None
            }
        }
    }

    #[test]
    fn reads_rendered_text() {
        for px in [14.0, 16.0, 32.0] {
            let mut shot = white(700, 160);
            draw(&mut shot, "Hello Pixtack 2026", 20.0, 20.0, px);
            draw(
                &mut shot,
                "Copy text from screenshots",
                20.0,
                40.0 + px * 1.5,
                px,
            );
            let Some(r) = try_recognize(&shot) else {
                return;
            };
            println!("{px}px -> {:?}", r.text);
            assert_eq!(r.lines, 2, "{px}px: {:?}", r.text);
            assert!(
                r.text.contains("Hello Pixtack 2026"),
                "{px}px: {:?}",
                r.text
            );
            assert!(
                r.text.contains("Copy text from screenshots"),
                "{px}px: {:?}",
                r.text
            );
        }
    }

    #[test]
    fn blank_image_has_no_text() {
        let Some(r) = try_recognize(&white(500, 300)) else {
            return;
        };
        assert_eq!(r.lines, 0);
        assert_eq!(r.summary(), "No text found");
    }

    #[test]
    fn reads_a_tall_image_in_order_without_losing_lines() {
        let (lines, gap) = (300, 40.0);
        let mut shot = white(500, (lines as f32 * gap) as u32 + 40);
        for i in 0..lines {
            draw(
                &mut shot,
                &format!("Row {i} of the page"),
                20.0,
                20.0 + i as f32 * gap,
                16.0,
            );
        }
        // 12,040 px is taller than the engine's limit (10,000 on Windows 11), so
        // this goes through at least one cut.
        let Some(r) = try_recognize(&shot) else {
            return;
        };
        // This thin test font gets read as "Of" and "O" (for 0) at 16 px;
        // the test is about cutting, not accuracy, so ignore those.
        let norm = |s: &str| s.to_lowercase().replace('o', "0");
        let got: Vec<String> = r.text.lines().map(norm).collect();
        let want: Vec<String> = (0..lines)
            .map(|i| norm(&format!("Row {i} of the page")))
            .collect();
        let missing: Vec<&String> = want.iter().filter(|w| !got.contains(w)).collect();
        assert!(missing.len() <= 3, "missing {missing:?}");
        assert_eq!(r.lines, lines, "{got:?}");
        // In order: wherever two wanted lines are both found, they keep their order.
        let pos: Vec<usize> = want
            .iter()
            .filter_map(|w| got.iter().position(|g| g == w))
            .collect();
        assert!(pos.windows(2).all(|p| p[0] < p[1]));
    }

    /// Read whatever is on the main screen right now and time it:
    /// `cargo test --release --bin pixtack ocr_screen -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ocr_screen() {
        let monitor = xcap::Monitor::all().unwrap().into_iter().next().unwrap();
        let img = monitor.capture_image().unwrap();
        let shot = Shot {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        };
        recognize(&shot).unwrap(); // warm up the engine
        let t = std::time::Instant::now();
        let r = recognize(&shot).unwrap();
        println!(
            "{}x{}: {} lines in {:?}
{}",
            shot.width,
            shot.height,
            r.lines,
            t.elapsed(),
            r.text
        );
    }

    #[test]
    fn cuts_land_on_blank_rows() {
        // Text-like bands of 12 dark rows every 30 rows.
        let mut shot = white(200, 5000);
        for y in 0..shot.height {
            if y % 30 < 12 {
                for x in (0..200).step_by(3) {
                    let i = ((y * 200 + x) * 4) as usize;
                    shot.rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        let cuts = strip_cuts(&shot, 1000);
        assert!(cuts.len() >= 5);
        assert_eq!(cuts.first().unwrap().0, 0);
        assert_eq!(cuts.last().unwrap().1, 5000);
        for w in cuts.windows(2) {
            assert_eq!(w[0].1, w[1].0, "strips touch");
        }
        for &(a, b) in &cuts {
            assert!(b - a <= 1000 && b > a);
            if b < 5000 {
                assert_eq!(row_busyness(&shot, b), 0, "cut at {b} is on a text row");
                assert!(b % 30 >= 12);
            }
        }
    }

    #[test]
    fn small_images_are_scaled_up_and_wide_ones_down() {
        assert_eq!(fit_for_ocr(&white(300, 50), 4000).width, 900);
        assert_eq!(fit_for_ocr(&white(800, 200), 4000).height, 400);
        assert_eq!(fit_for_ocr(&white(1920, 1080), 4000).width, 1920);
        let wide = fit_for_ocr(&white(6000, 500), 4000);
        assert_eq!((wide.width, wide.height), (4000, 333));
    }

    #[test]
    fn removes_spaces_between_cjk_only() {
        assert_eq!(
            tidy_line(" 你 好 世 界 Hello world "),
            "你好世界 Hello world"
        );
        assert_eq!(tidy_line("これ は テスト 。"), "これはテスト。");
        assert_eq!(tidy_line("안녕 하세요"), "안녕 하세요");
        assert_eq!(tidy_line("Price 100 元"), "Price 100 元");
    }
}
