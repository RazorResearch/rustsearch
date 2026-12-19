//! Turns what the user types in the address bar into a URL to load.

use url::Url;

use crate::search::Search;

/// Resolves address-bar input to a URL:
/// - a full URL (`https://…`, `file://…`, `about:…`) is used as is;
/// - the path of a file on this computer (`C:\Users\me\doc.pdf`, with or without the
///   quotes of Explorer's "Copy as path") opens that file;
/// - something that looks like a host (`example.com`, `localhost:8080`) gets `https://`
///   (or `http://` for localhost);
/// - anything else becomes a search with the chosen engine;
/// - nothing at all goes to the engine's home page.
pub fn resolve_input(input: &str, search: &Search) -> Url {
    let input = input.trim();
    if input.is_empty() {
        return Url::parse(&search.home_url()).unwrap_or_else(|_| search.search_url(""));
    }

    if has_known_scheme(input)
        && let Ok(url) = Url::parse(input)
    {
        return url;
    }

    if let Some(url) = local_file(input) {
        return url;
    }

    if looks_like_host(input) {
        let scheme = if is_local(input) { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{input}")) {
            return url;
        }
    }

    search.search_url(input)
}

/// Whether `input` opens an address rather than a search, as far as its text tells. Unlike
/// [`resolve_input`] this never looks at the disk, so it can run on every key typed: a half
/// typed `\\server\share` must not contact that server.
pub fn is_address(input: &str) -> bool {
    let input = input.trim();
    has_known_scheme(input)
        || std::path::Path::new(input.trim_matches('"')).is_absolute()
        || looks_like_host(input)
}

/// A `file://` URL for an absolute path to an existing file, quoted or not.
fn local_file(input: &str) -> Option<Url> {
    let path = std::path::Path::new(input.trim_matches('"'));
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    Url::from_file_path(path).ok()
}

/// Resolves a command-line argument: an existing file (an HTML file opened from Explorer)
/// becomes a `file://` URL, anything else goes through [`resolve_input`].
pub fn resolve_launch_arg(arg: &str, search: &Search) -> Url {
    let path = std::path::Path::new(arg);
    if path.is_file()
        && let Ok(absolute) = std::path::absolute(path)
        && let Ok(url) = Url::from_file_path(absolute)
    {
        return url;
    }
    resolve_input(arg, search)
}

fn has_known_scheme(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    ["http://", "https://", "file://", "about:", "data:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

fn looks_like_host(input: &str) -> bool {
    if input.contains(char::is_whitespace) {
        return false;
    }
    let host = input.split(['/', '?', '#']).next().unwrap_or_default();
    let host_no_port = host.rsplit_once(':').map_or(host, |(h, _)| h);
    host_no_port.eq_ignore_ascii_case("localhost")
        || (host_no_port.contains('.')
            && !host_no_port.starts_with('.')
            && !host_no_port.ends_with('.'))
}

fn is_local(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("localhost") || lower.starts_with("127.0.0.1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(input: &str) -> Url {
        resolve_input(input, &Search::default())
    }

    #[test]
    fn full_urls_are_kept() {
        assert_eq!(
            resolve("https://www.rust-lang.org/learn").as_str(),
            "https://www.rust-lang.org/learn"
        );
        assert_eq!(resolve("about:blank").as_str(), "about:blank");
    }

    #[test]
    fn bare_hosts_get_https() {
        assert_eq!(resolve("example.com").as_str(), "https://example.com/");
        assert_eq!(resolve("docs.rs/wry").as_str(), "https://docs.rs/wry");
    }

    #[test]
    fn localhost_gets_http() {
        assert_eq!(resolve("localhost:8080").as_str(), "http://localhost:8080/");
    }

    #[test]
    fn text_becomes_a_search() {
        let url = resolve("rust web browser");
        assert_eq!(url.host_str(), Some("duckduckgo.com"));
        assert_eq!(url.query(), Some("q=rust+web+browser"));
    }

    #[test]
    fn addresses_are_told_from_searches() {
        for address in ["example.com", "localhost:8080", "https://a", "about:blank"] {
            assert!(is_address(address), "{address}");
        }
        for search in ["", "rust", "rust web browser", "what is example.com"] {
            assert!(!is_address(search), "{search}");
        }
    }

    #[test]
    fn typed_paths_open_local_files() {
        let file =
            std::env::temp_dir().join(format!("rustsearch-typed-{}.pdf", std::process::id()));
        std::fs::write(&file, b"%PDF-1.4").unwrap();
        let path = file.to_str().unwrap().to_owned();
        let plain = resolve_input(&path, &Search::default());
        let quoted = resolve_input(&format!("\"{path}\""), &Search::default());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(plain.scheme(), "file");
        assert!(plain.path().ends_with(".pdf"));
        assert_eq!(quoted, plain);
        // A path that does not exist is still a search.
        let missing = resolve_input(&path, &Search::default());
        assert_ne!(missing.scheme(), "file");
    }

    #[test]
    fn launch_args_open_files_and_urls() {
        let file =
            std::env::temp_dir().join(format!("rustsearch-test-{}.html", std::process::id()));
        std::fs::write(&file, "<p>hi</p>").unwrap();
        let url = resolve_launch_arg(file.to_str().unwrap(), &Search::default());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(url.scheme(), "file");
        assert!(url.path().ends_with(".html"));

        assert_eq!(
            resolve_launch_arg("https://example.com/", &Search::default()).as_str(),
            "https://example.com/"
        );
    }

    #[test]
    fn empty_input_goes_home() {
        assert_eq!(resolve("   ").as_str(), "https://duckduckgo.com/");
    }
}
