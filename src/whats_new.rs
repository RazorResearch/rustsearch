//! The "what's new" page: opens in a tab the first time a new version starts, and from the
//! settings panel. It is served by the browser itself, at `rustsearch://nouveautes`.
//!
//! wry serves custom protocols as `rustsearch://nouveautes/` on Linux and macOS, and as
//! `http://rustsearch.nouveautes/` on Windows; [`URL`] is the form to load on this platform
//! and [`is_internal`] recognizes both.

use std::{borrow::Cow, fs, path::PathBuf};

use wry::http::{Request, Response, header::CONTENT_TYPE};

/// Name of the custom protocol for the browser's own pages.
pub const SCHEME: &str = "rustsearch";

/// The page, as loaded on this platform.
#[cfg(windows)]
pub const URL: &str = "http://rustsearch.nouveautes/";
#[cfg(not(windows))]
pub const URL: &str = "rustsearch://nouveautes/";

const PAGE: &str = include_str!("ui/whats-new.html");

/// The tab icon: the magnifying glass of the app icon.
const FAVICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" rx="6" fill="#1f1b18"/><g fill="none" stroke="#e8743a" stroke-width="2.6" stroke-linecap="round"><circle cx="10.5" cy="10.5" r="5"/><path d="m14.5 14.5 4.5 4.5"/></g></svg>"##;

/// Whether `url` is one of the browser's own pages.
pub fn is_internal(url: &str) -> bool {
    url.starts_with("rustsearch:")
        || url::Url::parse(url).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https") && u.host_str() == Some("rustsearch.nouveautes")
        })
}

/// Turns `rustsearch://…` typed in the address bar into the address to load.
pub fn load_url(input: &str) -> Option<&'static str> {
    let rest = input.trim().strip_prefix("rustsearch://")?;
    let page = rest.trim_end_matches('/');
    (page.eq_ignore_ascii_case("nouveautes") || page.eq_ignore_ascii_case("whats-new"))
        .then_some(URL)
}

/// Answers the requests of the browser's own pages.
pub fn serve(request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let host = request.uri().host().unwrap_or_default();
    let path = request.uri().path();
    // Windows: http://rustsearch.nouveautes/…; elsewhere: rustsearch://nouveautes/…
    let page = host.strip_prefix("rustsearch.").unwrap_or(host);
    let (status, kind, body): (u16, &str, Cow<'static, [u8]>) = match (page, path) {
        (_, "/favicon.ico") => (200, "image/svg+xml", Cow::Borrowed(FAVICON.as_bytes())),
        ("nouveautes", "/" | "") => (
            200,
            "text/html; charset=utf-8",
            Cow::Owned(page_html().into_bytes()),
        ),
        _ => (
            404,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Page introuvable".as_slice()),
        ),
    };
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, kind)
        .body(body)
        .expect("valid response")
}

fn page_html() -> String {
    let version = env!("CARGO_PKG_VERSION");
    // "0.2.0" shows as "0.2"; a patch release such as "0.2.1" keeps its last number.
    let short = version.strip_suffix(".0").unwrap_or(version);
    PAGE.replace("{{VERSION}}", version)
        .replace("{{SHORT_VERSION}}", short)
}

/// Whether to open the page at this launch: the first time a new version starts. Only
/// installed (release) builds; development builds open it from the settings panel.
pub fn should_open() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Some(path) = seen_path() else {
        return false;
    };
    let current = env!("CARGO_PKG_VERSION");
    let seen = fs::read_to_string(&path).unwrap_or_default();
    if seen.trim() == current {
        return false;
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(err) = fs::write(&path, current) {
        // Better to skip the page than to show it at every launch.
        eprintln!("whats new: could not save the version: {err}");
        return false;
    }
    true
}

/// The last version whose page was shown.
fn seen_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("rustsearch").join("last-version"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_addresses() {
        assert!(is_internal("rustsearch://nouveautes/"));
        assert!(is_internal("http://rustsearch.nouveautes/"));
        assert!(!is_internal("https://rustsearch.io/"), "a real site");
        assert!(!is_internal("https://example.com/"));
        assert_eq!(load_url("rustsearch://nouveautes"), Some(URL));
        assert_eq!(load_url(" rustsearch://whats-new/ "), Some(URL));
        assert_eq!(load_url("rustsearch://autre"), None);
        assert_eq!(load_url("https://example.com"), None);
    }

    #[test]
    fn serves_the_page_and_its_icon() {
        let get = |uri: &str| serve(&Request::get(uri).body(Vec::new()).unwrap());
        for base in ["http://rustsearch.nouveautes", "rustsearch://nouveautes"] {
            let page = get(&format!("{base}/"));
            assert_eq!(page.status(), 200);
            let html = String::from_utf8_lossy(page.body());
            assert!(html.contains(env!("CARGO_PKG_VERSION")));
            assert!(!html.contains("{{"));
            assert_eq!(get(&format!("{base}/favicon.ico")).status(), 200);
            assert_eq!(get(&format!("{base}/autre")).status(), 404);
        }
    }
}
