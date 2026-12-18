//! Automatic updates from GitHub Releases.
//!
//! A background thread asks GitHub for the latest release. When it is newer than the running
//! version and has a build for this platform, the build is downloaded, checked against the
//! SHA-256 checksum published next to it, and swapped in for the running executable. The new
//! version starts at the next launch; the toolbar offers to restart right away.
//!
//! Releases are produced by `.github/workflows/release.yml` when a `v*` tag is pushed.
//! Updates are skipped in debug builds (`cargo run`), when `RUSTSEARCH_NO_UPDATE` is set, and
//! when the program cannot replace itself: a Linux package (updated by the package manager),
//! an AppImage (read-only), or any folder the user cannot write to.

use std::{fs, thread, time::Duration};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/RazorResearch/rustsearch/releases/latest";

/// Name of the release asset for this platform, if releases provide one. Must match the
/// `asset` names in `.github/workflows/release.yml`.
const ASSET_NAME: Option<&str> = if cfg!(all(windows, target_arch = "x86_64")) {
    Some("rustsearch-windows-x86_64.exe")
} else if cfg!(all(windows, target_arch = "aarch64")) {
    Some("rustsearch-windows-aarch64.exe")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("rustsearch-linux-x86_64")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("rustsearch-linux-aarch64")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("rustsearch-macos-aarch64")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("rustsearch-macos-x86_64")
} else {
    None
};

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

/// Starts the update thread. `on_installed` receives the version that will run after a
/// restart.
pub fn spawn(on_installed: impl Fn(String) + Send + 'static) {
    if cfg!(debug_assertions) || std::env::var_os("RUSTSEARCH_NO_UPDATE").is_some() {
        return;
    }
    let Some(asset_name) = ASSET_NAME else {
        return;
    };
    if !can_replace_itself() {
        eprintln!("updater: this installation is updated by its package manager");
        return;
    }

    let spawned = thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            thread::sleep(FIRST_CHECK_DELAY);
            loop {
                match check_and_install(asset_name) {
                    Ok(Some(version)) => {
                        on_installed(version);
                        return; // the next check happens after the restart
                    }
                    Ok(None) => {}
                    Err(err) => eprintln!("updater: {err}"),
                }
                thread::sleep(CHECK_INTERVAL);
            }
        });
    if let Err(err) = spawned {
        eprintln!("updater: could not start thread: {err}");
    }
}

/// Installs the latest release if it is newer. Returns its version when one was installed.
fn check_and_install(asset_name: &str) -> anyhow::Result<Option<String>> {
    let response = ureq::get(LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "rustsearch-updater")
        .call();
    let body = match response {
        Ok(mut response) => response.body_mut().read_to_string()?,
        // No release published yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let Some(update) = find_update(&body, env!("CARGO_PKG_VERSION"), asset_name)? else {
        return Ok(None);
    };

    let binary = download(&update.binary_url)?;
    let checksum_file = String::from_utf8(download(&update.checksum_url)?)?;
    let expected = parse_checksum(&checksum_file)
        .ok_or_else(|| anyhow::anyhow!("malformed checksum file for {}", update.version))?;
    let actual = sha256_hex(&binary);
    if !actual.eq_ignore_ascii_case(expected) {
        anyhow::bail!(
            "checksum mismatch for {}: refusing the update",
            update.version
        );
    }

    let staged = std::env::temp_dir().join(format!(
        "rustsearch-{}{}",
        update.version,
        std::env::consts::EXE_SUFFIX
    ));
    fs::write(&staged, &binary)?;
    let replaced = self_replace::self_replace(&staged);
    let _ = fs::remove_file(&staged);
    replaced?;

    eprintln!("updater: installed {}", update.version);
    Ok(Some(update.version))
}

/// Whether the running executable can be swapped for a new one.
fn can_replace_itself() -> bool {
    if std::env::var_os("APPIMAGE").is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    if cfg!(target_os = "linux") && exe.starts_with("/usr") {
        return false;
    }
    // The new executable is written next to the old one: the folder must be writable.
    let Some(folder) = exe.parent() else {
        return false;
    };
    let probe = folder.join(".rustsearch-update-check");
    let writable = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    let _ = fs::remove_file(&probe);
    writable
}

fn download(url: &str) -> anyhow::Result<Vec<u8>> {
    Ok(ureq::get(url)
        .header("User-Agent", "rustsearch-updater")
        .call()?
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()?)
}

#[derive(Debug, PartialEq)]
struct Update {
    version: String,
    binary_url: String,
    checksum_url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Reads GitHub's "latest release" answer. `Some` when it is a newer stable version that
/// ships both `asset_name` and its `.sha256` checksum.
fn find_update(json: &str, current: &str, asset_name: &str) -> anyhow::Result<Option<Update>> {
    let release: Release = serde_json::from_str(json)?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let latest = Version::parse(release.tag_name.trim_start_matches(['v', 'V']))?;
    if latest <= Version::parse(current)? {
        return Ok(None);
    }
    let url_of = |name: &str| {
        release
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .map(|asset| asset.browser_download_url.clone())
    };
    let (Some(binary_url), Some(checksum_url)) =
        (url_of(asset_name), url_of(&format!("{asset_name}.sha256")))
    else {
        return Ok(None);
    };
    Ok(Some(Update {
        version: latest.to_string(),
        binary_url,
        checksum_url,
    }))
}

/// The hash in a `sha256sum` line: `<64 hex digits>  <file name>`.
fn parse_checksum(file: &str) -> Option<&str> {
    let hash = file.split_whitespace().next()?;
    (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then_some(hash)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASSET: &str = "rustsearch-windows-x86_64.exe";

    fn release(tag: &str, assets: &[&str]) -> String {
        let assets: Vec<_> = assets
            .iter()
            .map(|name| {
                serde_json::json!({
                    "name": name,
                    "browser_download_url": format!("https://github.com/dl/{name}"),
                })
            })
            .collect();
        serde_json::json!({ "tag_name": tag, "assets": assets }).to_string()
    }

    #[test]
    fn newer_release_with_assets_is_an_update() {
        let json = release("v0.2.0", &[ASSET, &format!("{ASSET}.sha256")]);
        let update = find_update(&json, "0.1.0", ASSET).unwrap().unwrap();
        assert_eq!(update.version, "0.2.0");
        assert_eq!(update.binary_url, format!("https://github.com/dl/{ASSET}"));
        assert_eq!(
            update.checksum_url,
            format!("https://github.com/dl/{ASSET}.sha256")
        );
    }

    #[test]
    fn uppercase_tag_prefix_is_accepted() {
        let json = release("V1.1.0", &[ASSET, &format!("{ASSET}.sha256")]);
        let update = find_update(&json, "1.0.0", ASSET).unwrap().unwrap();
        assert_eq!(update.version, "1.1.0");
    }

    #[test]
    fn same_or_older_release_is_ignored() {
        let assets = [ASSET, &format!("{ASSET}.sha256")];
        assert_eq!(
            find_update(&release("v0.1.0", &assets), "0.1.0", ASSET).unwrap(),
            None
        );
        assert_eq!(
            find_update(&release("v0.0.9", &assets), "0.1.0", ASSET).unwrap(),
            None
        );
    }

    #[test]
    fn release_without_checksum_is_ignored() {
        assert_eq!(
            find_update(&release("v9.0.0", &[ASSET]), "0.1.0", ASSET).unwrap(),
            None
        );
    }

    #[test]
    fn checksum_lines_are_validated() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse_checksum(&format!("{hash}  {ASSET}\n")),
            Some(hash.as_str())
        );
        assert_eq!(parse_checksum("not-a-hash  file"), None);
        assert_eq!(parse_checksum(""), None);
    }

    #[test]
    fn sha256_matches_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
