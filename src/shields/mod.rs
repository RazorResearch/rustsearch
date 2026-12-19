//! Shields: ad and tracker blocking plus privacy protections, in the spirit of Brave.
//!
//! - Network blocking uses [adblock-rust](https://github.com/brave/adblock-rust) (the engine
//!   behind Brave) with EasyList and EasyPrivacy. Lists are downloaded and compiled in the
//!   background (see [`lists`]); pages load unfiltered until the engine is ready.
//! - Cosmetic filtering hides the leftover ad boxes the lists describe for a site.
//! - Tracking parameters are removed from the URLs the user navigates to (see [`privacy`]).
//! - Shields can be turned off per site; that choice is saved to disk.
//!
//! The request interception itself is platform specific: see [`webview2`] (Windows only).

pub mod fingerprint;
pub mod lists;
pub mod privacy;
#[cfg(windows)]
pub mod webview2;

use std::{collections::BTreeSet, fs, path::PathBuf};

use adblock::{Engine, request::Request};
use serde::{Deserialize, Serialize};
use url::Url;

/// Shields state, shared (on the UI thread) between the browser and the request filters.
pub struct Shields {
    engine: Option<Engine>,
    settings: Settings,
    /// Random key of this browser session, for the fingerprinting protection.
    fingerprint_key: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    /// Sites (host names) where the user turned shields off.
    #[serde(default)]
    disabled_sites: BTreeSet<String>,
}

impl Shields {
    pub fn load() -> Self {
        let settings = settings_path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            engine: None,
            settings,
            fingerprint_key: fingerprint::session_key(),
        }
    }

    /// The fingerprinting protection script, off on the sites where shields are off.
    pub fn fingerprint_script(&self) -> String {
        fingerprint::script(&self.fingerprint_key, &self.settings.disabled_sites)
    }

    /// Installs a compiled engine produced by [`lists::spawn_loader`].
    pub fn set_engine(&mut self, serialized: &[u8]) {
        let mut engine = Engine::default();
        match engine.deserialize(serialized) {
            Ok(()) => self.engine = Some(engine),
            Err(err) => eprintln!("shields: could not load filter engine: {err:?}"),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.engine.is_some()
    }

    /// Whether shields are on for the page at `page_url`.
    pub fn enabled_for(&self, page_url: &str) -> bool {
        site_of(page_url).is_none_or(|site| !self.settings.disabled_sites.contains(&site))
    }

    /// Turns shields on or off for the site of `page_url`. Returns the new state.
    pub fn toggle_site(&mut self, page_url: &str) -> bool {
        let Some(site) = site_of(page_url) else {
            return true;
        };
        let enabled = self.flip(site);
        self.save();
        enabled
    }

    fn flip(&mut self, site: String) -> bool {
        if self.settings.disabled_sites.remove(&site) {
            true
        } else {
            self.settings.disabled_sites.insert(site);
            false
        }
    }

    /// Whether a request made by the page at `page_url` should be blocked.
    /// `request_type` uses adblock's names: "script", "image", "xmlhttprequest", …
    #[cfg_attr(not(windows), allow(dead_code))] // called by the Windows request filter
    pub fn should_block(&self, url: &str, page_url: &str, request_type: &str) -> bool {
        let Some(engine) = &self.engine else {
            return false;
        };
        if !self.enabled_for(page_url) {
            return false;
        }
        Request::new(url, page_url, request_type, "GET")
            .map(|request| engine.check_network_request(&request).should_block())
            .unwrap_or(false)
    }

    /// CSS hiding the ad elements the filter lists name for this page, if any.
    pub fn cosmetic_css(&self, page_url: &str) -> Option<String> {
        let engine = self.engine.as_ref()?;
        if !self.enabled_for(page_url) {
            return None;
        }
        let resources = engine.url_cosmetic_resources(page_url);
        hiding_css(resources.hide_selectors.iter())
    }

    /// CSS hiding the elements that generic rules (`##.ad-banner`) match, among the given
    /// classes and ids of the page.
    pub fn generic_css(
        &self,
        page_url: &str,
        classes: &[String],
        ids: &[String],
    ) -> Option<String> {
        let engine = self.engine.as_ref()?;
        if !self.enabled_for(page_url) {
            return None;
        }
        let resources = engine.url_cosmetic_resources(page_url);
        if resources.generichide {
            return None;
        }
        let selectors = engine.hidden_class_id_selectors(classes, ids, &resources.exceptions);
        hiding_css(selectors.iter())
    }

    fn save(&self) {
        let Some(path) = settings_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        match serde_json::to_vec_pretty(&self.settings) {
            Ok(bytes) => {
                if let Err(err) = fs::write(&path, bytes) {
                    eprintln!("shields: could not save settings: {err}");
                }
            }
            Err(err) => eprintln!("shields: could not encode settings: {err}"),
        }
    }
}

/// One rule per selector: an invalid selector then only drops its own rule.
fn hiding_css<'a>(selectors: impl Iterator<Item = &'a String>) -> Option<String> {
    let css: Vec<String> = selectors
        .map(|selector| format!("{selector}{{display:none!important}}"))
        .collect();
    (!css.is_empty()).then(|| css.join("\n"))
}

/// The site a shields setting applies to: the page's host name, without `www.`.
pub fn site_of(page_url: &str) -> Option<String> {
    if crate::whats_new::is_internal(page_url) {
        return None; // the browser's own pages are not sites
    }
    let url = Url::parse(page_url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    Some(host.strip_prefix("www.").map(str::to_owned).unwrap_or(host))
}

fn settings_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("rustsearch").join("shields.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shields_with(rules: &str) -> Shields {
        let engine = Engine::new_with_list_text(rules);
        let mut shields = Shields {
            engine: None,
            settings: Settings::default(),
            fingerprint_key: String::new(),
        };
        shields.set_engine(&engine.serialize());
        shields
    }

    #[test]
    fn blocks_listed_requests_only() {
        let shields = shields_with("||ads.example.net^\n##.banner-ad");
        let page = "https://news.example.com/article";
        assert!(shields.should_block("https://ads.example.net/a.js", page, "script"));
        assert!(!shields.should_block("https://cdn.example.com/app.js", page, "script"));
    }

    #[test]
    fn hides_generic_ad_slots() {
        let shields = shields_with("##.banner-ad\n###sidebar-ad");
        let page = "https://news.example.com/";
        let css = shields
            .generic_css(
                page,
                &["banner-ad".into(), "article".into()],
                &["sidebar-ad".into()],
            )
            .unwrap();
        assert!(css.contains(".banner-ad{display:none!important}"));
        assert!(css.contains("#sidebar-ad{display:none!important}"));
        assert!(!css.contains("article"));
    }

    #[test]
    fn nothing_is_blocked_on_disabled_sites() {
        let mut shields = shields_with("||ads.example.net^");
        let page = "https://www.news.example.com/";
        assert!(!shields.toggle_in_memory(page));
        assert!(!shields.should_block("https://ads.example.net/a.js", page, "script"));
        assert!(shields.toggle_in_memory(page));
        assert!(shields.should_block("https://ads.example.net/a.js", page, "script"));
    }

    #[test]
    fn nothing_is_blocked_before_the_engine_is_ready() {
        let shields = Shields {
            engine: None,
            settings: Settings::default(),
            fingerprint_key: String::new(),
        };
        assert!(!shields.should_block("https://ads.example.net/a.js", "https://a.com/", "script"));
    }

    #[test]
    fn site_ignores_www_and_non_web_urls() {
        assert_eq!(
            site_of("https://www.Example.com/x").as_deref(),
            Some("example.com")
        );
        assert_eq!(site_of("about:blank"), None);
    }

    impl Shields {
        /// Like `toggle_site`, without writing the user's settings file.
        fn toggle_in_memory(&mut self, page_url: &str) -> bool {
            self.flip(site_of(page_url).unwrap())
        }
    }
}
