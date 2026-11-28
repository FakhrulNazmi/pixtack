//! What happens to a finished capture: clipboard, file, or pinned window.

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
            eprintln!("copy failed: {e}");
        }
    });
}

pub fn save_png(shot: &Shot, path: &Path) -> Result<()> {
    image::save_buffer(
        path,
        &shot.rgba,
        shot.width,
        shot.height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(())
}

/// Ask where to save, then write a PNG. Cancelling the dialog is not an error.
pub fn save_dialog(shot: &Shot) -> Result<()> {
    let picked = rfd::FileDialog::new()
        .add_filter("PNG image", &["png"])
        .set_file_name(format!("Pixtack_{}.png", timestamp()))
        .save_file();
    if let Some(mut path) = picked {
        if path.extension().is_none() {
            path.set_extension("png");
        }
        save_png(shot, &path)?;
    }
    Ok(())
}

pub fn load_png(path: &Path) -> Result<Shot> {
    let img = image::open(path)?.to_rgba8();
    Ok(Shot {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// Pins run in their own process so you can have many at once.
/// `at` is where the pin's top-left should go, in desktop points.
pub fn spawn_pin(shot: &Shot, at: Option<(f32, f32)>) -> Result<()> {
    let path = temp_png(shot)?;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("pin").arg(&path);
    if let Some((x, y)) = at {
        cmd.arg(x.round().to_string()).arg(y.round().to_string());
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
