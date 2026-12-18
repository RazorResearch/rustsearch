//! Fingerprinting protection: the page script in `fingerprint.js` adds tiny, invisible noise
//! to canvas, WebGL and audio output, hides the graphics card name and rounds down the CPU
//! core count. The noise comes from a random key made once per browser session and the
//! top-level site, so each site sees stable values that no other site shares.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
};

const SCRIPT: &str = include_str!("fingerprint.js");

/// A random key for this browser session.
pub fn session_key() -> String {
    // `RandomState` is seeded from the operating system's random generator.
    let a = RandomState::new().build_hasher().finish();
    let b = RandomState::new().build_hasher().finish();
    format!("{a:016x}{b:016x}")
}

/// The page script for `key`, turned off on `disabled_sites` (where the user turned shields
/// off).
pub fn script<'a>(key: &str, disabled_sites: impl IntoIterator<Item = &'a String>) -> String {
    let disabled: Vec<&String> = disabled_sites.into_iter().collect();
    let disabled = serde_json::to_string(&disabled).unwrap_or_else(|_| "[]".to_owned());
    SCRIPT
        .replace("__RUSTSEARCH_KEY__", key)
        .replace("__RUSTSEARCH_DISABLED__", &disabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_keys_are_random() {
        let key = session_key();
        assert_eq!(key.len(), 32);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(key, session_key());
    }

    #[test]
    fn script_gets_key_and_disabled_sites() {
        let sites = ["example.com".to_owned(), "a\"b".to_owned()];
        let js = script("0123abcd", &sites);
        assert!(js.contains(r#"const KEY = "0123abcd";"#));
        assert!(js.contains(r#"const DISABLED = ["example.com","a\"b"];"#));
        assert!(!js.contains("__RUSTSEARCH_"));
    }
}
