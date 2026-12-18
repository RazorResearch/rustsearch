//! Windows: hooks the shields into WebView2.
//!
//! Every request a page makes goes through `WebResourceRequested`, where it is checked against
//! the filter engine. Blocked requests get an empty 403 response and never reach the network.
//! Requests that go through also carry the Global Privacy Control signal (`Sec-GPC: 1`).

use std::{cell::RefCell, rc::Rc};

use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::{WebView, WebViewExtWindows};

use super::Shields;

/// WebView2 browser arguments shared by every webview (they must all use the same ones).
/// The first part repeats wry's defaults, which are replaced when arguments are given.
/// `default_public_interface_only` stops WebRTC from revealing local IP addresses.
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --force-webrtc-ip-handling-policy=default_public_interface_only";

/// Filters the requests of a content webview. `navigating_to` holds the URL of the current
/// top-level navigation (set by the navigation handler): that document is never blocked.
/// `on_blocked` runs for each blocked request.
pub fn install(
    webview: &WebView,
    shields: Rc<RefCell<Shields>>,
    navigating_to: Rc<RefCell<String>>,
    on_blocked: impl Fn() + 'static,
) -> windows::core::Result<()> {
    let core = webview.webview();
    let env = webview.environment();

    unsafe {
        // Since WebView2 1.0.2420 the filter can also cover iframes and workers, where most
        // ads and trackers run; older runtimes only see the requests of the main document.
        let all = HSTRING::from("*");
        match core.cast::<ICoreWebView2_22>() {
            Ok(core22) => core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &all,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => {
                core.AddWebResourceRequestedFilter(&all, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?
            }
        }

        let mut token = Default::default();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                let request = args.Request()?;
                let url = {
                    let mut uri = PWSTR::null();
                    request.Uri(&mut uri)?;
                    take_pwstr(uri)
                };
                let page_url = {
                    let mut uri = PWSTR::null();
                    sender.Source(&mut uri)?;
                    take_pwstr(uri)
                };

                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut context)?;
                let main_frame = url == page_url || url == *navigating_to.borrow();
                let request_type = match request_type(context, main_frame) {
                    Some(kind) => kind,
                    None => return Ok(()), // the page itself: never blocked
                };

                if shields.borrow().should_block(&url, &page_url, request_type) {
                    let response = env.CreateWebResourceResponse(
                        None,
                        403,
                        &HSTRING::from("Blocked by rustsearch"),
                        &HSTRING::new(),
                    )?;
                    args.SetResponse(&response)?;
                    on_blocked();
                } else if let Ok(headers) = request.Headers() {
                    let _ = headers.SetHeader(&HSTRING::from("Sec-GPC"), &HSTRING::from("1"));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Adds a script that runs in every frame before the page's own scripts, and returns its id
/// for [`remove_script`]. Unlike wry's initialization scripts, it can be replaced later.
pub fn add_script(webview: &WebView, js: &str) -> windows::core::Result<String> {
    let core = webview.webview();
    let js = HSTRING::from(js);
    let id = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let id_out = id.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            core.AddScriptToExecuteOnDocumentCreated(&js, &handler)
                .map_err(Into::into)
        }),
        Box::new(move |result, script_id| {
            *id_out.lock().unwrap() = script_id;
            result
        }),
    )
    .map_err(|err| windows::core::Error::new(windows::core::HRESULT(-1), format!("{err:?}")))?;
    Ok(std::mem::take(&mut *id.lock().unwrap()))
}

pub fn remove_script(webview: &WebView, id: &str) -> windows::core::Result<()> {
    unsafe {
        webview
            .webview()
            .RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id))
    }
}

/// Sets Edge's own tracking prevention to its strictest level, for every webview of the
/// profile (it complements the filter lists).
pub fn set_strict_tracking_prevention(webview: &WebView) -> windows::core::Result<()> {
    unsafe {
        let profile = webview.webview().cast::<ICoreWebView2_13>()?.Profile()?;
        profile
            .cast::<ICoreWebView2Profile3>()?
            .SetPreferredTrackingPreventionLevel(COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT)
    }
}

/// Maps a WebView2 resource context to adblock's request types. `None` for the page itself.
fn request_type(
    context: COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
    main_frame: bool,
) -> Option<&'static str> {
    Some(match context {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT if main_frame => return None,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "sub_frame",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_TEXT_TRACK => {
            "media"
        }
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_CSP_VIOLATION_REPORT => "csp_report",
        _ => "other",
    })
}
