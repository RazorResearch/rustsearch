//! rustsearch: a minimal web browser with tabs.
//!
//! The window has no system decorations. It holds:
//! - `toolbar`: one webview for the tab strip (which is also the title bar) and the
//!   navigation bar, written in HTML (`src/ui/toolbar.html`);
//! - one content webview per tab. Only the active tab's webview is visible.
//!
//! The toolbar talks to Rust through IPC (`window.ipc.postMessage`). Content webviews only
//! get a small script (keyboard shortcuts, cosmetic filtering request), and their IPC accepts
//! nothing else. The shields (ad and tracker blocking, see `shields`) filter every request
//! of the content webviews and are configured from a panel opened from the toolbar.
//! Events from the webviews are forwarded to the event loop as `UserEvent`s. While the window
//! is not maximized, a thin border around the webviews is left uncovered so the window itself
//! receives the mouse there and can be resized.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chrome;
mod default_browser;
mod discord;
mod downloads;
mod instance;
mod library;
mod navigation;
mod permissions;
mod profile;
mod search;
mod shields;
mod suggest;
mod system;
mod tabs;
mod updater;
mod whats_new;

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use serde::Deserialize;
use shields::Shields;
use tabs::{TabId, Tabs};
use tao::{
    dpi::LogicalSize,
    event::{ElementState, Event, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Theme, Window, WindowBuilder},
};
use wry::{
    DragDropEvent, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, dpi,
};

/// Height of the toolbar webview: tab strip (38 px) + navigation bar (44 px).
const TOOLBAR_HEIGHT: f64 = 82.0;
const TOOLBAR_HTML: &str = include_str!("ui/toolbar.html");
const SHIELDS_HTML: &str = include_str!("ui/shields.html");
const PANEL_WIDTH: f64 = 320.0;
const PANEL_HEIGHT: f64 = 440.0;
const LIBRARY_HTML: &str = include_str!("ui/library.html");
const LIBRARY_WIDTH: f64 = 400.0;
const LIBRARY_HEIGHT: f64 = 540.0;
const DOWNLOADS_HTML: &str = include_str!("ui/downloads.html");
const DOWNLOADS_WIDTH: f64 = 380.0;
const DOWNLOADS_HEIGHT: f64 = 460.0;
const SETTINGS_HTML: &str = include_str!("ui/settings.html");
const SETTINGS_WIDTH: f64 = 360.0;
const SETTINGS_HEIGHT: f64 = 560.0;
const DEFAULT_BROWSER_HTML: &str = include_str!("ui/default_browser.html");
const PROMPT_WIDTH: f64 = 440.0;
const PROMPT_HEIGHT: f64 = 176.0;
/// Delay before asking to become the default browser, so the first page shows first.
const PROMPT_DELAY: Duration = Duration::from_secs(2);
const PERMISSION_HTML: &str = include_str!("ui/permission.html");
const PERMISSION_WIDTH: f64 = 380.0;
const PERMISSION_HEIGHT: f64 = 172.0;
const SUGGESTIONS_HTML: &str = include_str!("ui/suggestions.html");
/// The list is as wide as the address bar, but not narrower than this.
const SUGGESTIONS_MIN_WIDTH: f64 = 360.0;
const SUGGESTION_ROW: f64 = 36.0;
/// Padding and borders above and below the rows.
const SUGGESTIONS_FRAME: f64 = 14.0;
/// Rows of the list: what was typed, then the pages found.
const SUGGESTIONS_MAX_ROWS: usize = 8;

/// Injected in every page:
/// - asks for the page's cosmetic filters (CSS hiding ad slots), as early as possible, then
///   reports the classes and ids the page uses so generic ad-slot rules can be applied;
/// - exposes the Global Privacy Control signal, also sent as the `Sec-GPC` header;
/// - forwards browser shortcuts (the page has keyboard focus most of the time).
///
/// Only these messages are accepted from pages; see `PageMessage`.
const PAGE_JS: &str = r##"
(() => {
const post = (msg) => window.ipc.postMessage(JSON.stringify(msg));
post({ msg: "cosmetic" });
Object.defineProperty(Navigator.prototype, "globalPrivacyControl", { get: () => true });

// Classes and ids not reported yet, sent in batches.
const seen = new Set();
const pending = { classes: new Set(), ids: new Set() };
let timer = 0;
const flush = () => {
  timer = 0;
  if (!pending.classes.size && !pending.ids.size) return;
  post({ msg: "classids", classes: [...pending.classes], ids: [...pending.ids] });
  pending.classes.clear();
  pending.ids.clear();
};
const collect = (el) => {
  if (seen.size > 50000) return;
  if (el.id && !seen.has("#" + el.id)) { seen.add("#" + el.id); pending.ids.add(el.id); }
  for (const c of el.classList) {
    if (!seen.has("." + c)) { seen.add("." + c); pending.classes.add(c); }
  }
};
const scan = (root) => {
  if (root.nodeType !== 1) return;
  collect(root);
  for (const el of root.querySelectorAll("[id],[class]")) collect(el);
  if (!timer) timer = setTimeout(flush, 250);
};
document.addEventListener("DOMContentLoaded", () => {
  scan(document.documentElement);
  new MutationObserver((records) => {
    for (const r of records) for (const node of r.addedNodes) scan(node);
  }).observe(document.documentElement, { childList: true, subtree: true });
});

window.addEventListener("keydown", (e) => {
  if (!e.ctrlKey || e.altKey || e.metaKey) return;
  const key = e.key.toLowerCase();
  const cmd = key === "t" ? "newtab"
    : key === "w" ? "closetab"
    : key === "l" ? "focusaddress"
    : key === "tab" ? (e.shiftKey ? "prevtab" : "nexttab")
    : key === "d" ? "togglebookmark"
    : key === "h" ? "history"
    : key === "o" && e.shiftKey ? "bookmarks"
    : key === "j" ? "downloads"
    : null;
  if (cmd) {
    e.preventDefault();
    e.stopImmediatePropagation();
    post({ msg: cmd });
  }
}, true);

// A site asking to open links (Gmail and mailto:) is asked in rustsearch's prompt.
if (window === window.top && Navigator.prototype.registerProtocolHandler) {
  const register = function registerProtocolHandler(scheme, url) {
    post({ msg: "protocolhandler", scheme: String(scheme), url: new URL(url, location.href).href });
  };
  Object.defineProperty(Navigator.prototype, "registerProtocolHandler", {
    value: register, writable: true, configurable: true,
  });
}
})();
"##;

/// Interface color (#39393b): window background, visible in the resize border. Matches
/// `--strip` in toolbar.html.
const CHROME: (u8, u8, u8, u8) = (0x39, 0x39, 0x3b, 0xff);

/// Commands sent by the toolbar.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
enum Command {
    Navigate {
        input: String,
    },
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    NewTab,
    /// The user typed `input` in the address bar, which starts at `x` in the toolbar.
    Suggest {
        input: String,
        x: f64,
        width: f64,
    },
    /// The arrow keys moved to this row of the suggestions.
    SuggestSelect {
        index: usize,
    },
    SuggestClose,
    /// The suggestion list has loaded and waits for its content.
    SuggestReady,
    /// A row of the suggestions was clicked.
    SuggestOpen {
        input: String,
        newtab: bool,
    },
    /// Closes the given tab, or the active one.
    CloseTab {
        id: Option<TabId>,
    },
    SelectTab {
        id: TabId,
    },
    /// Moves a tab to a new position in the strip (drag and drop).
    MoveTab {
        id: TabId,
        index: usize,
    },
    NextTab,
    PrevTab,
    FocusAddress,
    /// Opens or closes the shields panel, aligned on the toolbar button ending at `x`.
    Shields {
        x: f64,
    },
    /// Adds the active page to the bookmarks, or removes it.
    ToggleBookmark,
    /// Opens the bookmarks and history panel on `view`, aligned on the toolbar button ending
    /// at `x` (asked from the toolbar when unknown, for keyboard shortcuts in pages).
    Library {
        x: Option<f64>,
        view: LibraryView,
    },
    /// The library panel has loaded and waits for its content.
    LibraryReady,
    /// From the library panel.
    OpenUrl {
        url: String,
        newtab: bool,
    },
    RemoveBookmark {
        url: String,
    },
    RemoveHistory {
        url: String,
    },
    ClearHistory,
    /// Opens or closes the downloads panel, like `Library`.
    Downloads {
        x: Option<f64>,
    },
    DownloadsReady,
    OpenDownload {
        id: downloads::DownloadId,
    },
    ShowDownload {
        id: downloads::DownloadId,
    },
    CancelDownload {
        id: downloads::DownloadId,
    },
    RemoveDownload {
        id: downloads::DownloadId,
    },
    ClearDownloads,
    OpenDownloadsFolder,
    /// Opens or closes the settings panel, aligned on the toolbar button ending at `x`.
    Settings {
        x: f64,
    },
    SettingsReady,
    SetSearchEngine {
        id: String,
    },
    /// A custom search engine, from its address with `%s` for the query.
    SetCustomSearch {
        template: String,
    },
    /// From the settings panel: opens the "what's new" page.
    OpenWhatsNew,
    ToggleShields,
    PanelReady,
    ClosePanel,
    /// Restarts the browser to run an update that was already installed.
    RestartToUpdate,
    /// From the default browser prompt: make rustsearch the default browser.
    SetDefaultBrowser,
    /// From the default browser prompt: close it, and maybe never ask again.
    DismissDefaultPrompt {
        never: bool,
    },
    /// The permission prompt is ready for its request.
    PermissionReady,
    /// The user's answer in the permission prompt.
    PermissionAnswer {
        id: permissions::RequestId,
        answer: permissions::Answer,
    },
    Drag,
    Minimize,
    Maximize,
    Close,
}

/// The only messages a web page may send: keyboard shortcuts and cosmetic filter requests.
#[derive(Debug, Deserialize)]
#[serde(tag = "msg", rename_all = "lowercase")]
enum PageMessage {
    Cosmetic,
    ClassIds {
        classes: Vec<String>,
        ids: Vec<String>,
    },
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    FocusAddress,
    ToggleBookmark,
    History,
    Bookmarks,
    Downloads,
    ProtocolHandler {
        scheme: String,
        url: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum LibraryView {
    Bookmarks,
    History,
}

/// The panel shown below the toolbar, if any.
#[derive(Clone, Copy, PartialEq)]
enum PanelKind {
    Shields,
    Library,
    Downloads,
    Settings,
}

struct Panel {
    kind: PanelKind,
    webview: WebView,
}

/// The address bar suggestions. Kept, hidden, between two uses so it follows the typing.
struct SuggestionList {
    webview: WebView,
    visible: bool,
    /// What the list shows, as JSON, for when its page has loaded.
    content: String,
}

/// Events delivered to the event loop from webview callbacks.
#[derive(Debug)]
enum UserEvent {
    Command(Command),
    PageLoad {
        tab: TabId,
        url: String,
        loading: bool,
    },
    TitleChanged {
        tab: TabId,
        title: String,
    },
    /// A page asked to open a link in a new window (`target="_blank"`, `window.open`).
    OpenInNewTab(String),
    /// rustsearch was started again with this page while already running.
    Launched(String),
    /// A page asks for a permission (camera, location…); WebView2 holds it until answered.
    #[cfg_attr(not(windows), allow(dead_code))]
    Permission(permissions::Request),
    /// A page wants to start the application for `uri` (WebView2 cancelled it).
    #[cfg_attr(not(windows), allow(dead_code))]
    ExternalApp {
        tab: TabId,
        uri: String,
        origin: String,
    },
    /// A page called `navigator.registerProtocolHandler`.
    ProtocolHandler {
        tab: TabId,
        page: String,
        scheme: String,
        url: String,
    },
    /// Loads `url` in a tab (used to replace a navigation by its cleaned-up URL).
    LoadUrl {
        tab: TabId,
        url: String,
    },
    /// The shields blocked a request of this tab (request filtering is Windows only).
    #[cfg_attr(not(windows), allow(dead_code))]
    Blocked(TabId),
    /// A page asks for its cosmetic filters.
    Cosmetic {
        tab: TabId,
        url: String,
    },
    /// A page reports classes and ids it uses, for generic cosmetic filters.
    ClassIds {
        tab: TabId,
        url: String,
        classes: Vec<String>,
        ids: Vec<String>,
    },
    /// A compiled filter engine is ready (see `shields::lists`).
    ShieldsEngine(Vec<u8>),
    /// A new version was installed and runs after a restart (see `updater`).
    UpdateInstalled(String),
    /// rustsearch is not the default browser: show the prompt.
    AskDefaultBrowser,
    Download(downloads::Event),
}

struct Browser {
    window: Window,
    toolbar: WebView,
    tabs: Tabs<WebView>,
    proxy: EventLoopProxy<UserEvent>,
    shields: Rc<RefCell<Shields>>,
    panel: Option<Panel>,
    suggestions: Option<SuggestionList>,
    /// History and bookmarks.
    library: library::Library,
    downloads: downloads::Downloads,
    /// The search engine, also giving the home page.
    search: search::Search,
    /// When the panel last closed: clicking the shields button closes it through `blur`
    /// just before the click arrives, and that click must not reopen it.
    panel_closed_at: Option<(PanelKind, Instant)>,
    /// The list the library panel opens on.
    library_view: LibraryView,
    /// Version installed by the updater, waiting for a restart.
    update_ready: Option<String>,
    /// Shared by every webview: the profile folder (cookies, logins, cache).
    context: WebContext,
    /// The "make rustsearch your default browser" prompt, while it is shown.
    default_prompt: Option<WebView>,
    /// Windows: id of each tab's fingerprinting protection script, to replace it when
    /// shields are turned on or off for a site.
    fingerprint_scripts: HashMap<TabId, String>,
    /// Sites that open `mailto:` and other links; shared with the tabs' navigation handlers.
    protocols: Rc<RefCell<permissions::Protocols>>,
    /// What sites ask for, oldest first, shown one at a time for the active tab.
    permission_requests: Vec<permissions::Request>,
    /// The permission prompt and the request it shows.
    permission_prompt: Option<(permissions::RequestId, WebView)>,
}

fn main() -> Result<()> {
    let search = search::Search::load();
    // `rustsearch <url, file or search>` opens that page instead of the home page; this is
    // also how links and HTML files reach rustsearch when it is the default browser.
    // Several words (`rustsearch rust web browser`) are one search.
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| arg != instance::RESTARTED_ARG)
        .collect();
    let start = if args.is_empty() {
        search.home_url()
    } else if let Some(page) = whats_new::load_url(&args.join(" ")) {
        page.to_owned()
    } else {
        navigation::resolve_launch_arg(&args.join(" "), &search).into()
    };
    // If rustsearch is already open, the page goes to a new tab of its window.
    let restarted = std::env::args().any(|arg| arg == instance::RESTARTED_ARG);
    let listener = match instance::claim(&start, restarted) {
        instance::Claim::First(listener) => listener,
        instance::Claim::HandedOver => return Ok(()),
    };

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let builder = WindowBuilder::new()
        .with_title("rustsearch")
        .with_window_icon(chrome::app_icon())
        .with_decorations(false)
        .with_theme(Some(Theme::Dark))
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0));
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder.with_undecorated_shadow(true)
    };
    let window = builder.build(&event_loop)?;
    window.set_background_color(Some(CHROME));
    discord::start();

    let proxy = event_loop.create_proxy();
    let engine_proxy = proxy.clone();
    shields::lists::spawn_loader(move |engine| {
        let _ = engine_proxy.send_event(UserEvent::ShieldsEngine(engine));
    });

    let update_proxy = proxy.clone();
    updater::spawn(move |version| {
        let _ = update_proxy.send_event(UserEvent::UpdateInstalled(version));
    });

    let mut context = WebContext::new(profile::dir());
    let toolbar = build_toolbar(&window, &mut context, proxy.clone())?;
    let mut browser = Browser {
        window,
        toolbar,
        tabs: Tabs::new(),
        proxy,
        shields: Rc::new(RefCell::new(Shields::load())),
        panel: None,
        suggestions: None,
        library: library::Library::load(),
        downloads: downloads::Downloads::load(),
        search,
        panel_closed_at: None,
        library_view: LibraryView::Bookmarks,
        update_ready: None,
        context,
        default_prompt: None,
        fingerprint_scripts: HashMap::new(),
        protocols: Rc::new(RefCell::new(permissions::Protocols::load())),
        permission_requests: Vec::new(),
        permission_prompt: None,
    };
    browser.open_tab(&start)?;
    if let Some(listener) = listener {
        let launch_proxy = browser.proxy.clone();
        listener.listen(move |url| {
            let _ = launch_proxy.send_event(UserEvent::Launched(url));
        });
    }
    #[cfg(windows)]
    if let Some(tab) = browser.tabs.active() {
        log_err(shields::webview2::set_strict_tracking_prevention(&tab.view));
    }
    // The first launch of a new version shows what changed, in a tab of its own.
    if whats_new::should_open() {
        browser.open_tab(whats_new::URL)?;
    }

    if default_browser::is_supported() {
        default_browser::register();
        let prompt_proxy = browser.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PROMPT_DELAY);
            if default_browser::should_ask() {
                let _ = prompt_proxy.send_event(UserEvent::AskDefaultBrowser);
            }
        });
    }

    let mut resize_direction = None;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let event = match event {
            Event::UserEvent(event) => {
                if browser.handle_user_event(event) == Flow::Exit {
                    *control_flow = ControlFlow::Exit;
                }
                return;
            }
            Event::WindowEvent { event, .. } => event,
            _ => return,
        };

        let window = &browser.window;
        match event {
            WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
            WindowEvent::Resized(_) => {
                browser.close_panel();
                browser.hide_suggestions();
                browser.relayout();
            }
            // The window only gets the mouse in the resize border, outside the webviews.
            WindowEvent::CursorMoved { position, .. } => {
                resize_direction = if window.is_maximized() {
                    None
                } else {
                    chrome::resize_direction(position, window.inner_size(), window.scale_factor())
                };
                window.set_cursor_icon(chrome::cursor_for(resize_direction));
            }
            WindowEvent::CursorLeft { .. } => resize_direction = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(direction) = resize_direction {
                    log_err(window.drag_resize_window(direction));
                }
            }
            _ => {}
        }
    });
}

#[derive(PartialEq)]
enum Flow {
    Continue,
    Exit,
}

impl Browser {
    fn handle_user_event(&mut self, event: UserEvent) -> Flow {
        match event {
            UserEvent::Command(cmd) => return self.handle_command(cmd),
            UserEvent::PageLoad { tab, url, loading } => {
                if loading {
                    let site = permissions::site_of(&url);
                    self.drop_permission_requests(|r| r.tab == tab && r.site != site);
                }
                if let Some(tab) = self.tabs.get_mut(tab) {
                    if loading && tab.url != url {
                        tab.blocked = 0;
                    }
                    if !loading {
                        self.library.record_visit(&url, &tab.title);
                    }
                    tab.url = url;
                    tab.loading = loading;
                }
                if !loading {
                    self.push_library(None);
                }
            }
            UserEvent::LoadUrl { tab, url } => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    log_err(tab.view.load_url(&url));
                }
            }
            UserEvent::Blocked(tab) => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    tab.blocked += 1;
                }
            }
            UserEvent::Cosmetic { tab, url } => {
                let css = self.shields.borrow().cosmetic_css(&url);
                if let (Some(css), Some(tab)) = (css, self.tabs.get_mut(tab)) {
                    log_err(tab.view.evaluate_script(&cosmetic_js(&css)));
                }
                return Flow::Continue; // nothing changed in the toolbar
            }
            UserEvent::ClassIds {
                tab,
                url,
                classes,
                ids,
            } => {
                let css = self.shields.borrow().generic_css(&url, &classes, &ids);
                if let (Some(css), Some(tab)) = (css, self.tabs.get_mut(tab)) {
                    log_err(tab.view.evaluate_script(&cosmetic_js(&css)));
                }
                return Flow::Continue;
            }
            UserEvent::ShieldsEngine(engine) => self.shields.borrow_mut().set_engine(&engine),
            UserEvent::UpdateInstalled(version) => self.update_ready = Some(version),
            UserEvent::AskDefaultBrowser => log_err(self.open_default_prompt()),
            UserEvent::Download(event) => {
                // A new download shows the panel, as other browsers do.
                let started = matches!(event, downloads::Event::Started { .. });
                self.downloads.apply(event);
                let panel_open = self
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.kind == PanelKind::Downloads);
                if started && !panel_open {
                    log_err(self.toolbar.evaluate_script("window.openDownloads()"));
                }
                self.push_downloads();
            }
            UserEvent::TitleChanged { tab, title } => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    self.library.update_title(&tab.url, &title);
                    tab.title = title;
                }
            }
            UserEvent::OpenInNewTab(url) => log_err(self.open_tab(&url)),
            UserEvent::Launched(url) => {
                self.close_panel();
                // Window first: a page cannot take the focus in a minimized window.
                self.window.set_minimized(false);
                self.window.set_focus();
                log_err(self.open_tab(&url));
            }
            UserEvent::Permission(request) => self.add_permission_request(request),
            UserEvent::ExternalApp { tab, uri, origin } => {
                if permissions::may_launch(&uri) {
                    let site = permissions::site_of(&origin);
                    let request =
                        permissions::Request::new(tab, site, permissions::Kind::App { uri });
                    self.add_permission_request(request);
                }
            }
            UserEvent::ProtocolHandler {
                tab,
                page,
                scheme,
                url,
            } => {
                let site = permissions::site_of(&page);
                if let Some(scheme) = permissions::check_protocol_handler(&scheme, &url, &page)
                    && self.protocols.borrow().should_ask(&site, &scheme, &url)
                    && !self.permission_requests.iter().any(|r| {
                        r.tab == tab && matches!(&r.kind, permissions::Kind::Protocol { scheme: s, .. } if *s == scheme)
                    })
                {
                    let kind = permissions::Kind::Protocol { scheme, url };
                    self.add_permission_request(permissions::Request::new(tab, site, kind));
                }
            }
        }
        self.render();
        Flow::Continue
    }

    fn handle_command(&mut self, cmd: Command) -> Flow {
        let window = &self.window;
        match cmd {
            Command::Drag => log_err(window.drag_window()),
            Command::Minimize => window.set_minimized(true),
            Command::Maximize => window.set_maximized(!window.is_maximized()),
            Command::Close => return Flow::Exit,
            Command::NewTab => {
                let home = self.search.home_url();
                log_err(self.open_tab(&home));
                self.focus_address();
            }
            Command::CloseTab { id } => {
                if let Some(id) = id.or(self.tabs.active_id()) {
                    self.tabs.remove(id); // dropping the WebView destroys it
                    self.fingerprint_scripts.remove(&id);
                    self.drop_permission_requests(|request| request.tab == id);
                }
                if self.tabs.is_empty() {
                    return Flow::Exit;
                }
                self.show_active();
            }
            Command::SelectTab { id } => {
                self.tabs.select(id);
                self.show_active();
            }
            Command::MoveTab { id, index } => {
                self.tabs.move_to(id, index);
            }
            Command::NextTab => {
                self.tabs.cycle(1);
                self.show_active();
            }
            Command::PrevTab => {
                self.tabs.cycle(-1);
                self.show_active();
            }
            Command::FocusAddress => self.focus_address(),
            // These do not change the toolbar: no need to render it on every key typed.
            Command::Suggest { input, x, width } => {
                log_err(self.suggest(&input, x, width));
                return Flow::Continue;
            }
            Command::SuggestReady => {
                self.push_suggestions();
                return Flow::Continue;
            }
            Command::SuggestSelect { index } => {
                if let Some(list) = &self.suggestions {
                    let js = format!("window.selectSuggestion({index})");
                    log_err(list.webview.evaluate_script(&js));
                }
                return Flow::Continue;
            }
            Command::SuggestClose => {
                self.hide_suggestions();
                return Flow::Continue;
            }
            Command::SuggestOpen { input, newtab } => {
                self.hide_suggestions();
                let url = address_url(&input, &self.search);
                if newtab {
                    log_err(self.open_tab(&url));
                } else if let Some(tab) = self.tabs.active() {
                    log_err(tab.view.load_url(&url));
                    log_err(tab.view.focus());
                }
            }
            Command::Shields { x } => self.toggle_panel(PanelKind::Shields, x),
            Command::Library { x: Some(x), view } => {
                self.library_view = view;
                self.toggle_panel(PanelKind::Library, x);
            }
            // From a page: the toolbar knows where its button is, and sends the command back.
            Command::Library { x: None, view } => {
                let view = serde_json::to_string(&view).unwrap_or_default();
                log_err(
                    self.toolbar
                        .evaluate_script(&format!("window.openLibrary({view})")),
                );
            }
            Command::LibraryReady => self.push_library(Some(self.library_view)),
            Command::Downloads { x: Some(x) } => self.toggle_panel(PanelKind::Downloads, x),
            Command::Downloads { x: None } => {
                log_err(self.toolbar.evaluate_script("window.openDownloads()"));
            }
            Command::DownloadsReady => self.push_downloads(),
            Command::Settings { x } => self.toggle_panel(PanelKind::Settings, x),
            Command::SettingsReady => self.push_settings(None),
            Command::SetSearchEngine { id } => {
                self.search.select(&id);
                self.push_settings(None);
            }
            Command::OpenWhatsNew => {
                self.close_panel();
                log_err(self.open_tab(whats_new::URL));
            }
            Command::SetCustomSearch { template } => {
                let error = self.search.select_custom(&template).err();
                self.push_settings(error);
            }
            Command::OpenDownload { id } => {
                if let Some(path) = self.downloads.get(id).map(|d| d.path.clone()) {
                    self.close_panel();
                    // PDFs open in a tab here, where the engine can show them.
                    match downloads::browser_url(&path) {
                        Some(url) => log_err(self.open_tab(&url)),
                        None => downloads::open(&path),
                    }
                }
            }
            Command::ShowDownload { id } => {
                if let Some(path) = self.downloads.get(id).map(|d| d.path.clone()) {
                    self.close_panel();
                    downloads::show_in_folder(&path);
                }
            }
            Command::CancelDownload { id } => {
                #[cfg(windows)]
                downloads::webview2::cancel(id);
                #[cfg(not(windows))]
                let _ = id;
            }
            Command::RemoveDownload { id } => {
                self.downloads.remove(id);
                self.push_downloads();
            }
            Command::ClearDownloads => {
                self.downloads.clear();
                self.push_downloads();
            }
            Command::OpenDownloadsFolder => {
                self.close_panel();
                downloads::open_folder();
            }
            Command::ToggleBookmark => {
                if let Some(tab) = self.tabs.active() {
                    self.library.toggle_bookmark(&tab.url, &tab.title);
                    self.push_library(None);
                }
            }
            Command::OpenUrl { url, newtab } => {
                self.close_panel();
                if library::is_recordable(&url) {
                    if newtab {
                        log_err(self.open_tab(&url));
                    } else if let Some(tab) = self.tabs.active() {
                        log_err(tab.view.load_url(&url));
                    }
                }
            }
            Command::RemoveBookmark { url } => {
                self.library.remove_bookmark(&url);
                self.push_library(None);
            }
            Command::RemoveHistory { url } => {
                self.library.remove_history(&url);
                self.push_library(None);
            }
            Command::ClearHistory => {
                self.library.clear_history();
                self.push_library(None);
            }
            Command::ToggleShields => {
                if let Some(tab) = self.tabs.active() {
                    self.shields.borrow_mut().toggle_site(&tab.url);
                    #[cfg(windows)]
                    self.refresh_fingerprint_scripts();
                    if let Some(tab) = self.tabs.active() {
                        log_err(tab.view.reload());
                    }
                }
            }
            // The panel page has loaded: the `render` below fills it in.
            Command::PanelReady => {}
            Command::ClosePanel => self.close_panel(),
            Command::SetDefaultBrowser => {
                self.default_prompt = None;
                default_browser::make_default();
            }
            Command::PermissionReady => self.push_permission(),
            Command::PermissionAnswer { id, answer } => self.answer_permission(id, answer),
            Command::DismissDefaultPrompt { never } => {
                self.default_prompt = None;
                if never {
                    default_browser::never_ask_again();
                }
            }
            Command::RestartToUpdate => {
                // The executable on disk is already the new version.
                match std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .arg(instance::RESTARTED_ARG)
                        .spawn()
                }) {
                    Ok(_) => return Flow::Exit,
                    Err(err) => eprintln!("rustsearch: could not restart: {err}"),
                }
            }
            nav => {
                if let Some(tab) = self.tabs.active() {
                    log_err(navigate(&tab.view, nav, &self.search));
                }
            }
        }
        self.render();
        Flow::Continue
    }

    /// Opens `url` in a new tab placed after the active one, and shows it.
    fn open_tab(&mut self, url: &str) -> Result<()> {
        let id = self.tabs.next_id();
        let (webview, fingerprint_script) = build_content(
            &self.window,
            &mut self.context,
            self.proxy.clone(),
            &self.shields,
            &self.protocols,
            id,
            url,
        )?;
        if let Some(script) = fingerprint_script {
            self.fingerprint_scripts.insert(id, script);
        }
        self.tabs.add(webview, url);
        // A new webview is drawn above the older ones, the suggestions included: the list
        // is made again the next time the user types.
        self.hide_suggestions();
        self.suggestions = None;
        self.show_active();
        self.render();
        // The prompt is brought back on top.
        if self.default_prompt.take().is_some() {
            log_err(self.open_default_prompt());
        }
        Ok(())
    }

    /// Windows: replaces every tab's fingerprinting protection script, so the list of sites
    /// where shields are off is up to date in all of them.
    #[cfg(windows)]
    fn refresh_fingerprint_scripts(&mut self) {
        let js = self.shields.borrow().fingerprint_script();
        for tab in self.tabs.iter() {
            if let Some(old) = self.fingerprint_scripts.remove(&tab.id) {
                log_err(shields::webview2::remove_script(&tab.view, &old));
            }
            match shields::webview2::add_script(&tab.view, &js) {
                Ok(id) => {
                    self.fingerprint_scripts.insert(tab.id, id);
                }
                Err(err) => eprintln!("shields: fingerprinting script: {err}"),
            }
        }
    }

    /// Shows the "make rustsearch your default browser" prompt below the toolbar, on the right.
    fn open_default_prompt(&mut self) -> Result<()> {
        let proxy = self.proxy.clone();
        let prompt = webview_builder(&mut self.context)
            .with_html(DEFAULT_BROWSER_HTML)
            .with_focused(false) // the user may be typing
            .with_bounds(default_prompt_bounds(&self.window))
            .with_background_color(CHROME)
            .with_drag_drop_handler(drop_opens_tabs(self.proxy.clone()))
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window)?;
        self.default_prompt = Some(prompt);
        Ok(())
    }

    /// Shows the pages matching `input` below the address bar, or hides the list when there
    /// are none. `x` and `width` are those of the address bar.
    fn suggest(&mut self, input: &str, x: f64, width: f64) -> Result<()> {
        let (_, content) = layout(&self.window);
        let (dpi::Position::Logical(origin), dpi::Size::Logical(size)) =
            (content.position, content.size)
        else {
            unreachable!("layout() returns logical bounds");
        };
        // As many rows as a small window can hold.
        let room = ((size.height - 8.0 - SUGGESTIONS_FRAME) / SUGGESTION_ROW).max(0.0) as usize;
        let limit = room.min(SUGGESTIONS_MAX_ROWS).saturating_sub(1);
        let items = suggest::find(&self.library, input, limit, library::now());
        if items.is_empty() {
            self.hide_suggestions();
            log_err(self.toolbar.evaluate_script("window.setSuggestions(null)"));
            return Ok(());
        }

        let width = width
            .max(SUGGESTIONS_MIN_WIDTH)
            .min((size.width - 16.0).max(0.0));
        let left = x.min(size.width - 8.0 - width).max(0.0);
        let height = (items.len() + 1) as f64 * SUGGESTION_ROW + SUGGESTIONS_FRAME;
        let bounds = Rect {
            position: dpi::LogicalPosition::new(origin.x + left, origin.y - 2.0).into(),
            size: dpi::LogicalSize::new(width, height).into(),
        };
        let is_address = navigation::is_address(input) || whats_new::load_url(input).is_some();
        let content = serde_json::json!({
            "input": input,
            "action": if is_address { "open" } else { "search" },
            "engine": self.search.name(),
            "items": items,
        })
        .to_string();

        // The toolbar has the keyboard: it needs the list for the arrow keys.
        let js = format!("window.setSuggestions({content})");
        log_err(self.toolbar.evaluate_script(&js));
        if let Some(list) = &mut self.suggestions {
            list.content = content;
            list.webview.set_bounds(bounds)?;
            if !list.visible {
                list.webview.set_visible(true)?;
                list.visible = true;
            }
            self.push_suggestions();
            return Ok(());
        }
        let proxy = self.proxy.clone();
        let webview = webview_builder(&mut self.context)
            .with_html(SUGGESTIONS_HTML)
            .with_bounds(bounds)
            .with_focused(false)
            .with_background_color(CHROME)
            .with_drag_drop_handler(drop_opens_tabs(self.proxy.clone()))
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window)?;
        self.suggestions = Some(SuggestionList {
            webview,
            visible: true,
            content,
        });
        Ok(())
    }

    /// Sends the pages found to the list. Does nothing until the list's page has loaded.
    fn push_suggestions(&self) {
        if let Some(list) = &self.suggestions {
            let js = format!(
                "window.renderSuggestions && window.renderSuggestions({})",
                list.content
            );
            log_err(list.webview.evaluate_script(&js));
        }
    }

    /// Hides the list. The toolbar is told, so the arrow keys no longer move in it.
    fn hide_suggestions(&mut self) {
        if let Some(list) = &mut self.suggestions
            && list.visible
        {
            list.visible = false;
            log_err(list.webview.set_visible(false));
            log_err(self.toolbar.evaluate_script("window.setSuggestions(null)"));
        }
    }

    /// Shows the active tab's webview and hides the others.
    fn show_active(&mut self) {
        self.hide_suggestions();
        let active = self.tabs.active_id();
        for tab in self.tabs.iter() {
            log_err(tab.view.set_visible(Some(tab.id) == active));
        }
        if let Some(tab) = self.tabs.active() {
            log_err(tab.view.focus());
        }
        self.show_permission();
    }

    fn add_permission_request(&mut self, request: permissions::Request) {
        self.permission_requests.push(request);
        self.show_permission();
    }

    /// Shows the oldest request of the active tab, if it is not already shown. The prompt
    /// is not focused: a request arriving while the user types must not take the keys.
    fn show_permission(&mut self) {
        let active = self.tabs.active_id();
        let next = self
            .permission_requests
            .iter()
            .find(|request| Some(request.tab) == active)
            .map(|request| request.id);
        if self.permission_prompt.as_ref().map(|(id, _)| *id) == next {
            return;
        }
        self.permission_prompt = None;
        let Some(id) = next else { return };
        let proxy = self.proxy.clone();
        let prompt = webview_builder(&mut self.context)
            .with_html(PERMISSION_HTML)
            .with_focused(false)
            .with_bounds(permission_prompt_bounds(&self.window))
            .with_background_color(CHROME)
            .with_drag_drop_handler(drop_opens_tabs(self.proxy.clone()))
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window);
        match prompt {
            Ok(prompt) => self.permission_prompt = Some((id, prompt)),
            Err(err) => eprintln!("permissions: could not show the prompt: {err}"),
        }
    }

    /// Sends the shown request to the permission prompt.
    fn push_permission(&self) {
        let Some((id, prompt)) = &self.permission_prompt else {
            return;
        };
        let Some(request) = self.permission_requests.iter().find(|r| r.id == *id) else {
            return;
        };
        if let Ok(json) = serde_json::to_string(request) {
            log_err(prompt.evaluate_script(&format!("window.renderRequest({json})")));
        }
    }

    fn answer_permission(&mut self, id: permissions::RequestId, answer: permissions::Answer) {
        use permissions::{Answer, Kind};
        let Some(index) = self.permission_requests.iter().position(|r| r.id == id) else {
            return;
        };
        let request = self.permission_requests.remove(index);
        match (&request.kind, answer) {
            (Kind::Protocol { scheme, url }, Answer::Allow) => {
                self.protocols
                    .borrow_mut()
                    .allow(&request.site, scheme, url);
            }
            (Kind::Protocol { scheme, .. }, Answer::Block) => {
                self.protocols.borrow_mut().block(&request.site, scheme);
            }
            (Kind::Protocol { .. }, Answer::Dismiss) => {}
            (Kind::App { uri }, Answer::Allow) => permissions::launch(uri),
            (Kind::App { .. }, _) => {}
            #[cfg(windows)]
            (_, answer) => permissions::webview2::answer(request.id, answer),
            #[cfg(not(windows))]
            _ => {}
        }
        self.show_permission();
        // Back to the page, which was waiting for the answer.
        if let Some(tab) = self.tabs.active() {
            log_err(tab.view.focus());
        }
    }

    /// Refuses (this time only) and forgets the requests matching `filter`.
    fn drop_permission_requests(&mut self, filter: impl Fn(&permissions::Request) -> bool) {
        let (dropped, kept) = std::mem::take(&mut self.permission_requests)
            .into_iter()
            .partition(|request| filter(request));
        self.permission_requests = kept;
        #[cfg(windows)]
        for request in &dropped {
            permissions::webview2::answer(request.id, permissions::Answer::Dismiss);
        }
        #[cfg(not(windows))]
        drop(dropped);
        self.show_permission();
    }

    /// Opens the shields panel below the toolbar, its right edge at `x` (toolbar pixels).
    /// Opens the `kind` panel below the toolbar button ending at `x`, or closes it if it is
    /// open. Clicking the button of an open panel first closes it (the panel loses focus):
    /// the click must not reopen it.
    fn toggle_panel(&mut self, kind: PanelKind, x: f64) {
        let just_closed = self.panel_closed_at.is_some_and(|(closed, at)| {
            closed == kind && at.elapsed() < Duration::from_millis(300)
        });
        let was_open = self.panel.as_ref().is_some_and(|panel| panel.kind == kind);
        self.close_panel();
        self.hide_suggestions();
        if !was_open && !just_closed {
            log_err(self.open_panel(kind, x));
        }
    }

    fn open_panel(&mut self, kind: PanelKind, x: f64) -> Result<()> {
        let inset = if self.window.is_maximized() {
            0.0
        } else {
            chrome::RESIZE_BORDER
        };
        let (html, width, height) = match kind {
            PanelKind::Shields => (SHIELDS_HTML, PANEL_WIDTH, PANEL_HEIGHT),
            PanelKind::Library => (LIBRARY_HTML, LIBRARY_WIDTH, LIBRARY_HEIGHT),
            PanelKind::Downloads => (DOWNLOADS_HTML, DOWNLOADS_WIDTH, DOWNLOADS_HEIGHT),
            PanelKind::Settings => (SETTINGS_HTML, SETTINGS_WIDTH, SETTINGS_HEIGHT),
        };
        let (_, content) = layout(&self.window);
        let dpi::Size::Logical(content_size) = content.size else {
            unreachable!("layout() returns logical bounds");
        };
        let left = (inset + x - width).max(inset);
        // Never taller than the page area, or the panel's bottom buttons fall off the window.
        let height = height.min(content_size.height - 8.0).max(120.0);
        let bounds = Rect {
            position: dpi::LogicalPosition::new(left, inset + TOOLBAR_HEIGHT - 2.0).into(),
            size: dpi::LogicalSize::new(width, height).into(),
        };
        let proxy = self.proxy.clone();
        let panel = webview_builder(&mut self.context)
            .with_html(html)
            .with_bounds(bounds)
            .with_background_color(CHROME)
            .with_drag_drop_handler(drop_opens_tabs(self.proxy.clone()))
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window)?;
        log_err(panel.focus());
        self.panel = Some(Panel {
            kind,
            webview: panel,
        });
        Ok(())
    }

    fn close_panel(&mut self) {
        if let Some(panel) = self.panel.take() {
            self.panel_closed_at = Some((panel.kind, Instant::now()));
        }
    }

    /// Sends the settings to the settings panel, if it is open, with an error to show.
    fn push_settings(&self, error: Option<&str>) {
        let Some(panel) = &self.panel else { return };
        if panel.kind != PanelKind::Settings {
            return;
        }
        let data = serde_json::json!({
            "engines": search::ENGINES,
            "current": self.search.current_id(),
            "custom": self.search.custom(),
            "error": error,
            "version": env!("CARGO_PKG_VERSION"),
        });
        log_err(
            panel
                .webview
                .evaluate_script(&format!("window.renderSettings({data})")),
        );
    }

    /// Sends the download list to the downloads panel, if it is open.
    fn push_downloads(&self) {
        let Some(panel) = &self.panel else { return };
        if panel.kind != PanelKind::Downloads {
            return;
        }
        let list: Vec<serde_json::Value> = self
            .downloads
            .list()
            .iter()
            .map(|download| {
                let mut value = serde_json::to_value(download).unwrap_or_default();
                value["exists"] = std::path::Path::new(&download.path).exists().into();
                value
            })
            .collect();
        let data = serde_json::json!({ "downloads": list, "canCancel": cfg!(windows) });
        log_err(
            panel
                .webview
                .evaluate_script(&format!("window.renderDownloads({data})")),
        );
    }

    /// Sends the history and bookmarks to the library panel, if it is open, optionally
    /// switching it to `view`.
    fn push_library(&self, view: Option<LibraryView>) {
        let Some(panel) = &self.panel else { return };
        if panel.kind != PanelKind::Library {
            return;
        }
        let data = serde_json::json!({
            "bookmarks": self.library.bookmarks(),
            "history": self.library.history(),
            "view": view,
        });
        log_err(
            panel
                .webview
                .evaluate_script(&format!("window.renderLibrary({data})")),
        );
    }

    fn focus_address(&self) {
        log_err(self.toolbar.focus());
        log_err(self.toolbar.evaluate_script("window.focusAddress()"));
    }

    fn relayout(&self) {
        let (toolbar_bounds, content_bounds) = layout(&self.window);
        log_err(self.toolbar.set_bounds(toolbar_bounds));
        for tab in self.tabs.iter() {
            log_err(tab.view.set_bounds(content_bounds));
        }
        if let Some(prompt) = &self.default_prompt {
            log_err(prompt.set_bounds(default_prompt_bounds(&self.window)));
        }
        if let Some((_, prompt)) = &self.permission_prompt {
            log_err(prompt.set_bounds(permission_prompt_bounds(&self.window)));
        }
        let js = format!("window.setMaximized({})", self.window.is_maximized());
        log_err(self.toolbar.evaluate_script(&js));
    }

    /// Sends the tab list to the toolbar and updates the window title.
    fn render(&self) {
        let shields = self.shields.borrow();
        let active = self.tabs.active();
        let url = active.map_or("", |tab| tab.url.as_str());
        let (active_downloads, download_progress) = self.downloads.activity();
        let shields_state = serde_json::json!({
            "supported": cfg!(windows),
            "site": shields::site_of(url),
            "enabled": shields.enabled_for(url),
            "ready": shields.is_ready(),
            "blocked": active.map_or(0, |tab| tab.blocked),
        });
        let state = serde_json::json!({
            "tabs": self.tabs.info(),
            "active": self.tabs.active_id(),
            "shields": shields_state,
            "update": self.update_ready,
            "bookmark": {
                "can": library::is_recordable(url),
                "on": self.library.is_bookmarked(url),
            },
            "search": self.search.name(),
            "downloads": {
                "active": active_downloads,
                "progress": download_progress,
            },
        });
        log_err(
            self.toolbar
                .evaluate_script(&format!("window.renderTabs({state})")),
        );
        if let Some(panel) = &self.panel
            && panel.kind == PanelKind::Shields
        {
            let js = format!("window.renderPanel && window.renderPanel({shields_state})");
            log_err(panel.webview.evaluate_script(&js));
        }

        let title = match self.tabs.active() {
            Some(tab) if !tab.title.is_empty() => format!("{} — rustsearch", tab.title),
            _ => "rustsearch".into(),
        };
        self.window.set_title(&title);
    }
}

/// The address to load for what was typed in the address bar.
fn address_url(input: &str, search: &search::Search) -> String {
    if let Some(page) = whats_new::load_url(input) {
        return page.to_owned();
    }
    let url = navigation::resolve_input(input, search);
    shields::privacy::strip_tracking_params(url.as_str()).unwrap_or_else(|| url.into())
}

/// Navigation commands that apply to the active tab.
fn navigate(content: &WebView, cmd: Command, search: &search::Search) -> wry::Result<()> {
    match cmd {
        Command::Navigate { input } => content.load_url(&address_url(&input, search)),
        Command::Home => content.load_url(&search.home_url()),
        Command::Back => content.evaluate_script("history.back()"),
        Command::Forward => content.evaluate_script("history.forward()"),
        Command::Reload => content.reload(),
        Command::Stop => content.evaluate_script("window.stop()"),
        _ => Ok(()),
    }
}

/// A webview builder with the settings every webview of the window must share: the same
/// profile and, on Windows, the same browser arguments.
/// Drop handler for the browser's own views (toolbar, panels, prompt): a file dropped on
/// them opens in a new tab instead of replacing the view. Pages keep the engine's own
/// handling, so a file dropped on a page opens in its tab and file inputs still accept drops.
fn drop_opens_tabs(proxy: EventLoopProxy<UserEvent>) -> impl Fn(DragDropEvent) -> bool + 'static {
    move |event| {
        if let DragDropEvent::Drop { paths, .. } = event {
            for path in paths.iter().filter(|path| path.is_file()) {
                if let Ok(url) = url::Url::from_file_path(path) {
                    let _ = proxy.send_event(UserEvent::OpenInNewTab(url.into()));
                }
            }
        }
        true
    }
}

fn webview_builder(context: &mut WebContext) -> WebViewBuilder<'_> {
    let builder = WebViewBuilder::new_with_web_context(context);
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        builder.with_additional_browser_args(shields::webview2::BROWSER_ARGS)
    };
    builder
}

/// Script adding a style sheet to the page, as soon as it has a root element.
fn cosmetic_js(css: &str) -> String {
    let css = serde_json::to_string(css).expect("strings always serialize");
    format!(
        r#"(() => {{
  const add = () => {{
    const style = document.createElement("style");
    style.textContent = {css};
    (document.head || document.documentElement).appendChild(style);
  }};
  if (document.documentElement) add(); else document.addEventListener("DOMContentLoaded", add);
}})();"#
    )
}

fn build_toolbar(
    window: &Window,
    context: &mut WebContext,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<WebView> {
    let (bounds, _) = layout(window);
    let webview = webview_builder(context)
        .with_html(TOOLBAR_HTML)
        .with_bounds(bounds)
        .with_background_color(CHROME)
        .with_drag_drop_handler(drop_opens_tabs(proxy.clone()))
        .with_ipc_handler(
            move |request| match serde_json::from_str::<Command>(request.body()) {
                Ok(cmd) => {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
                Err(err) => eprintln!("invalid toolbar message: {err}"),
            },
        )
        .build_as_child(window)?;
    Ok(webview)
}

fn build_content(
    window: &Window,
    context: &mut WebContext,
    proxy: EventLoopProxy<UserEvent>,
    shields: &Rc<RefCell<Shields>>,
    protocols: &Rc<RefCell<permissions::Protocols>>,
    tab: TabId,
    url: &str,
) -> Result<(WebView, Option<String>)> {
    let link_protocols = protocols.clone();
    let (_, bounds) = layout(window);
    let fingerprint_js = shields.borrow().fingerprint_script();
    let load_proxy = proxy.clone();
    let title_proxy = proxy.clone();
    let popup_proxy = proxy.clone();
    let nav_proxy = proxy.clone();
    #[cfg(windows)]
    let blocked_proxy = proxy.clone();

    // URL of the top-level navigation in progress, for the request filter.
    let navigating_to = Rc::new(RefCell::new(String::new()));
    let nav_target = navigating_to.clone();
    #[cfg(not(windows))]
    let _ = shields; // only used by the Windows request filter

    let proxy_for_downloads = proxy.clone();
    let builder = webview_builder(context);
    // Elsewhere, the page and the fingerprinting script (in every frame) are set up front,
    // and downloads only report their start and end.
    #[cfg(not(windows))]
    let builder = {
        let started_proxy = proxy_for_downloads.clone();
        let finished_proxy = proxy_for_downloads;
        builder
            .with_url(url)
            .with_initialization_script_for_main_only(fingerprint_js, false)
            .with_download_started_handler(move |url, path| {
                *path = downloads::default_path(&url, path);
                let _ = started_proxy.send_event(UserEvent::Download(downloads::Event::Started {
                    id: downloads::next_id(),
                    url,
                    path: path.to_string_lossy().into_owned(),
                    total: None,
                }));
                true
            })
            .with_download_completed_handler(move |url, path, success| {
                let path = path.map(|p| p.to_string_lossy().into_owned());
                let event = downloads::Event::FinishedUrl { url, path, success };
                let _ = finished_proxy.send_event(UserEvent::Download(event));
            })
    };
    let webview = builder
        .with_bounds(bounds)
        .with_custom_protocol(whats_new::SCHEME.into(), |_, request| {
            whats_new::serve(&request)
        })
        .with_initialization_script(PAGE_JS)
        .with_ipc_handler(move |request| {
            let url = request.uri().to_string();
            let event = match serde_json::from_str::<PageMessage>(request.body()) {
                Ok(PageMessage::Cosmetic) => UserEvent::Cosmetic { tab, url },
                Ok(PageMessage::ClassIds { classes, ids }) => UserEvent::ClassIds {
                    tab,
                    url,
                    classes,
                    ids,
                },
                Ok(PageMessage::NewTab) => UserEvent::Command(Command::NewTab),
                // A page may only close its own tab.
                Ok(PageMessage::CloseTab) => {
                    UserEvent::Command(Command::CloseTab { id: Some(tab) })
                }
                Ok(PageMessage::NextTab) => UserEvent::Command(Command::NextTab),
                Ok(PageMessage::PrevTab) => UserEvent::Command(Command::PrevTab),
                Ok(PageMessage::FocusAddress) => UserEvent::Command(Command::FocusAddress),
                Ok(PageMessage::ToggleBookmark) => UserEvent::Command(Command::ToggleBookmark),
                Ok(PageMessage::History) => UserEvent::Command(Command::Library {
                    x: None,
                    view: LibraryView::History,
                }),
                Ok(PageMessage::Bookmarks) => UserEvent::Command(Command::Library {
                    x: None,
                    view: LibraryView::Bookmarks,
                }),
                Ok(PageMessage::Downloads) => UserEvent::Command(Command::Downloads { x: None }),
                Ok(PageMessage::ProtocolHandler {
                    scheme,
                    url: handler,
                }) => UserEvent::ProtocolHandler {
                    tab,
                    page: url,
                    scheme,
                    url: handler,
                },
                Err(_) => return,
            };
            let _ = proxy.send_event(event);
        })
        .with_navigation_handler(move |url| {
            // A link such as mailto: opens with the site the user chose for it, in a new tab.
            if !url.starts_with("http")
                && let Some(page) = link_protocols.borrow().url_for(&url)
            {
                let _ = nav_proxy.send_event(UserEvent::OpenInNewTab(page));
                return false;
            }
            if let Some(clean) = shields::privacy::strip_tracking_params(&url) {
                let _ = nav_proxy.send_event(UserEvent::LoadUrl { tab, url: clean });
                return false;
            }
            *nav_target.borrow_mut() = url;
            true
        })
        .with_on_page_load_handler(move |event, url| {
            let loading = matches!(event, PageLoadEvent::Started);
            let _ = load_proxy.send_event(UserEvent::PageLoad { tab, url, loading });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(UserEvent::TitleChanged { tab, title });
        })
        .with_new_window_req_handler(move |url, _features| {
            let _ = popup_proxy.send_event(UserEvent::OpenInNewTab(url));
            NewWindowResponse::Deny
        })
        .build_as_child(window)?;

    // Windows: the protections are installed before the first page loads. The fingerprinting
    // script is added through WebView2 rather than wry, so it can be replaced later.
    #[cfg(windows)]
    let fingerprint_script = {
        log_err(shields::webview2::install(
            &webview,
            shields.clone(),
            navigating_to,
            move || {
                let _ = blocked_proxy.send_event(UserEvent::Blocked(tab));
            },
        ));
        let download_proxy = proxy_for_downloads.clone();
        log_err(downloads::webview2::install(&webview, move |event| {
            let _ = download_proxy.send_event(UserEvent::Download(event));
        }));
        let permission_proxy = proxy_for_downloads.clone();
        let launch_proxy = proxy_for_downloads.clone();
        log_err(permissions::webview2::install(
            &webview,
            move |id, page, kind| {
                let site = permissions::site_of(&page);
                let mut request = permissions::Request::new(tab, site, kind);
                request.id = id;
                let _ = permission_proxy.send_event(UserEvent::Permission(request));
            },
            move |uri, origin| {
                let _ = launch_proxy.send_event(UserEvent::ExternalApp { tab, uri, origin });
            },
        ));
        let id = shields::webview2::add_script(&webview, &fingerprint_js)
            .inspect_err(|err| eprintln!("shields: fingerprinting script: {err}"))
            .ok();
        webview.load_url(url)?;
        id
    };
    #[cfg(not(windows))]
    let fingerprint_script = {
        drop(navigating_to);
        None
    };

    Ok((webview, fingerprint_script))
}

/// Where the permission prompt goes: below the toolbar, under the start of the address
/// bar, where the site's name is.
fn permission_prompt_bounds(window: &Window) -> Rect {
    let (toolbar, _) = layout(window);
    let (dpi::Position::Logical(origin), dpi::Size::Logical(size)) =
        (toolbar.position, toolbar.size)
    else {
        unreachable!("layout() returns logical bounds");
    };
    let width = PERMISSION_WIDTH.min(size.width - 16.0);
    Rect {
        position: dpi::LogicalPosition::new(origin.x + 8.0, origin.y + size.height + 6.0).into(),
        size: dpi::LogicalSize::new(width, PERMISSION_HEIGHT).into(),
    }
}

/// Where the default browser prompt goes: below the toolbar, near the right edge.
fn default_prompt_bounds(window: &Window) -> Rect {
    let (toolbar, _) = layout(window);
    let (dpi::Position::Logical(origin), dpi::Size::Logical(size)) =
        (toolbar.position, toolbar.size)
    else {
        unreachable!("layout() returns logical bounds");
    };
    let left = (origin.x + size.width - PROMPT_WIDTH - 24.0).max(origin.x);
    Rect {
        position: dpi::LogicalPosition::new(left, origin.y + size.height + 8.0).into(),
        size: dpi::LogicalSize::new(PROMPT_WIDTH, PROMPT_HEIGHT).into(),
    }
}

/// Bounds of the toolbar and content webviews, in logical pixels. Outside a maximized
/// window they are inset by the resize border.
fn layout(window: &Window) -> (Rect, Rect) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let inset = if window.is_maximized() {
        0.0
    } else {
        chrome::RESIZE_BORDER
    };
    let width = (size.width - 2.0 * inset).max(0.0);
    let toolbar = Rect {
        position: dpi::LogicalPosition::new(inset, inset).into(),
        size: dpi::LogicalSize::new(width, TOOLBAR_HEIGHT).into(),
    };
    let content_top = inset + TOOLBAR_HEIGHT;
    let content = Rect {
        position: dpi::LogicalPosition::new(inset, content_top).into(),
        size: dpi::LogicalSize::new(width, (size.height - content_top - inset).max(0.0)).into(),
    };
    (toolbar, content)
}

fn log_err<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(err) = result {
        eprintln!("rustsearch: {err}");
    }
}
