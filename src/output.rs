//! What happens to a finished capture: clipboard, file, or pinned window.

use crate::settings::{Format, Settings};
use anyhow::Result;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A plain RGBA8 image.
#[derive(Clone)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub const PIN_PREFIX: &str = "pixtack-pin-";

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn copy_to_clipboard(shot: &Shot) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new()?;
    let data = arboard::ImageData {
        width: shot.width as usize,
        height: shot.height as usize,
        bytes: Cow::Borrowed(&shot.rgba),
    };

    // On Linux the clipboard only lives as long as the process that owns it,
    // so keep serving it until another app copies something.
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        clipboard.set().wait().image(data)?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        clipboard.set_image(data)?;
    }
    Ok(())
}

pub fn copy_text(text: &str) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new()?;
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        clipboard.set().wait().text(text.to_owned())?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        clipboard.set_text(text.to_owned())?;
    }
    Ok(())
}

/// Copy without blocking the calling (UI) thread.
pub fn copy_in_background(shot: Shot) {
    std::thread::spawn(move || {
        if let Err(e) = copy_to_clipboard(&shot) {
            crate::log::alert(&format!("Pixtack couldn't copy the image:\n\n{e:#}"));
        }
    });
}

// PNG and JPG are written and read with their own codecs, not image's
// "any format" helpers: those would link every decoder (+~400 KB).
pub fn save_png(shot: &Shot, path: &Path) -> Result<()> {
    use image::ImageEncoder;
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    image::codecs::png::PngEncoder::new(file).write_image(
        &shot.rgba,
        shot.width,
        shot.height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(())
}

/// Write PNG or JPG, chosen by the path's extension (JPG drops transparency).
pub fn save_image(shot: &Shot, path: &Path, jpg_quality: u8) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "jpg" || ext == "jpeg" {
        let rgb: Vec<u8> = shot
            .rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let (w, h) = (u16::try_from(shot.width)?, u16::try_from(shot.height)?);
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        jpeg_encoder::Encoder::new(file, jpg_quality).encode(
            &rgb,
            w,
            h,
            jpeg_encoder::ColorType::Rgb,
        )?;
        Ok(())
    } else {
        save_png(shot, path)
    }
}

/// Save straight into the settings' folder as `Pixtack_<time>.<png|jpg>`
/// (never overwriting a file). Returns where it went.
pub fn save_to_folder(shot: &Shot, settings: &Settings) -> Result<PathBuf> {
    let dir = settings.save_dir();
    std::fs::create_dir_all(&dir)?;
    let (stem, ext) = (format!("Pixtack_{}", timestamp()), settings.format.ext());
    let mut path = dir.join(format!("{stem}.{ext}"));
    for n in 2.. {
        if !path.exists() {
            break;
        }
        path = dir.join(format!("{stem}_{n}.{ext}"));
    }
    save_image(shot, &path, settings.jpg_quality)?;
    Ok(path)
}

/// Ask where to save (starting in the settings' folder and format), then write
/// it. Cancelling the dialog is not an error. `owner`: the window the dialog
/// belongs to, so it opens in front of it (a pin is always on top).
pub fn save_dialog(
    shot: &Shot,
    settings: &Settings,
    owner: Option<crate::win::Hwnd>,
) -> Result<()> {
    let png = ("PNG image", &["png"][..]);
    let jpg = ("JPG image", &["jpg", "jpeg"][..]);
    let filters = match settings.format {
        Format::Png => [png, jpg],
        Format::Jpg => [jpg, png],
    };
    let mut dialog = rfd::FileDialog::new().set_file_name(format!(
        "Pixtack_{}.{}",
        timestamp(),
        settings.format.ext()
    ));
    for (name, exts) in filters {
        dialog = dialog.add_filter(name, exts);
    }
    #[cfg(windows)]
    if let Some(owner) = &owner {
        dialog = dialog.set_parent(owner);
    }
    #[cfg(not(windows))]
    let _ = owner;
    let dir = settings.save_dir();
    if dir.is_dir() {
        dialog = dialog.set_directory(&dir);
    }
    if let Some(mut path) = dialog.save_file() {
        if path.extension().is_none() {
            path.set_extension(settings.format.ext());
        }
        save_image(shot, &path, settings.jpg_quality)?;
    }
    Ok(())
}

/// Ctrl+S / Save: straight into the folder, or ask, as the settings say.
/// If saving into the folder fails, ask instead.
pub fn save(shot: &Shot, settings: &Settings) -> Result<()> {
    if settings.save_without_asking {
        match save_to_folder(shot, settings) {
            Ok(_) => return Ok(()),
            Err(e) => crate::log::error!("could not save into the folder ({e:#}); asking instead"),
        }
    }
    save_dialog(shot, settings, None)
}

pub fn load_png(path: &Path) -> Result<Shot> {
    let reader = std::io::BufReader::new(std::fs::File::open(path)?);
    let img =
        image::DynamicImage::from_decoder(image::codecs::png::PngDecoder::new(reader)?)?.to_rgba8();
    Ok(Shot {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// Pins run in their own process so you can have many at once.
/// `at` is where the pin's top-left should go, in desktop points.
/// `at`: the pin's top-left on the desktop (pixels on Windows).
pub fn spawn_pin(shot: &Shot, at: Option<(i32, i32)>) -> Result<()> {
    let path = temp_png(shot)?;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("pin").arg(&path);
    if let Some((x, y)) = at {
        cmd.arg(x.to_string()).arg(y.to_string());
    }
    cmd.spawn()?;
    Ok(())
}

/// Open the editor on a pinned image. `x`, `y`: the pin's top-left in physical pixels.
pub fn spawn_edit(shot: &Shot, x: i32, y: i32) -> Result<()> {
    let path = temp_png(shot)?;
    std::process::Command::new(std::env::current_exe()?)
        .arg("edit")
        .arg(&path)
        .arg(x.to_string())
        .arg(y.to_string())
        .spawn()?;
    Ok(())
}

/// Hand an image to another pixtack process; the receiver deletes the file.
fn temp_png(shot: &Shot) -> Result<PathBuf> {
    let path: PathBuf = std::env::temp_dir().join(format!(
        "{PIN_PREFIX}{}-{}.png",
        timestamp(),
        std::process::id()
    ));
    save_png(shot, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_into_the_folder_as_png_or_jpg_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("pixtack-save-test-{}", std::process::id()));
        let shot = Shot {
            width: 4,
            height: 3,
            rgba: [200u8, 30, 30, 255].repeat(12),
        };
        let mut settings = Settings {
            save_folder: dir.display().to_string(),
            save_without_asking: true,
            ..Default::default()
        };
        let a = save_to_folder(&shot, &settings).unwrap();
        let b = save_to_folder(&shot, &settings).unwrap();
        assert_ne!(a, b, "a second save in the same second gets its own name");
        assert_eq!(image::open(&a).unwrap().width(), 4);
        assert!(a
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Pixtack_"));

        settings.format = Format::Jpg;
        let j = save_to_folder(&shot, &settings).unwrap();
        assert_eq!(j.extension().unwrap(), "jpg");
        assert_eq!(
            image::ImageFormat::from_path(&j).unwrap(),
            image::ImageFormat::Jpeg
        );
        let px = image::open(&j).unwrap().to_rgb8().get_pixel(1, 1).0;
        assert!(px[0] > 170 && px[1] < 60, "{px:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_into_a_folder_that_cant_exist_is_an_error() {
        // A "folder" inside a file can't be created.
        let file = std::env::temp_dir().join(format!("pixtack-not-a-dir-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let settings = Settings {
            save_folder: file.join("sub").display().to_string(),
            save_without_asking: true,
            ..Default::default()
        };
        let shot = Shot {
            width: 2,
            height: 2,
            rgba: vec![0; 16],
        };
        assert!(save_to_folder(&shot, &settings).is_err());
        let _ = std::fs::remove_file(file);
    }
}
