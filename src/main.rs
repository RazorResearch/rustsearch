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
mod navigation;
mod profile;
mod shields;
mod tabs;
mod updater;

use std::{
    cell::RefCell,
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
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, dpi};

/// Height of the toolbar webview: tab strip (38 px) + navigation bar (44 px).
const TOOLBAR_HEIGHT: f64 = 82.0;
const TOOLBAR_HTML: &str = include_str!("ui/toolbar.html");
const SHIELDS_HTML: &str = include_str!("ui/shields.html");
const PANEL_WIDTH: f64 = 320.0;
const PANEL_HEIGHT: f64 = 408.0;
const DEFAULT_BROWSER_HTML: &str = include_str!("ui/default_browser.html");
const PROMPT_WIDTH: f64 = 440.0;
const PROMPT_HEIGHT: f64 = 176.0;
/// Delay before asking to become the default browser, so the first page shows first.
const PROMPT_DELAY: Duration = Duration::from_secs(2);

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
    : null;
  if (cmd) {
    e.preventDefault();
    e.stopImmediatePropagation();
    post({ msg: cmd });
  }
}, true);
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
}

struct Browser {
    window: Window,
    toolbar: WebView,
    tabs: Tabs<WebView>,
    proxy: EventLoopProxy<UserEvent>,
    shields: Rc<RefCell<Shields>>,
    panel: Option<WebView>,
    /// When the panel last closed: clicking the shields button closes it through `blur`
    /// just before the click arrives, and that click must not reopen it.
    panel_closed_at: Option<Instant>,
    /// Version installed by the updater, waiting for a restart.
    update_ready: Option<String>,
    /// Shared by every webview: the profile folder (cookies, logins, cache).
    context: WebContext,
    /// The "make rustsearch your default browser" prompt, while it is shown.
    default_prompt: Option<WebView>,
}

fn main() -> Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let builder = WindowBuilder::new()
        .with_title("rustsearch")
        .with_window_icon(chrome::app_icon())
        .with_decorations(false)
        .with_theme(Some(Theme::Dark))
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 240.0));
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
        panel_closed_at: None,
        update_ready: None,
        context,
        default_prompt: None,
    };
    // `rustsearch <url, file or search>` opens that page instead of the home page; this is
    // also how links and HTML files reach rustsearch when it is the default browser.
    let start = std::env::args().nth(1).map_or_else(
        || navigation::HOME_URL.to_owned(),
        |arg| navigation::resolve_launch_arg(&arg).into(),
    );
    browser.open_tab(&start)?;
    #[cfg(windows)]
    if let Some(tab) = browser.tabs.active() {
        log_err(shields::webview2::set_strict_tracking_prevention(&tab.view));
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
                if let Some(tab) = self.tabs.get_mut(tab) {
                    if loading && tab.url != url {
                        tab.blocked = 0;
                    }
                    tab.url = url;
                    tab.loading = loading;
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
            UserEvent::TitleChanged { tab, title } => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    tab.title = title;
                }
            }
            UserEvent::OpenInNewTab(url) => log_err(self.open_tab(&url)),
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
                log_err(self.open_tab(navigation::HOME_URL));
                self.focus_address();
            }
            Command::CloseTab { id } => {
                if let Some(id) = id.or(self.tabs.active_id()) {
                    self.tabs.remove(id); // dropping the WebView destroys it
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
            Command::Shields { x } => {
                let just_closed = self
                    .panel_closed_at
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(300));
                if self.panel.is_some() {
                    self.close_panel();
                } else if !just_closed {
                    log_err(self.open_panel(x));
                }
            }
            Command::ToggleShields => {
                if let Some(tab) = self.tabs.active() {
                    self.shields.borrow_mut().toggle_site(&tab.url);
                    log_err(tab.view.reload());
                }
            }
            // The panel page has loaded: the `render` below fills it in.
            Command::PanelReady => {}
            Command::ClosePanel => self.close_panel(),
            Command::SetDefaultBrowser => {
                self.default_prompt = None;
                default_browser::make_default();
            }
            Command::DismissDefaultPrompt { never } => {
                self.default_prompt = None;
                if never {
                    default_browser::never_ask_again();
                }
            }
            Command::RestartToUpdate => {
                // The executable on disk is already the new version.
                match std::env::current_exe()
                    .and_then(|exe| std::process::Command::new(exe).spawn())
                {
                    Ok(_) => return Flow::Exit,
                    Err(err) => eprintln!("rustsearch: could not restart: {err}"),
                }
            }
            nav => {
                if let Some(tab) = self.tabs.active() {
                    log_err(navigate(&tab.view, nav));
                }
            }
        }
        self.render();
        Flow::Continue
    }

    /// Opens `url` in a new tab placed after the active one, and shows it.
    fn open_tab(&mut self, url: &str) -> Result<()> {
        let id = self.tabs.next_id();
        let webview = build_content(
            &self.window,
            &mut self.context,
            self.proxy.clone(),
            &self.shields,
            id,
            url,
        )?;
        self.tabs.add(webview, url);
        self.show_active();
        self.render();
        // A new webview is drawn above the older ones: bring the prompt back on top.
        if self.default_prompt.take().is_some() {
            log_err(self.open_default_prompt());
        }
        Ok(())
    }

    /// Shows the "make rustsearch your default browser" prompt below the toolbar, on the right.
    fn open_default_prompt(&mut self) -> Result<()> {
        let proxy = self.proxy.clone();
        let prompt = webview_builder(&mut self.context)
            .with_html(DEFAULT_BROWSER_HTML)
            .with_bounds(default_prompt_bounds(&self.window))
            .with_background_color(CHROME)
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window)?;
        self.default_prompt = Some(prompt);
        Ok(())
    }

    /// Shows the active tab's webview and hides the others.
    fn show_active(&self) {
        let active = self.tabs.active_id();
        for tab in self.tabs.iter() {
            log_err(tab.view.set_visible(Some(tab.id) == active));
        }
        if let Some(tab) = self.tabs.active() {
            log_err(tab.view.focus());
        }
    }

    /// Opens the shields panel below the toolbar, its right edge at `x` (toolbar pixels).
    fn open_panel(&mut self, x: f64) -> Result<()> {
        let inset = if self.window.is_maximized() {
            0.0
        } else {
            chrome::RESIZE_BORDER
        };
        let left = (inset + x - PANEL_WIDTH).max(inset);
        let bounds = Rect {
            position: dpi::LogicalPosition::new(left, inset + TOOLBAR_HEIGHT - 2.0).into(),
            size: dpi::LogicalSize::new(PANEL_WIDTH, PANEL_HEIGHT).into(),
        };
        let proxy = self.proxy.clone();
        let panel = webview_builder(&mut self.context)
            .with_html(SHIELDS_HTML)
            .with_bounds(bounds)
            .with_background_color(CHROME)
            .with_ipc_handler(move |request| {
                if let Ok(cmd) = serde_json::from_str::<Command>(request.body()) {
                    let _ = proxy.send_event(UserEvent::Command(cmd));
                }
            })
            .build_as_child(&self.window)?;
        log_err(panel.focus());
        self.panel = Some(panel);
        Ok(())
    }

    fn close_panel(&mut self) {
        if self.panel.take().is_some() {
            self.panel_closed_at = Some(Instant::now());
        }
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
        let js = format!("window.setMaximized({})", self.window.is_maximized());
        log_err(self.toolbar.evaluate_script(&js));
    }

    /// Sends the tab list to the toolbar and updates the window title.
    fn render(&self) {
        let shields = self.shields.borrow();
        let active = self.tabs.active();
        let url = active.map_or("", |tab| tab.url.as_str());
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
        });
        log_err(
            self.toolbar
                .evaluate_script(&format!("window.renderTabs({state})")),
        );
        if let Some(panel) = &self.panel {
            let js = format!("window.renderPanel && window.renderPanel({shields_state})");
            log_err(panel.evaluate_script(&js));
        }

        let title = match self.tabs.active() {
            Some(tab) if !tab.title.is_empty() => format!("{} — rustsearch", tab.title),
            _ => "rustsearch".into(),
        };
        self.window.set_title(&title);
    }
}

/// Navigation commands that apply to the active tab.
fn navigate(content: &WebView, cmd: Command) -> wry::Result<()> {
    match cmd {
        Command::Navigate { input } => {
            let url = navigation::resolve_input(&input);
            let clean = shields::privacy::strip_tracking_params(url.as_str());
            content.load_url(clean.as_deref().unwrap_or(url.as_str()))
        }
        Command::Home => content.load_url(navigation::HOME_URL),
        Command::Back => content.evaluate_script("history.back()"),
        Command::Forward => content.evaluate_script("history.forward()"),
        Command::Reload => content.reload(),
        Command::Stop => content.evaluate_script("window.stop()"),
        _ => Ok(()),
    }
}

/// A webview builder with the settings every webview of the window must share: the same
/// profile and, on Windows, the same browser arguments.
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
    tab: TabId,
    url: &str,
) -> Result<WebView> {
    let (_, bounds) = layout(window);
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

    let webview = webview_builder(context)
        .with_url(url)
        .with_bounds(bounds)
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
                Err(_) => return,
            };
            let _ = proxy.send_event(event);
        })
        .with_navigation_handler(move |url| {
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

    #[cfg(windows)]
    log_err(shields::webview2::install(
        &webview,
        shields.clone(),
        navigating_to,
        move || {
            let _ = blocked_proxy.send_event(UserEvent::Blocked(tab));
        },
    ));
    #[cfg(not(windows))]
    drop(navigating_to);

    Ok(webview)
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
