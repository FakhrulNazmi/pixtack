//! "A new version is out": once a day, ask GitHub for the latest release's version.
//!
//! Only when **Tell me when a new version is out** is on (Settings, or the welcome
//! window on the first run). The request carries nothing but a "Pixtack/<version>"
//! user agent; see PRIVACY.md. Windows only: it uses Windows' own HTTP client, so
//! nothing is added to the exe.

use anyhow::Result;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Under the "new version" switch, in Settings and the welcome window.
pub const PRIVACY_NOTE: &str =
    "Checks GitHub once a day for the latest version number. Nothing else is sent.";

/// Redirects to the newest release's page, `…/releases/tag/v1.3.4`. Used instead of
/// GitHub's API, which allows only 60 requests an hour per IP address: offices and
/// mobile networks share one, and would get refused.
const LATEST: &str = "https://github.com/FakhrulNazmi/pixtack/releases/latest";

/// This build's version, e.g. "1.3.3".
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The release page of `tag` (e.g. "v1.3.4"): what's new, and the download.
pub fn release_page(tag: &str) -> String {
    format!("https://github.com/FakhrulNazmi/pixtack/releases/tag/{tag}")
}

/// "v1.3.10" → [1, 3, 10]. `None` for pre-releases ("1.4.0-rc.1") and anything else.
fn parse(version: &str) -> Option<[u64; 3]> {
    let v = version.trim().trim_start_matches('v');
    if v.contains('-') {
        return None;
    }
    let mut parts = v.split('.').map(|p| p.parse::<u64>().ok());
    let n = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(n)
}

/// Is `latest` a newer version than `current`?
pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(a), Some(b)) if a > b)
}

/// "https://github.com/…/releases/tag/v1.3.4" → "v1.3.4".
fn tag_from_url(url: &str) -> Option<String> {
    let tag = url.split("/releases/tag/").nth(1)?;
    let tag = tag.split(['?', '#', '/']).next()?;
    (!tag.is_empty()).then(|| tag.to_owned())
}

/// The latest release's tag, e.g. "v1.3.4".
#[cfg(windows)]
fn latest_tag() -> Result<String> {
    use anyhow::anyhow;
    use windows::core::HSTRING;
    use windows::Foundation::Uri;
    use windows::Web::Http::{HttpClient, HttpCompletionOption};

    let client = HttpClient::new()?;
    client
        .DefaultRequestHeaders()?
        .UserAgent()?
        .TryParseAdd(&HSTRING::from(format!("Pixtack/{}", current())))?;
    let uri = Uri::CreateUri(&HSTRING::from(LATEST))?;
    // Only the headers: the redirect is all we need, not the page.
    let response = client
        .GetWithOptionAsync(&uri, HttpCompletionOption::ResponseHeadersRead)?
        .get()?;
    response.EnsureSuccessStatusCode()?;
    // After the redirect, the request's address is the release page.
    let url = response.RequestMessage()?.RequestUri()?.AbsoluteUri()?;
    tag_from_url(&url.to_string()).ok_or_else(|| anyhow!("unexpected release address: {url}"))
}

#[cfg(not(windows))]
fn latest_tag() -> Result<String> {
    Err(anyhow::anyhow!("update check is Windows only"))
}

/// Check in the background, a minute after start and then once a day, while the
/// setting is on. Each newer version is sent once, as its tag ("v1.3.4").
pub fn watch() -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        const DAY: Duration = Duration::from_secs(24 * 60 * 60);
        std::thread::sleep(Duration::from_secs(60));
        let mut last_check: Option<Instant> = None;
        let mut told = String::new();
        loop {
            let due = last_check.is_none_or(|t| t.elapsed() >= DAY);
            if due && crate::settings::Settings::load().check_updates {
                // Offline is normal: just try again in an hour.
                if let Ok(tag) = latest_tag() {
                    last_check = Some(Instant::now());
                    if is_newer(&tag, current()) && tag != told {
                        told = tag.clone();
                        if tx.send(tag).is_err() {
                            return; // the daemon is gone
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    });
    rx
}

/// The version whose "new version" window was shown already (so it shows once).
fn seen_path() -> std::path::PathBuf {
    crate::settings::config_dir().join("update-seen.txt")
}

/// First time we hear of `tag`? Remembers it, so the window isn't shown again.
pub fn first_time(tag: &str) -> bool {
    let path = seen_path();
    if std::fs::read_to_string(&path).is_ok_and(|s| s.trim() == tag) {
        return false;
    }
    let _ = std::fs::create_dir_all(crate::settings::config_dir());
    let _ = std::fs::write(path, tag);
    true
}

/// Open a web page in the default browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, url) = (wide("open"), wide(url));
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("v1.3.4", "1.3.3"));
        assert!(is_newer("v1.10.0", "1.9.9"), "10 > 9, not text order");
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("v1.3.3", "1.3.3"));
        assert!(!is_newer("v1.3.2", "1.3.3"));
        assert!(
            !is_newer("v1.4.0-rc.1", "1.3.3"),
            "pre-releases are skipped"
        );
        assert!(!is_newer("nonsense", "1.3.3"));
        assert!(!is_newer("v1.4", "1.3.3"));
    }

    #[test]
    fn reads_the_tag_from_the_release_address() {
        let url = "https://github.com/FakhrulNazmi/pixtack/releases/tag/v1.3.4";
        assert_eq!(tag_from_url(url).as_deref(), Some("v1.3.4"));
        assert_eq!(
            tag_from_url(&format!("{url}?x=1")).as_deref(),
            Some("v1.3.4")
        );
        // No release yet: GitHub stays on the releases list.
        assert_eq!(
            tag_from_url("https://github.com/FakhrulNazmi/pixtack/releases"),
            None
        );
    }

    /// Asks GitHub for real: `cargo test -- --ignored latest_release`.
    #[test]
    #[ignore]
    fn latest_release() {
        let tag = latest_tag().unwrap();
        println!("latest: {tag}");
        assert!(parse(&tag).is_some(), "{tag}");
    }
}
