//! Windows: takes over WebView2's downloads, to report their progress and cancel them.
//!
//! Marking the `DownloadStarting` event as handled hides Edge's own download bubble; the
//! downloads panel replaces it.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
    Microsoft::Web::WebView2::Win32::*, StateChangedEventHandler, take_pwstr,
};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::{WebView, WebViewExtWindows};

use super::{DownloadId, Event, State};

/// Progress is reported at most this often per download.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

thread_local! {
    /// Downloads in progress, to cancel them. WebView2 objects live on the UI thread.
    static OPERATIONS: RefCell<HashMap<DownloadId, ICoreWebView2DownloadOperation>> =
        RefCell::new(HashMap::new());
}

/// Handles the downloads started from `webview`; `on_event` runs on the UI thread.
pub fn install(webview: &WebView, on_event: impl Fn(Event) + 'static) -> windows::core::Result<()> {
    let core = webview.webview().cast::<ICoreWebView2_4>()?;
    let on_event = Rc::new(on_event);
    let mut token = Default::default();
    unsafe {
        core.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let operation = args.DownloadOperation()?;

                let mut uri = PWSTR::null();
                operation.Uri(&mut uri)?;
                let url = take_pwstr(uri);
                let mut suggested = PWSTR::null();
                args.ResultFilePath(&mut suggested)?;
                let path = super::default_path(&url, &PathBuf::from(take_pwstr(suggested)));
                args.SetResultFilePath(&HSTRING::from(path.as_os_str()))?;
                args.SetHandled(true)?;

                let id = super::next_id();
                on_event(Event::Started {
                    id,
                    url,
                    path: path.to_string_lossy().into_owned(),
                    total: total_bytes(&operation),
                });
                OPERATIONS.with(|ops| ops.borrow_mut().insert(id, operation.clone()));

                let progress_event = on_event.clone();
                let last_report = Cell::new(Instant::now());
                let mut token = Default::default();
                operation.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                        let Some(operation) = operation else {
                            return Ok(());
                        };
                        if last_report.get().elapsed() < PROGRESS_INTERVAL {
                            return Ok(());
                        }
                        last_report.set(Instant::now());
                        let mut received = 0;
                        operation.BytesReceived(&mut received)?;
                        progress_event(Event::Progress {
                            id,
                            received: received.max(0) as u64,
                            total: total_bytes(&operation),
                        });
                        Ok(())
                    })),
                    &mut token,
                )?;

                let state_event = on_event.clone();
                operation.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |operation, _| {
                        let Some(operation) = operation else {
                            return Ok(());
                        };
                        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                        operation.State(&mut state)?;
                        if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            return Ok(());
                        }
                        let state = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                            State::Done
                        } else {
                            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                            operation.InterruptReason(&mut reason)?;
                            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
                                State::Cancelled
                            } else {
                                State::Failed
                            }
                        };
                        let mut path = PWSTR::null();
                        operation.ResultFilePath(&mut path)?;
                        OPERATIONS.with(|ops| ops.borrow_mut().remove(&id));
                        state_event(Event::Finished {
                            id,
                            state,
                            path: Some(take_pwstr(path)),
                        });
                        Ok(())
                    })),
                    &mut token,
                )?;
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Cancels a download in progress.
pub fn cancel(id: DownloadId) {
    // Cancelling may report the end right away, which updates `OPERATIONS`: no borrow held.
    let operation = OPERATIONS.with(|ops| ops.borrow().get(&id).cloned());
    if let Some(operation) = operation
        && let Err(err) = unsafe { operation.Cancel() }
    {
        eprintln!("downloads: could not cancel: {err}");
    }
}

fn total_bytes(operation: &ICoreWebView2DownloadOperation) -> Option<u64> {
    let mut total = 0;
    unsafe { operation.TotalBytesToReceive(&mut total) }.ok()?;
    (total > 0).then_some(total as u64)
}
