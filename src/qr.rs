//! Reading QR codes in a screenshot, offline (the `rqrr` crate).

use crate::output::Shot;

/// What the QR codes in `shot` say, in reading order (top to bottom, then left
/// to right). Empty when there are none or none can be read.
pub fn decode(shot: &Shot) -> Vec<String> {
    let (w, h) = (shot.width as usize, shot.height as usize);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let luma = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        let [r, g, b] = [shot.rgba[i], shot.rgba[i + 1], shot.rgba[i + 2]].map(u32::from);
        ((r * 299 + g * 587 + b * 114) / 1000) as u8
    };
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, luma);
    let mut found: Vec<((i32, i32), String)> = img
        .detect_grids()
        .into_iter()
        .filter_map(|g| {
            let at = g.bounds[0];
            let (_, text) = g.decode().ok()?;
            Some(((at.y, at.x), text))
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` as a QR code drawn at `module` pixels per square, with a white margin,
    /// placed at (`x`, `y`) on a white `w` × `h` image.
    fn draw(shot: &mut Shot, text: &str, module: u32, x: u32, y: u32) {
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let n = code.width() as u32;
        let colors = code.to_colors();
        for (k, c) in colors.iter().enumerate() {
            if *c == qrcode::Color::Dark {
                let (cx, cy) = (k as u32 % n, k as u32 / n);
                for dy in 0..module {
                    for dx in 0..module {
                        let (px, py) = (x + cx * module + dx, y + cy * module + dy);
                        let i = ((py * shot.width + px) * 4) as usize;
                        shot.rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
    }

    fn white(w: u32, h: u32) -> Shot {
        Shot {
            width: w,
            height: h,
            rgba: vec![255; (w * h * 4) as usize],
        }
    }

    #[test]
    fn reads_a_qr_code_on_the_screen() {
        let mut shot = white(400, 300);
        draw(&mut shot, "https://example.com/pixtack", 4, 120, 60);
        assert_eq!(
            decode(&shot),
            vec!["https://example.com/pixtack".to_owned()]
        );
    }

    #[test]
    fn reads_two_codes_top_first_and_none_on_a_blank_screen() {
        let mut shot = white(500, 500);
        draw(&mut shot, "second", 4, 260, 300);
        draw(&mut shot, "first", 4, 40, 30);
        assert_eq!(decode(&shot), vec!["first".to_owned(), "second".to_owned()]);
        assert!(decode(&white(200, 200)).is_empty());
    }
}
