//! Where the browser keeps its web data: cookies, logins, local storage, cache.
//!
//! The profile lives in the user's local app data folder (`%LOCALAPPDATA%\rustsearch\profile`
//! on Windows, `~/.local/share/rustsearch/profile` on Linux, `~/Library/Application
//! Support/rustsearch/profile` on macOS), so it does not depend on where the program is
//! installed and survives updates.
//!
//! Version 0.1.0 let WebView2 use its default folder next to the executable
//! (`rustsearch.exe.WebView2`); that profile is copied over once so nobody gets logged out.

use std::{fs, io, path::Path, path::PathBuf};

/// The profile folder, or `None` to let the web engine pick its default.
pub fn dir() -> Option<PathBuf> {
    let dir = dirs::data_local_dir()?.join("rustsearch").join("profile");
    #[cfg(windows)]
    if !dir.exists() {
        migrate_legacy_profile(&dir);
    }
    Some(dir)
}

#[cfg(windows)]
fn migrate_legacy_profile(new_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let (Some(folder), Some(name)) = (exe.parent(), exe.file_name()) else {
        return;
    };
    let mut legacy_name = name.to_os_string();
    legacy_name.push(".WebView2");
    let legacy = folder.join(legacy_name);
    if !legacy.is_dir() {
        return;
    }
    match copy_dir(&legacy, new_dir) {
        Ok(()) => eprintln!(
            "profile: copied {} to {}",
            legacy.display(),
            new_dir.display()
        ),
        Err(err) => {
            eprintln!("profile: could not copy the old profile: {err}");
            // Start clean rather than with half a profile.
            let _ = fs::remove_dir_all(new_dir);
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_nested_folders() {
        let root =
            std::env::temp_dir().join(format!("rustsearch-profile-test-{}", std::process::id()));
        let from = root.join("old");
        let to = root.join("new");
        fs::create_dir_all(from.join("EBWebView/Default/Network")).unwrap();
        fs::write(
            from.join("EBWebView/Default/Network/Cookies"),
            b"cookie data",
        )
        .unwrap();

        copy_dir(&from, &to).unwrap();
        assert_eq!(
            fs::read(to.join("EBWebView/Default/Network/Cookies")).unwrap(),
            b"cookie data"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
