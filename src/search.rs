//! Search engines: the one used for searches typed in the address bar, whose home page is
//! also the browser's home page. The choice is saved in `rustsearch/search.json` in the
//! config folder.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

/// A built-in search engine. `{query}` in `search` is replaced by the encoded query.
#[derive(Serialize)]
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    /// Short description shown in the settings panel.
    pub about: &'static str,
    #[serde(skip)]
    search: &'static str,
    pub home: &'static str,
}

pub const ENGINES: &[Engine] = &[
    Engine {
        id: "duckduckgo",
        name: "DuckDuckGo",
        about: "Ne vous piste pas",
        search: "https://duckduckgo.com/?q={query}",
        home: "https://duckduckgo.com/",
    },
    Engine {
        id: "brave",
        name: "Brave Search",
        about: "Index indépendant, sans pistage",
        search: "https://search.brave.com/search?q={query}",
        home: "https://search.brave.com/",
    },
    Engine {
        id: "startpage",
        name: "Startpage",
        about: "Résultats de Google, sans pistage",
        search: "https://www.startpage.com/do/search?q={query}",
        home: "https://www.startpage.com/",
    },
    Engine {
        id: "qwant",
        name: "Qwant",
        about: "Européen, sans pistage",
        search: "https://www.qwant.com/?q={query}",
        home: "https://www.qwant.com/",
    },
    Engine {
        id: "ecosia",
        name: "Ecosia",
        about: "Finance la plantation d'arbres",
        search: "https://www.ecosia.org/search?q={query}",
        home: "https://www.ecosia.org/",
    },
    Engine {
        id: "google",
        name: "Google",
        about: "Le plus utilisé",
        search: "https://www.google.com/search?q={query}",
        home: "https://www.google.com/",
    },
    Engine {
        id: "bing",
        name: "Bing",
        about: "Le moteur de Microsoft",
        search: "https://www.bing.com/search?q={query}",
        home: "https://www.bing.com/",
    },
];

/// Id of the custom engine, whose address the user types (with `%s` for the query).
pub const CUSTOM: &str = "custom";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Settings {
    /// An id from [`ENGINES`], or [`CUSTOM`]. Unknown ids fall back to the first engine.
    #[serde(default)]
    engine: String,
    /// The custom engine's address, such as `https://example.com/search?q=%s`.
    #[serde(default)]
    custom: Option<String>,
}

pub struct Search {
    settings: Settings,
    /// Where the choice is saved; `None` keeps it in memory (tests).
    path: Option<PathBuf>,
}

impl Default for Search {
    /// The default engine, not saved anywhere.
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            path: None,
        }
    }
}

impl Search {
    pub fn load() -> Self {
        let path = dirs::config_dir().map(|dir| dir.join("rustsearch").join("search.json"));
        let settings = path
            .as_deref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { settings, path }
    }

    /// The selected built-in engine, or `None` for the custom one.
    fn engine(&self) -> Option<&'static Engine> {
        if self.custom_template().is_some() {
            return None;
        }
        Some(
            ENGINES
                .iter()
                .find(|e| e.id == self.settings.engine)
                .unwrap_or(&ENGINES[0]),
        )
    }

    fn custom_template(&self) -> Option<&str> {
        (self.settings.engine == CUSTOM)
            .then_some(self.settings.custom.as_deref())
            .flatten()
    }

    pub fn current_id(&self) -> &str {
        self.engine().map_or(CUSTOM, |e| e.id)
    }

    /// Name shown in the address bar ("Rechercher avec …").
    pub fn name(&self) -> String {
        match self.engine() {
            Some(engine) => engine.name.to_owned(),
            None => self
                .home_url()
                .parse::<Url>()
                .ok()
                .and_then(|url| {
                    url.host_str()
                        .map(|h| h.trim_start_matches("www.").to_owned())
                })
                .unwrap_or_else(|| "votre moteur".to_owned()),
        }
    }

    pub fn custom(&self) -> Option<&str> {
        self.settings.custom.as_deref()
    }

    /// The address that searches for `query`.
    pub fn search_url(&self, query: &str) -> Url {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let address = match self.custom_template() {
            Some(template) => template.replace("%s", &encoded),
            None => self
                .engine()
                .map_or("", |e| e.search)
                .replace("{query}", &encoded),
        };
        Url::parse(&address).unwrap_or_else(|_| {
            let fallback = ENGINES[0].search.replace("{query}", &encoded);
            Url::parse(&fallback).expect("built-in engines are valid")
        })
    }

    /// The engine's home page, used as the browser's home page.
    pub fn home_url(&self) -> String {
        match (self.engine(), self.custom_template()) {
            (Some(engine), _) => engine.home.to_owned(),
            (None, Some(template)) => Url::parse(&template.replace("%s", ""))
                .map(|url| format!("{}/", url.origin().ascii_serialization()))
                .unwrap_or_else(|_| ENGINES[0].home.to_owned()),
            (None, None) => ENGINES[0].home.to_owned(),
        }
    }

    /// Selects a built-in engine. Returns `false` for an unknown id.
    pub fn select(&mut self, id: &str) -> bool {
        if !ENGINES.iter().any(|e| e.id == id) {
            return false;
        }
        self.settings.engine = id.to_owned();
        self.save();
        true
    }

    /// Selects a custom engine from its address, with `%s` where the query goes.
    pub fn select_custom(&mut self, template: &str) -> Result<(), &'static str> {
        let template = template.trim();
        if !template.contains("%s") {
            return Err("L'adresse doit contenir %s à l'endroit de la recherche.");
        }
        let url = Url::parse(&template.replace("%s", "test"))
            .map_err(|_| "Cette adresse n'est pas valide.")?;
        if !matches!(url.scheme(), "https" | "http") || url.host_str().is_none() {
            return Err("L'adresse doit commencer par https://");
        }
        self.settings.engine = CUSTOM.to_owned();
        self.settings.custom = Some(template.to_owned());
        self.save();
        Ok(())
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let result = (|| {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(path, serde_json::to_vec_pretty(&self.settings)?)
        })();
        if let Err(err) = result {
            eprintln!("search: could not save the search engine: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duckduckgo_by_default() {
        let search = Search::default();
        assert_eq!(search.current_id(), "duckduckgo");
        assert_eq!(search.home_url(), "https://duckduckgo.com/");
        assert_eq!(
            search.search_url("rust & wry").as_str(),
            "https://duckduckgo.com/?q=rust+%26+wry"
        );
    }

    #[test]
    fn built_in_engines_are_valid() {
        let mut search = Search::default();
        for engine in ENGINES {
            assert!(search.select(engine.id));
            assert_eq!(search.name(), engine.name);
            let url = search.search_url("été 2026");
            assert_eq!(url.scheme(), "https");
            assert!(url.as_str().contains("%C3%A9t%C3%A9+2026"), "{url}");
            assert!(Url::parse(&search.home_url()).is_ok());
        }
        assert!(!search.select("nope"));
    }

    #[test]
    fn custom_engines() {
        let mut search = Search::default();
        assert!(
            search.select_custom("https://example.com/search").is_err(),
            "no %s"
        );
        assert!(search.select_custom("javascript:alert(%s)").is_err());
        assert!(search.select_custom("ftp://example.com/?q=%s").is_err());
        search
            .select_custom("https://www.example.com/find?lang=fr&q=%s")
            .unwrap();
        assert_eq!(search.current_id(), CUSTOM);
        assert_eq!(search.name(), "example.com");
        assert_eq!(search.home_url(), "https://www.example.com/");
        assert_eq!(
            search.search_url("a b").as_str(),
            "https://www.example.com/find?lang=fr&q=a+b"
        );
        // Picking a built-in engine keeps the custom address for later.
        search.select("qwant");
        assert_eq!(search.current_id(), "qwant");
        assert_eq!(
            search.custom(),
            Some("https://www.example.com/find?lang=fr&q=%s")
        );
    }

    #[test]
    fn unknown_saved_engine_falls_back() {
        let search = Search {
            settings: Settings {
                engine: "gone".into(),
                custom: None,
            },
            path: None,
        };
        assert_eq!(search.current_id(), "duckduckgo");
    }
}
