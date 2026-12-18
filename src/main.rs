//! rustsearch: a minimal web browser.
//!
//! The window has no system decorations. It holds two webviews:
//! - `toolbar`: the title bar and browser UI (buttons, address bar, window controls),
//!   written in HTML (`src/ui/toolbar.html`);
//! - `content`: the page being browsed.
//!
//! The toolbar talks to Rust through IPC (`window.ipc.postMessage`), and Rust drives the
//! content webview and the window. Events from the webviews are forwarded to the event loop
//! as `UserEvent`s. While the window is not maximized, a thin border around the webviews
//! is left uncovered so the window itself receives the mouse there and can be resized.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chrome;
mod discord;
mod navigation;

use anyhow::Result;
use serde::Deserialize;
use tao::{
    dpi::LogicalSize,
    event::{ElementState, Event, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Theme, Window, WindowBuilder},
};
use wry::{PageLoadEvent, Rect, WebView, WebViewBuilder, dpi};

const TOOLBAR_HEIGHT: f64 = 46.0;
const TOOLBAR_HTML: &str = include_str!("ui/toolbar.html");

/// Background of the window, visible in the resize border. Matches `--bar` in toolbar.html.
const CHROME_LIGHT: (u8, u8, u8, u8) = (0xf3, 0xf1, 0xee, 0xff);
const CHROME_DARK: (u8, u8, u8, u8) = (0x1f, 0x1b, 0x18, 0xff);

/// Commands sent by the toolbar.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
enum ToolbarCommand {
    Navigate { input: String },
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    Drag,
    Minimize,
    Maximize,
    Close,
}

/// Events delivered to the event loop from webview callbacks.
#[derive(Debug)]
enum UserEvent {
    Toolbar(ToolbarCommand),
    PageLoad { url: String, loading: bool },
    TitleChanged(String),
}

fn main() -> Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let builder = WindowBuilder::new()
        .with_title("rustsearch")
        .with_window_icon(chrome::app_icon())
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 240.0));
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder.with_undecorated_shadow(true)
    };
    let window = builder.build(&event_loop)?;
    window.set_background_color(Some(chrome_color(window.theme())));
    discord::start();

    let proxy = event_loop.create_proxy();
    let toolbar = build_toolbar(&window, proxy.clone())?;
    let content = build_content(&window, proxy)?;

    let mut resize_direction = None;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let Event::WindowEvent { event, .. } = event else {
            if let Event::UserEvent(event) = event {
                handle_user_event(&window, &toolbar, &content, event, control_flow);
            }
            return;
        };

        match event {
            WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
            WindowEvent::Resized(_) => {
                let (toolbar_bounds, content_bounds) = layout(&window);
                log_err(toolbar.set_bounds(toolbar_bounds));
                log_err(content.set_bounds(content_bounds));
                let js = format!("window.setMaximized({})", window.is_maximized());
                log_err(toolbar.evaluate_script(&js));
            }
            WindowEvent::ThemeChanged(theme) => {
                window.set_background_color(Some(chrome_color(theme)));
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

fn handle_user_event(
    window: &Window,
    toolbar: &WebView,
    content: &WebView,
    event: UserEvent,
    control_flow: &mut ControlFlow,
) {
    match event {
        UserEvent::Toolbar(ToolbarCommand::Drag) => log_err(window.drag_window()),
        UserEvent::Toolbar(ToolbarCommand::Minimize) => window.set_minimized(true),
        UserEvent::Toolbar(ToolbarCommand::Maximize) => {
            window.set_maximized(!window.is_maximized());
        }
        UserEvent::Toolbar(ToolbarCommand::Close) => *control_flow = ControlFlow::Exit,
        UserEvent::Toolbar(cmd) => handle_navigation(content, cmd),
        UserEvent::PageLoad { url, loading } => {
            let js = format!(
                "window.setAddress({}); window.setLoading({loading})",
                js_string(&url)
            );
            log_err(toolbar.evaluate_script(&js));
        }
        UserEvent::TitleChanged(title) => {
            let title = if title.is_empty() {
                "rustsearch".into()
            } else {
                format!("{title} — rustsearch")
            };
            window.set_title(&title);
        }
    }
}

fn handle_navigation(content: &WebView, cmd: ToolbarCommand) {
    let result = match cmd {
        ToolbarCommand::Navigate { input } => {
            content.load_url(navigation::resolve_input(&input).as_str())
        }
        ToolbarCommand::Home => content.load_url(navigation::HOME_URL),
        ToolbarCommand::Back => content.evaluate_script("history.back()"),
        ToolbarCommand::Forward => content.evaluate_script("history.forward()"),
        ToolbarCommand::Reload => content.reload(),
        ToolbarCommand::Stop => content.evaluate_script("window.stop()"),
        // Window commands are handled by the caller.
        _ => Ok(()),
    };
    log_err(result);
}

fn build_toolbar(window: &Window, proxy: EventLoopProxy<UserEvent>) -> Result<WebView> {
    let (bounds, _) = layout(window);
    let webview = WebViewBuilder::new()
        .with_html(TOOLBAR_HTML)
        .with_bounds(bounds)
        .with_background_color(chrome_color(window.theme()))
        .with_ipc_handler(move |request| {
            match serde_json::from_str::<ToolbarCommand>(request.body()) {
                Ok(cmd) => {
                    let _ = proxy.send_event(UserEvent::Toolbar(cmd));
                }
                Err(err) => eprintln!("invalid toolbar message: {err}"),
            }
        })
        .build_as_child(window)?;
    Ok(webview)
}

fn build_content(window: &Window, proxy: EventLoopProxy<UserEvent>) -> Result<WebView> {
    let (_, bounds) = layout(window);
    let title_proxy = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_url(navigation::HOME_URL)
        .with_bounds(bounds)
        .with_on_page_load_handler(move |event, url| {
            let loading = matches!(event, PageLoadEvent::Started);
            let _ = proxy.send_event(UserEvent::PageLoad { url, loading });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(UserEvent::TitleChanged(title));
        })
        .build_as_child(window)?;
    Ok(webview)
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

fn chrome_color(theme: Theme) -> (u8, u8, u8, u8) {
    match theme {
        Theme::Dark => CHROME_DARK,
        _ => CHROME_LIGHT,
    }
}

/// Encodes a Rust string as a JavaScript string literal.
fn js_string(s: &str) -> String {
    serde_json::to_string(s).expect("strings always serialize")
}

fn log_err<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(err) = result {
        eprintln!("rustsearch: {err}");
    }
}
