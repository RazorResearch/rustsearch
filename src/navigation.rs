//! Turns what the user types in the address bar into a URL to load.

use url::Url;

/// Home page loaded at startup and by the "home" button.
pub const HOME_URL: &str = "https://duckduckgo.com/";

/// Search engine used when the input does not look like an address.
const SEARCH_URL: &str = "https://duckduckgo.com/";

/// Resolves address-bar input to a URL:
/// - a full URL (`https://…`, `file://…`, `about:…`) is used as is;
/// - something that looks like a host (`example.com`, `localhost:8080`) gets `https://`
///   (or `http://` for localhost);
/// - anything else becomes a search query.
pub fn resolve_input(input: &str) -> Url {
    let input = input.trim();
    if input.is_empty() {
        return Url::parse(HOME_URL).expect("HOME_URL is valid");
    }

    if has_known_scheme(input)
        && let Ok(url) = Url::parse(input)
    {
        return url;
    }

    if looks_like_host(input) {
        let scheme = if is_local(input) { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{input}")) {
            return url;
        }
    }

    search_url(input)
}

/// Resolves a command-line argument: an existing file (an HTML file opened from Explorer)
/// becomes a `file://` URL, anything else goes through [`resolve_input`].
pub fn resolve_launch_arg(arg: &str) -> Url {
    let path = std::path::Path::new(arg);
    if path.is_file()
        && let Ok(absolute) = std::path::absolute(path)
        && let Ok(url) = Url::from_file_path(absolute)
    {
        return url;
    }
    resolve_input(arg)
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

fn search_url(query: &str) -> Url {
    let mut url = Url::parse(SEARCH_URL).expect("SEARCH_URL is valid");
    url.query_pairs_mut().append_pair("q", query);
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_urls_are_kept() {
        assert_eq!(
            resolve_input("https://www.rust-lang.org/learn").as_str(),
            "https://www.rust-lang.org/learn"
        );
        assert_eq!(resolve_input("about:blank").as_str(), "about:blank");
    }

    #[test]
    fn bare_hosts_get_https() {
        assert_eq!(
            resolve_input("example.com").as_str(),
            "https://example.com/"
        );
        assert_eq!(resolve_input("docs.rs/wry").as_str(), "https://docs.rs/wry");
    }

    #[test]
    fn localhost_gets_http() {
        assert_eq!(
            resolve_input("localhost:8080").as_str(),
            "http://localhost:8080/"
        );
    }

    #[test]
    fn text_becomes_a_search() {
        let url = resolve_input("rust web browser");
        assert_eq!(url.host_str(), Some("duckduckgo.com"));
        assert_eq!(url.query(), Some("q=rust+web+browser"));
    }

    #[test]
    fn launch_args_open_files_and_urls() {
        let file =
            std::env::temp_dir().join(format!("rustsearch-test-{}.html", std::process::id()));
        std::fs::write(&file, "<p>hi</p>").unwrap();
        let url = resolve_launch_arg(file.to_str().unwrap());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(url.scheme(), "file");
        assert!(url.path().ends_with(".html"));

        assert_eq!(
            resolve_launch_arg("https://example.com/").as_str(),
            "https://example.com/"
        );
    }

    #[test]
    fn empty_input_goes_home() {
        assert_eq!(resolve_input("   ").as_str(), HOME_URL);
    }
}
