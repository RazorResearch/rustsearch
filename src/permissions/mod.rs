//! What sites ask for (camera, location, notifications…, opening `mailto:` links, starting
//! another application), asked in rustsearch's own prompt instead of the engine's.
//!
//! Permission requests and external applications come from WebView2 (see [`webview2`]).
//! Protocol handlers (`navigator.registerProtocolHandler`, used by Gmail for `mailto:`)
//! are caught in the page by `PAGE_JS`, on every platform, and kept in [`Protocols`].

#[cfg(windows)]
pub mod webview2;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::tabs::TabId;

pub type RequestId = u64;

pub fn next_id() -> RequestId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What a site asks for.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[cfg_attr(not(windows), allow(dead_code))] // permissions and applications: WebView2 only
pub enum Kind {
    Camera,
    Microphone,
    Location,
    Notifications,
    Sensors,
    Clipboard,
    Downloads,
    Files,
    Autoplay,
    Fonts,
    Midi,
    Screens,
    Other,
    /// Opening links of `scheme` with the site's page at `url` (`%s` is the link).
    Protocol {
        scheme: String,
        url: String,
    },
    /// Starting the application registered for `uri`'s scheme.
    App {
        uri: String,
    },
}

impl Kind {
    /// The line shown in the prompt, after "<site> souhaite".
    pub fn label(&self) -> String {
        match self {
            Self::Camera => "Utiliser votre caméra".into(),
            Self::Microphone => "Utiliser votre micro".into(),
            Self::Location => "Connaître votre position".into(),
            Self::Notifications => "Vous envoyer des notifications".into(),
            Self::Sensors => "Utiliser les capteurs de mouvement".into(),
            Self::Clipboard => "Lire le contenu du presse-papiers".into(),
            Self::Downloads => "Télécharger plusieurs fichiers".into(),
            Self::Files => "Modifier des fichiers sur votre ordinateur".into(),
            Self::Autoplay => "Lire du son automatiquement".into(),
            Self::Fonts => "Voir les polices installées".into(),
            Self::Midi => "Contrôler vos appareils MIDI".into(),
            Self::Screens => "Placer des fenêtres sur tous vos écrans".into(),
            Self::Other => "Accéder à une fonction de votre ordinateur".into(),
            Self::Protocol { scheme, .. } => match scheme.as_str() {
                "mailto" => "Ouvrir des liens e-mail".into(),
                "webcal" => "Ouvrir des liens d'agenda".into(),
                "tel" | "sip" => "Ouvrir des liens d'appel".into(),
                "sms" | "smsto" => "Ouvrir des liens SMS".into(),
                "magnet" => "Ouvrir des liens magnet".into(),
                other => format!("Ouvrir les liens {other}:"),
            },
            Self::App { uri } => {
                format!("Ouvrir les liens {}: avec une application", scheme_of(uri))
            }
        }
    }
}

/// A request waiting for an answer, shown when its tab is the active one.
#[derive(Clone, Debug, Serialize)]
pub struct Request {
    pub id: RequestId,
    #[serde(skip)]
    pub tab: TabId,
    /// The host asking, as shown to the user.
    pub site: String,
    #[serde(flatten)]
    pub kind: Kind,
    pub label: String,
}

impl Request {
    pub fn new(tab: TabId, site: String, kind: Kind) -> Self {
        let label = kind.label();
        Self {
            id: next_id(),
            tab,
            site,
            kind,
            label,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// Allowed, and remembered for the site.
    Allow,
    /// Refused, and remembered for the site.
    Block,
    /// Closed without choosing: refused this time only.
    Dismiss,
}

/// The host to show for a URL (`mail.google.com`), or the URL itself.
pub fn site_of(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

fn scheme_of(uri: &str) -> String {
    uri.split_once(':')
        .map_or(uri, |(scheme, _)| scheme)
        .to_ascii_lowercase()
}

/// Schemes a site may handle (the HTML standard's safelist), besides `web+…`.
const SAFE_SCHEMES: &[&str] = &[
    "bitcoin",
    "ftp",
    "ftps",
    "geo",
    "im",
    "irc",
    "ircs",
    "magnet",
    "mailto",
    "matrix",
    "mms",
    "news",
    "nntp",
    "openpgp4fpr",
    "sftp",
    "sip",
    "sms",
    "smsto",
    "ssh",
    "tel",
    "urn",
    "webcal",
    "wtai",
    "xmpp",
];

/// Checks a `registerProtocolHandler` call from the page at `page`: a safe scheme, and an
/// address with `%s` on the page's own site, as the standard requires. Returns the scheme
/// in lower case.
pub fn check_protocol_handler(scheme: &str, url: &str, page: &str) -> Option<String> {
    let scheme = scheme.to_ascii_lowercase();
    let custom = scheme
        .strip_prefix("web+")
        .is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase()));
    if !custom && !SAFE_SCHEMES.contains(&scheme.as_str()) {
        return None;
    }
    let (handler, page) = (Url::parse(url).ok()?, Url::parse(page).ok()?);
    let secure = handler.scheme() == "https"
        || (handler.scheme() == "http" && handler.host_str() == Some("localhost"));
    (secure && handler.origin() == page.origin() && url.contains("%s")).then_some(scheme)
}

/// Schemes never handed to another application, whatever the user answers.
const UNSAFE_APP_SCHEMES: &[&str] = &[
    "file",
    "javascript",
    "vbscript",
    "data",
    "blob",
    "about",
    "ms-msdt",
    "search-ms",
    "search",
    "ms-officecmd",
    "shell",
    "ms-cxh",
    "ms-cxh-full",
];

/// Whether a page may ask to start the application for `uri`.
pub fn may_launch(uri: &str) -> bool {
    let scheme = scheme_of(uri);
    !scheme.is_empty() && !UNSAFE_APP_SCHEMES.contains(&scheme.as_str())
}

/// Starts the application the system has for `uri` (after the user agreed).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn launch(uri: &str) {
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe").arg(uri).spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(uri).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(uri).spawn();
    if let Err(err) = result {
        eprintln!("permissions: could not open {uri}: {err}");
    }
}

/// A site chosen to open links of a scheme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Handler {
    site: String,
    url: String,
}

/// Sites that open `mailto:` and other links, and the ones the user refused.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Protocols {
    #[serde(default)]
    handlers: BTreeMap<String, Handler>,
    /// `"<site> <scheme>"` pairs the user blocked: they are not asked again.
    #[serde(default)]
    blocked: BTreeSet<String>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Protocols {
    pub fn load() -> Self {
        let path = dirs::config_dir().map(|dir| dir.join("rustsearch").join("protocols.json"));
        let mut protocols: Self = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        protocols.path = path;
        protocols
    }

    /// Whether to ask the user about `site` handling `scheme` with `url`.
    pub fn should_ask(&self, site: &str, scheme: &str, url: &str) -> bool {
        let current = self.handlers.get(scheme);
        !self.blocked.contains(&format!("{site} {scheme}"))
            && current.is_none_or(|handler| handler.url != url)
    }

    pub fn allow(&mut self, site: &str, scheme: &str, url: &str) {
        self.blocked.remove(&format!("{site} {scheme}"));
        self.handlers.insert(
            scheme.to_owned(),
            Handler {
                site: site.to_owned(),
                url: url.to_owned(),
            },
        );
        self.save();
    }

    pub fn block(&mut self, site: &str, scheme: &str) {
        self.blocked.insert(format!("{site} {scheme}"));
        self.save();
    }

    /// The page to open for a link such as `mailto:someone@example.com`, if a site
    /// handles its scheme.
    pub fn url_for(&self, link: &str) -> Option<String> {
        let handler = self.handlers.get(&scheme_of(link))?;
        let encoded = utf8_percent_encode(link, NON_ALPHANUMERIC).to_string();
        Some(handler.url.replacen("%s", &encoded, 1))
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let result = (|| -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
            std::fs::rename(tmp, path)
        })();
        if let Err(err) = result {
            eprintln!("permissions: could not save {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GMAIL: &str = "https://mail.google.com/mail/?extsrc=mailto&url=%s";

    #[test]
    fn protocol_handlers_follow_the_standard() {
        let page = "https://mail.google.com/mail/u/0/#inbox";
        assert_eq!(
            check_protocol_handler("mailto", GMAIL, page).as_deref(),
            Some("mailto")
        );
        assert_eq!(
            check_protocol_handler("web+music", "https://mail.google.com/m?%s", page).as_deref(),
            Some("web+music")
        );
        // Another site, no %s, plain http, or a scheme outside the safelist: refused.
        assert!(check_protocol_handler("mailto", "https://evil.example/?u=%s", page).is_none());
        assert!(check_protocol_handler("mailto", "https://mail.google.com/", page).is_none());
        assert!(check_protocol_handler("mailto", "http://mail.google.com/?%s", page).is_none());
        assert!(check_protocol_handler("https", GMAIL, page).is_none());
        assert!(check_protocol_handler("web+", GMAIL, page).is_none());
    }

    #[test]
    fn links_open_with_the_chosen_site() {
        let mut protocols = Protocols::default();
        assert!(protocols.url_for("mailto:a@b.fr").is_none());
        assert!(protocols.should_ask("mail.google.com", "mailto", GMAIL));
        protocols.allow("mail.google.com", "mailto", GMAIL);
        assert!(!protocols.should_ask("mail.google.com", "mailto", GMAIL));
        assert_eq!(
            protocols
                .url_for("MAILTO:a@b.fr?subject=Salut à toi")
                .as_deref(),
            Some(
                "https://mail.google.com/mail/?extsrc=mailto&url=MAILTO%3Aa%40b%2Efr%3Fsubject%3DSalut%20%C3%A0%20toi"
            )
        );
        protocols.block("outlook.live.com", "mailto");
        assert!(!protocols.should_ask(
            "outlook.live.com",
            "mailto",
            "https://outlook.live.com/?%s"
        ));
    }

    #[test]
    fn dangerous_schemes_never_launch() {
        assert!(may_launch("mailto:a@b.fr"));
        assert!(may_launch("zoommtg://zoom.us/join"));
        assert!(!may_launch("ms-msdt:/id PCWDiagnostic"));
        assert!(!may_launch("search-ms:query=x"));
        assert!(!may_launch("FILE:///C:/Windows"));
    }

    #[test]
    fn labels_name_the_link_kind() {
        let kind = Kind::Protocol {
            scheme: "mailto".into(),
            url: GMAIL.into(),
        };
        assert_eq!(kind.label(), "Ouvrir des liens e-mail");
        assert_eq!(
            Kind::App {
                uri: "zoommtg://x".into()
            }
            .label(),
            "Ouvrir les liens zoommtg: avec une application"
        );
    }
}
