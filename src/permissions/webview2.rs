//! Windows: takes over WebView2's permission requests and external application launches,
//! so they are asked in rustsearch's prompt instead of Edge's.
//!
//! A permission request is marked as handled (no Edge bubble) and held with a deferral
//! until the user answers; the page waits meanwhile. A launch is always cancelled, and
//! rustsearch starts the application itself if the user agrees.

use std::{cell::RefCell, collections::HashMap};

use webview2_com::{
    LaunchingExternalUriSchemeEventHandler, Microsoft::Web::WebView2::Win32::*,
    PermissionRequestedEventHandler, take_pwstr,
};
use windows::core::{Interface, PWSTR};
use wry::{WebView, WebViewExtWindows};

use super::{Answer, Kind, RequestId};

thread_local! {
    /// Requests waiting for an answer. WebView2 objects live on the UI thread.
    static PENDING: RefCell<HashMap<RequestId, (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)>> =
        RefCell::new(HashMap::new());
}

/// Hooks `webview`. `on_permission(id, page url, kind)` and `on_launch(uri, origin)` run on
/// the UI thread.
pub fn install(
    webview: &WebView,
    on_permission: impl Fn(RequestId, String, Kind) + 'static,
    on_launch: impl Fn(String, String) + 'static,
) -> windows::core::Result<()> {
    let core = webview.webview();
    let mut token = Default::default();
    unsafe {
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                // Already decided (by the profile's saved choice or another handler).
                let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
                args.State(&mut state)?;
                if state != COREWEBVIEW2_PERMISSION_STATE_DEFAULT {
                    return Ok(());
                }
                let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                args.PermissionKind(&mut kind)?;
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);

                if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs2>() {
                    args.SetHandled(true)?;
                }
                let deferral = args.GetDeferral()?;
                let id = super::next_id();
                PENDING.with(|pending| pending.borrow_mut().insert(id, (args, deferral)));
                on_permission(id, uri, kind_of(kind));
                Ok(())
            })),
            &mut token,
        )?;

        if let Ok(core) = core.cast::<ICoreWebView2_18>() {
            core.add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    args.SetCancel(true)?;
                    let (mut uri, mut origin) = (PWSTR::null(), PWSTR::null());
                    args.Uri(&mut uri)?;
                    args.InitiatingOrigin(&mut origin)?;
                    on_launch(take_pwstr(uri), take_pwstr(origin));
                    Ok(())
                })),
                &mut token,
            )?;
        }
    }
    Ok(())
}

/// Gives the user's answer to the page that asked.
pub fn answer(id: RequestId, answer: Answer) {
    let Some((args, deferral)) = PENDING.with(|pending| pending.borrow_mut().remove(&id)) else {
        return;
    };
    let state = match answer {
        Answer::Allow => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        Answer::Block | Answer::Dismiss => COREWEBVIEW2_PERMISSION_STATE_DENY,
    };
    unsafe {
        // Closing the prompt refuses this time only; a choice is kept by the profile.
        if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            let _ = args.SetSavesInProfile(answer != Answer::Dismiss);
        }
        let _ = args.SetState(state);
        let _ = deferral.Complete();
    }
}

fn kind_of(kind: COREWEBVIEW2_PERMISSION_KIND) -> Kind {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Kind::Camera,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Kind::Microphone,
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Kind::Location,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Kind::Notifications,
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => Kind::Sensors,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Kind::Clipboard,
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => Kind::Downloads,
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => Kind::Files,
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => Kind::Autoplay,
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => Kind::Fonts,
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => Kind::Midi,
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT => Kind::Screens,
        _ => Kind::Other,
    }
}
