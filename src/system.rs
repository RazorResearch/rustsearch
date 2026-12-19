//! Opens files, links and settings pages with the application the system has for them.

use std::io;

/// Opens `target`: a path, or a URI such as `ms-settings:…` or `mailto:…`.
///
/// This goes through `ShellExecute` rather than `explorer.exe <target>`: Explorer opens the
/// Documents folder, without any error, when it does not understand its argument (a URI with
/// a query, a path with a comma).
#[cfg(windows)]
pub fn open(target: &str) -> io::Result<()> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR, w},
    };
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Above 32 means success; other values are error codes.
    match result.0 as isize {
        code if code > 32 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

#[cfg(not(windows))]
pub fn open(target: &str) -> io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(target)
        .spawn()
        .map(drop)
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn unknown_targets_report_an_error() {
        assert!(super::open(r"C:\rustsearch-does-not-exist\file.txt").is_err());
    }

    /// Opens the Settings window: `cargo test -- --ignored opens_default_apps_settings`.
    #[test]
    #[ignore = "opens a window"]
    fn opens_default_apps_settings() {
        super::open("ms-settings:defaultapps?registeredAppUser=rustsearch").unwrap();
    }
}
