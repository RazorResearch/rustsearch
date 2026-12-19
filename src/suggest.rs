//! Address bar suggestions, from the bookmarks and the history.
//!
//! Everything is computed on this computer: what the user types is not sent anywhere before
//! they press Enter, not even to the search engine.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::library::{HistoryEntry, Library};

const DAY: f64 = 86_400.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bookmark,
    History,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Suggestion {
    pub kind: Kind,
    pub url: String,
    pub title: String,
}

/// The `limit` pages that match `input` best. Every word typed must be in the page's address
/// or title, in any order, whatever the case and the accents. `now` is a Unix time in seconds.
pub fn find(library: &Library, input: &str, limit: usize, now: u64) -> Vec<Suggestion> {
    let query = fold(short_address(input.trim()));
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }

    // The same page with and without `www.`, `https` or a final slash is suggested once.
    let mut visits: HashMap<&str, &HistoryEntry> = HashMap::new();
    for entry in library.history() {
        visits.entry(short_address(&entry.url)).or_insert(entry);
    }

    let mut seen = HashSet::new();
    let bookmarks = library
        .bookmarks()
        .iter()
        .map(|b| (Kind::Bookmark, b.url.as_str(), b.title.as_str()));
    let history = library
        .history()
        .iter()
        .map(|e| (Kind::History, e.url.as_str(), e.title.as_str()));
    let mut found: Vec<(f64, Kind, &str, &str)> = Vec::new();
    for (kind, url, title) in bookmarks.chain(history) {
        let address = short_address(url);
        if !seen.insert(address) {
            continue;
        }
        let Some(mut score) = match_score(&words, &fold(address), &fold(title)) else {
            continue;
        };
        if kind == Kind::Bookmark {
            score += 25.0;
        }
        if let Some(entry) = visits.get(address) {
            let days = now.saturating_sub(entry.last_visit) as f64 / DAY;
            score += (f64::from(entry.visits).ln_1p() * 8.0).min(40.0);
            score += 20.0 * 0.5_f64.powf(days / 7.0);
        }
        found.push((score, kind, url, title));
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found
        .into_iter()
        .take(limit)
        .map(|(_, kind, url, title)| Suggestion {
            kind,
            url: url.to_owned(),
            title: title.to_owned(),
        })
        .collect()
}

/// How well the words match a page, or `None` if one of them is missing.
fn match_score(words: &[&str], address: &str, title: &str) -> Option<f64> {
    let host_len = address.find(['/', '?', '#']).unwrap_or(address.len());
    let mut total = 0.0;
    for word in words {
        let in_address = address
            .match_indices(word)
            .map(|(at, _)| match at {
                0 => 100.0,
                _ if !starts_word(address, at) => 10.0,
                _ if at < host_len => 60.0,
                _ => 30.0,
            })
            .fold(0.0, f64::max);
        let in_title = title
            .match_indices(word)
            .map(|(at, _)| if starts_word(title, at) { 50.0 } else { 10.0 })
            .fold(0.0, f64::max);
        let best = f64::max(in_address, in_title);
        // A single letter is in nearly every page: it only counts at the start of a word.
        if best == 0.0 || (best <= 10.0 && word.chars().nth(1).is_none()) {
            return None;
        }
        total += best;
    }
    // A site's home page goes before its other pages.
    let home = if host_len == address.len() { 15.0 } else { 0.0 };
    Some(total / words.len() as f64 + home)
}

fn starts_word(text: &str, at: usize) -> bool {
    !text[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

/// The address as people type it: without scheme, `www.` and final slash.
fn short_address(url: &str) -> &str {
    let rest = ["https://", "http://", "file:///"]
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme))
        .unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.strip_suffix('/').unwrap_or(rest)
}

/// Lowercase, without the accents of French and its neighbours.
fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => folded.push('a'),
            'ç' => folded.push('c'),
            'è' | 'é' | 'ê' | 'ë' => folded.push('e'),
            'ì' | 'í' | 'î' | 'ï' => folded.push('i'),
            'ñ' => folded.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => folded.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => folded.push('u'),
            'ÿ' | 'ý' => folded.push('y'),
            // Combining accents, for text that stores them apart from the letter.
            '\u{300}'..='\u{36f}' => {}
            c => folded.push(c),
        }
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 2_000_000_000;

    fn library() -> Library {
        let mut lib = Library::in_memory();
        for (url, title) in [
            ("https://www.lemonde.fr/", "Le Monde.fr - Actualités"),
            ("https://www.lemonde.fr/economie/", "Économie - Le Monde"),
            ("https://github.com/", "GitHub"),
            ("https://github.com/tauri-apps/wry", "tauri-apps/wry"),
            ("https://doc.rust-lang.org/book/", "The Rust Book"),
        ] {
            lib.record_visit(url, title);
        }
        lib
    }

    fn urls(lib: &Library, input: &str) -> Vec<String> {
        find(lib, input, 6, NOW)
            .into_iter()
            .map(|s| s.url)
            .collect()
    }

    #[test]
    fn the_start_of_an_address_finds_the_home_page_first() {
        let expected = ["https://github.com/", "https://github.com/tauri-apps/wry"];
        for typed in [
            "git",
            "GitHub",
            "https://git",
            "www.git",
            "https://github.com/",
        ] {
            assert_eq!(urls(&library(), typed), expected, "{typed}");
        }
    }

    #[test]
    fn titles_match_without_accents_and_in_any_order() {
        let expected = ["https://www.lemonde.fr/economie/"];
        for typed in ["économie", "ECONOMIE", "monde eco", "eco monde"] {
            assert_eq!(urls(&library(), typed), expected, "{typed}");
        }
    }

    #[test]
    fn every_word_must_match() {
        assert!(urls(&library(), "rust monde").is_empty());
        assert!(urls(&library(), "   ").is_empty());
        assert!(urls(&library(), "https://").is_empty());
        // "u" is inside several words, but starts none.
        assert!(urls(&library(), "u").is_empty());
    }

    #[test]
    fn bookmarks_come_first_and_only_once() {
        let mut lib = library();
        lib.record_visit("https://docs.rs/", "Docs.rs");
        lib.toggle_bookmark("http://doc.rust-lang.org/book", "Le livre de Rust");
        let found = find(&lib, "doc", 6, NOW);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, Kind::Bookmark);
        assert_eq!(found[0].title, "Le livre de Rust");
        assert_eq!(found[1].url, "https://docs.rs/");
    }

    #[test]
    fn pages_visited_often_come_first() {
        let mut lib = Library::in_memory();
        for _ in 0..10 {
            lib.record_visit("https://forum.example.org/a", "");
        }
        lib.record_visit("https://forum.example.org/b", "");
        assert_eq!(urls(&lib, "forum")[0], "https://forum.example.org/a");
    }

    #[test]
    fn the_list_is_limited() {
        let mut lib = Library::in_memory();
        for i in 0..20 {
            lib.record_visit(&format!("https://a.com/{i}"), "");
        }
        assert_eq!(find(&lib, "a.com", 4, NOW).len(), 4);
    }
}
