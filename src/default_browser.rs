//! Default web browser: registration, detection, and the "make it your default" prompt.
//!
//! - **Windows**: since Windows 10, an app cannot make itself the default browser. Like Chrome
//!   and Edge, rustsearch registers itself as a browser (per user, in `HKCU`) at every launch,
//!   checks whether the user picked it for `https` links, and otherwise offers to open the
//!   Settings page where the user confirms. The installer's uninstaller removes the
//!   registration (see `packaging/windows/installer.nsi`).
//! - **Linux**: uses `xdg-settings`, when the `.desktop` file of the package is installed.
//! - **macOS**: not supported yet; no prompt is shown.
//!
//! Nothing happens in debug builds, so `cargo run` never registers a development build.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

/// Whether this build should register itself and offer to become the default browser.
pub fn is_supported() -> bool {
    !cfg!(debug_assertions) && platform::is_supported()
}

/// Registers rustsearch as a web browser with the system (Windows only; the Linux package
/// does it through its `.desktop` file).
pub fn register() {
    if let Err(err) = platform::register() {
        eprintln!("default browser: could not register: {err}");
    }
}

pub fn is_default() -> bool {
    platform::is_default()
}

/// Makes rustsearch the default browser, or opens the system page where the user does it.
pub fn make_default() {
    if let Err(err) = platform::make_default() {
        eprintln!("default browser: {err}");
    }
}

/// Whether the prompt should be shown at this launch.
pub fn should_ask() -> bool {
    is_supported() && !Prefs::load().never_ask && !is_default()
}

/// Remembers that the user does not want to be asked again.
pub fn never_ask_again() {
    let prefs = Prefs { never_ask: true };
    prefs.save();
}

#[derive(Default, Serialize, Deserialize)]
struct Prefs {
    #[serde(default)]
    never_ask: bool,
}

impl Prefs {
    fn path() -> Option<PathBuf> {
        Some(
            dirs::config_dir()?
                .join("rustsearch")
                .join("default-browser.json"),
        )
    }

    fn load() -> Self {
        Self::path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, bytes);
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::io;

    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    /// Name under `RegisteredApplications` and `StartMenuInternet`.
    const APP: &str = "rustsearch";
    /// The class that opens links and HTML files with rustsearch.
    const PROG_ID: &str = "rustsearchHTML";
    /// The class that opens PDF files with rustsearch (WebView2 has a PDF viewer).
    const PDF_PROG_ID: &str = "rustsearchPDF";

    pub fn is_supported() -> bool {
        true
    }

    pub fn register() -> io::Result<()> {
        let exe = std::env::current_exe()?;
        let exe = exe.display();
        let open = format!("\"{exe}\" \"%1\"");
        let icon = format!("\"{exe}\",0");
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // The class: how Windows opens a link or a file with rustsearch.
        let class = format!(r"Software\Classes\{PROG_ID}");
        let (key, _) = hkcu.create_subkey(&class)?;
        key.set_value("", &"rustsearch HTML Document")?;
        key.set_value("URL Protocol", &"")?;
        hkcu.create_subkey(format!(r"{class}\DefaultIcon"))?
            .0
            .set_value("", &icon)?;
        hkcu.create_subkey(format!(r"{class}\shell\open\command"))?
            .0
            .set_value("", &open)?;

        // PDF files: their own class, offered under "Open with" without taking over the
        // user's PDF reader; the user can pick rustsearch as the default in Settings.
        let pdf_class = format!(r"Software\Classes\{PDF_PROG_ID}");
        hkcu.create_subkey(&pdf_class)?
            .0
            .set_value("", &"rustsearch PDF Document")?;
        hkcu.create_subkey(format!(r"{pdf_class}\DefaultIcon"))?
            .0
            .set_value("", &icon)?;
        hkcu.create_subkey(format!(r"{pdf_class}\shell\open\command"))?
            .0
            .set_value("", &open)?;
        hkcu.create_subkey(r"Software\Classes\.pdf\OpenWithProgids")?
            .0
            .set_value(PDF_PROG_ID, &"")?;

        // The browser and what it can open, listed in Settings > Apps > Default apps.
        let client = format!(r"Software\Clients\StartMenuInternet\{APP}");
        hkcu.create_subkey(&client)?.0.set_value("", &APP)?;
        hkcu.create_subkey(format!(r"{client}\DefaultIcon"))?
            .0
            .set_value("", &icon)?;
        hkcu.create_subkey(format!(r"{client}\shell\open\command"))?
            .0
            .set_value("", &format!("\"{exe}\""))?;
        let capabilities = format!(r"{client}\Capabilities");
        let (key, _) = hkcu.create_subkey(&capabilities)?;
        key.set_value("ApplicationName", &APP)?;
        key.set_value("ApplicationIcon", &icon)?;
        key.set_value(
            "ApplicationDescription",
            &"A small, native web browser written in Rust",
        )?;
        let (urls, _) = hkcu.create_subkey(format!(r"{capabilities}\URLAssociations"))?;
        for scheme in ["http", "https"] {
            urls.set_value(scheme, &PROG_ID)?;
        }
        let (files, _) = hkcu.create_subkey(format!(r"{capabilities}\FileAssociations"))?;
        for extension in [".htm", ".html", ".shtml", ".xht", ".xhtml"] {
            files.set_value(extension, &PROG_ID)?;
        }
        files.set_value(".pdf", &PDF_PROG_ID)?;
        hkcu.create_subkey(format!(r"{capabilities}\StartMenu"))?
            .0
            .set_value("StartMenuInternet", &APP)?;

        hkcu.create_subkey(r"Software\RegisteredApplications")?
            .0
            .set_value(APP, &capabilities)?;
        notify_association_change();
        Ok(())
    }

    /// The user's choice for `https` links. Windows 11 24H2 and later keep it under
    /// `UserChoiceLatest`; earlier versions under `UserChoice`.
    pub fn is_default() -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let base = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https";
        ["UserChoiceLatest", "UserChoice"].iter().any(|choice| {
            hkcu.open_subkey(format!(r"{base}\{choice}"))
                .and_then(|key| key.get_value::<String, _>("ProgId"))
                .is_ok_and(|prog_id| prog_id == PROG_ID)
        })
    }

    /// Opens Settings on rustsearch's default apps page, where the user confirms.
    pub fn make_default() -> io::Result<()> {
        register()?;
        std::process::Command::new("explorer.exe")
            .arg(format!("ms-settings:defaultapps?registeredAppUser={APP}"))
            .spawn()?;
        Ok(())
    }

    fn notify_association_change() {
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::{io, path::Path, process::Command};

    /// Installed by the `.deb` package (see `packaging/linux/rustsearch.desktop`).
    const DESKTOP_FILE: &str = "rustsearch.desktop";

    pub fn is_supported() -> bool {
        let installed = |dir: &Path| dir.join("applications").join(DESKTOP_FILE).exists();
        dirs::data_dir().is_some_and(|dir| installed(&dir))
            || ["/usr/share", "/usr/local/share"]
                .iter()
                .any(|dir| installed(Path::new(dir)))
    }

    pub fn register() -> io::Result<()> {
        Ok(())
    }

    pub fn is_default() -> bool {
        Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == DESKTOP_FILE)
    }

    pub fn make_default() -> io::Result<()> {
        let status = Command::new("xdg-settings")
            .args(["set", "default-web-browser", DESKTOP_FILE])
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                "xdg-settings could not set the default browser",
            ))
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use std::io;

    pub fn is_supported() -> bool {
        false
    }

    pub fn register() -> io::Result<()> {
        Ok(())
    }

    pub fn is_default() -> bool {
        false
    }

    pub fn make_default() -> io::Result<()> {
        Ok(())
    }
}
