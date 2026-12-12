//! Pixtack's icon: a white push pin on a blue rounded square, drawn in code so
//! the tray, the windows, the toolbar's Pin button and `assets/pixtack.ico` all
//! come from one place. Regenerate the .ico after changing anything here:
//! `cargo test --bin pixtack write_app_icon -- --ignored`.

use eframe::egui;

/// Pixtack blue (#00AEFF).
pub const BLUE: [u8; 3] = [0, 174, 255];

/// The pin from Bootstrap Icons, "pin-angle-fill" (MIT licence,
/// https://icons.getbootstrap.com), its SVG path flattened to a polygon in the
/// icon's 16×16 box.
#[rustfmt::skip]
const PIN: [(f32, f32); 127] = [
    (9.828, 0.722), (9.877, 0.724), (9.926, 0.731), (9.973, 0.743), (10.020, 0.760),
    (10.064, 0.781), (10.106, 0.806), (10.146, 0.835), (10.182, 0.868), (15.132, 5.818),
    (15.194, 5.894), (15.240, 5.980), (15.269, 6.074), (15.278, 6.171), (15.269, 6.269),
    (15.240, 6.363), (15.194, 6.449), (15.132, 6.525), (14.947, 6.688), (14.755, 6.819),
    (14.559, 6.922), (14.362, 6.999), (14.167, 7.054), (13.978, 7.089), (13.798, 7.107),
    (13.629, 7.113), (13.564, 7.112), (13.500, 7.110), (13.439, 7.106), (13.379, 7.101),
    (13.323, 7.096), (13.269, 7.089), (13.217, 7.082), (13.169, 7.074), (10.035, 10.208),
    (10.064, 10.333), (10.091, 10.458), (10.115, 10.585), (10.137, 10.711), (10.155, 10.838),
    (10.171, 10.965), (10.185, 11.093), (10.195, 11.221), (10.205, 11.496), (10.199, 11.791),
    (10.169, 12.100), (10.110, 12.414), (10.017, 12.727), (9.884, 13.033), (9.705, 13.325),
    (9.475, 13.596), (9.399, 13.658), (9.313, 13.704), (9.219, 13.733), (9.121, 13.742),
    (9.024, 13.733), (8.930, 13.704), (8.844, 13.658), (8.768, 13.596), (5.939, 10.768),
    (2.757, 13.950), (2.648, 14.044), (2.481, 14.170), (2.275, 14.311), (2.050, 14.450),
    (1.825, 14.570), (1.619, 14.656), (1.452, 14.691), (1.343, 14.657), (1.309, 14.548),
    (1.344, 14.381), (1.430, 14.175), (1.550, 13.950), (1.689, 13.724), (1.830, 13.518),
    (1.956, 13.351), (2.050, 13.243), (5.232, 10.061), (2.404, 7.232), (2.342, 7.156),
    (2.296, 7.070), (2.267, 6.976), (2.258, 6.879), (2.267, 6.781), (2.296, 6.687),
    (2.342, 6.601), (2.404, 6.525), (2.675, 6.295), (2.967, 6.116), (3.273, 5.982),
    (3.586, 5.889), (3.900, 5.831), (4.208, 5.801), (4.504, 5.794), (4.779, 5.805),
    (4.907, 5.815), (5.035, 5.829), (5.162, 5.845), (5.289, 5.863), (5.415, 5.885),
    (5.542, 5.909), (5.667, 5.936), (5.792, 5.965), (8.926, 2.832), (8.917, 2.775),
    (8.909, 2.717), (8.903, 2.660), (8.897, 2.602), (8.893, 2.545), (8.889, 2.487),
    (8.887, 2.429), (8.886, 2.371), (8.892, 2.203), (8.910, 2.022), (8.946, 1.833),
    (9.000, 1.639), (9.077, 1.442), (9.180, 1.245), (9.312, 1.053), (9.475, 0.868),
    (9.511, 0.835), (9.551, 0.806), (9.593, 0.781), (9.637, 0.760), (9.683, 0.743),
    (9.731, 0.732), (9.779, 0.724),
];

/// Subsamples per pixel along each axis (4×4 = 16 per pixel) for smooth edges.
const SS: usize = 4;

/// How much of each pixel (0..1) the pin covers, scaled into a `size` px
/// square with `margin` px left free on every side.
fn pin_coverage(size: u32, margin: f32) -> Vec<f32> {
    let n = size as usize;
    let scale = (size as f32 - 2.0 * margin) / 16.0;
    let pts: Vec<(f32, f32)> = PIN
        .iter()
        .map(|&(x, y)| (margin + x * scale, margin + y * scale))
        .collect();
    let weight = 1.0 / (SS * SS) as f32;
    let mut cov = vec![0f32; n * n];
    let mut xs = Vec::new();
    for sy in 0..n * SS {
        let y = (sy as f32 + 0.5) / SS as f32;
        // Where this subsample row crosses the outline (even-odd fill).
        xs.clear();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.1 <= y) != (b.1 <= y) {
                xs.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(f32::total_cmp);
        for span in xs.chunks_exact(2) {
            // Subsample columns whose centre lies inside the span.
            let first = (span[0] * SS as f32 - 0.5).ceil().max(0.0) as usize;
            let end = ((span[1] * SS as f32 - 0.5).ceil().max(0.0) as usize).min(n * SS);
            for sx in first..end {
                cov[(sy / SS) * n + sx / SS] += weight;
            }
        }
    }
    cov
}

/// Coverage of a rounded square filling the whole `size` px.
fn square_coverage(size: u32) -> Vec<f32> {
    let n = size as usize;
    let r = size as f32 * 0.22;
    let weight = 1.0 / (SS * SS) as f32;
    let mut cov = vec![0f32; n * n];
    for sy in 0..n * SS {
        for sx in 0..n * SS {
            let (x, y) = ((sx as f32 + 0.5) / SS as f32, (sy as f32 + 0.5) / SS as f32);
            // Distance from the nearest corner circle's centre (0 on the straight parts).
            let dx = (r - x).max(x - (size as f32 - r)).max(0.0);
            let dy = (r - y).max(y - (size as f32 - r)).max(0.0);
            if dx * dx + dy * dy <= r * r {
                cov[(sy / SS) * n + sx / SS] += weight;
            }
        }
    }
    cov
}

/// The app icon as straight (not premultiplied) RGBA, `size`×`size`.
pub fn app_rgba(size: u32) -> Vec<u8> {
    // Small icons get a bigger pin, so it stays readable at 16 px.
    let margin = size as f32 * if size <= 24 { 0.12 } else { 0.17 };
    let square = square_coverage(size);
    let pin = pin_coverage(size, margin);
    let mut rgba = Vec::with_capacity(square.len() * 4);
    for (&a, &p) in square.iter().zip(&pin) {
        let t = if a > 0.0 { (p / a).min(1.0) } else { 0.0 };
        for c in BLUE {
            rgba.push((c as f32 + (255.0 - c as f32) * t + 0.5) as u8);
        }
        rgba.push((a * 255.0 + 0.5) as u8);
    }
    rgba
}

/// The icon for windows (taskbar, Alt+Tab).
pub fn window_icon() -> egui::IconData {
    const N: u32 = 64;
    egui::IconData {
        rgba: app_rgba(N),
        width: N,
        height: N,
    }
}

/// The pin alone, white on transparent, for tinting (the toolbar's Pin button).
pub fn pin_image(size: u32) -> egui::ColorImage {
    let pixels = pin_coverage(size, 0.0)
        .into_iter()
        .map(|c| {
            let a = (c.min(1.0) * 255.0 + 0.5) as u8;
            egui::Color32::from_rgba_premultiplied(a, a, a, a) // white, coverage = alpha
        })
        .collect();
    egui::ColorImage {
        size: [size as usize; 2],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICO: &str = "assets/pixtack.ico";
    const ICO_SIZES: [u32; 9] = [256, 128, 64, 48, 40, 32, 24, 20, 16];

    fn px(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn icon_has_blue_square_white_pin_and_clear_corners() {
        for size in ICO_SIZES {
            let img = app_rgba(size);
            assert_eq!(img.len(), (size * size * 4) as usize);
            assert_eq!(px(&img, size, 0, 0)[3], 0, "{size}: corner is transparent");
            let s = size as f32;
            // Left middle: plain blue square.
            let left = px(&img, size, (s * 0.08) as u32, (s * 0.5) as u32);
            assert_eq!(left, [BLUE[0], BLUE[1], BLUE[2], 255], "{size}");
            // The pin's head (around (11.5, 4.5) in its 16 px box): white.
            let m = s * if size <= 24 { 0.12 } else { 0.17 };
            let k = (s - 2.0 * m) / 16.0;
            let head = px(&img, size, (m + 11.5 * k) as u32, (m + 4.5 * k) as u32);
            assert!(head[..3].iter().all(|&c| c > 230), "{size}: {head:?}");
        }
    }

    #[test]
    fn pin_image_is_white_with_soft_edges() {
        let img = pin_image(20);
        assert!(img.pixels.iter().all(|c| c.r() == c.a() && c.g() == c.a()));
        assert!(img.pixels.iter().any(|c| c.a() == 255));
        assert!(img.pixels.iter().any(|c| c.a() > 0 && c.a() < 255));
        assert_eq!(img.pixels[0].a(), 0);
    }

    /// The committed .ico must match this code (regenerate with `write_app_icon`).
    #[test]
    fn committed_ico_matches_the_code() {
        let bytes = std::fs::read(ICO).expect("assets/pixtack.ico");
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Ico)
            .unwrap()
            .to_rgba8();
        assert_eq!(img.dimensions(), (256, 256), "largest frame");
        let want = app_rgba(256);
        let worst = img
            .as_raw()
            .iter()
            .zip(&want)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(
            worst <= Some(2),
            "assets/pixtack.ico is out of date: run write_app_icon"
        );
    }

    #[test]
    #[ignore]
    fn write_app_icon() {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let frames: Vec<IcoFrame> = ICO_SIZES
            .iter()
            .map(|&s| {
                IcoFrame::as_png(&app_rgba(s), s, s, image::ExtendedColorType::Rgba8).unwrap()
            })
            .collect();
        std::fs::create_dir_all("assets").unwrap();
        let file = std::fs::File::create(ICO).unwrap();
        IcoEncoder::new(file).encode_images(&frames).unwrap();
        // A PNG preview too, handy for the README or the Store listing.
        image::save_buffer(
            "assets/pixtack-256.png",
            &app_rgba(256),
            256,
            256,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
