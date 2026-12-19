//! Downloads: the list shown in the downloads panel, and how to open a downloaded file.
//!
//! Files go to the user's Downloads folder. On Windows, WebView2 reports progress and the
//! download can be cancelled (see `webview2.rs`); elsewhere wry only reports the start and the
//! end. Finished downloads are kept in `rustsearch/downloads.json` in the app data folder.

#[cfg(windows)]
pub mod webview2;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

/// Oldest finished downloads are dropped from the list past this many.
const MAX_DOWNLOADS: usize = 200;

pub type DownloadId = u64;

/// A new id for a download starting now (unique for this run).
pub fn next_id() -> DownloadId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What the web engine reports about a download.
#[derive(Debug)]
pub enum Event {
    Started {
        id: DownloadId,
        url: String,
        path: String,
        total: Option<u64>,
    },
    /// Windows only: other platforms do not report progress.
    #[cfg_attr(not(windows), allow(dead_code))]
    Progress {
        id: DownloadId,
        received: u64,
        total: Option<u64>,
    },
    /// Windows only: elsewhere the end is known by URL (`FinishedUrl`).
    #[cfg_attr(not(windows), allow(dead_code))]
    Finished {
        id: DownloadId,
        state: State,
        path: Option<String>,
    },
    /// Linux and macOS: the end of a download, known by its URL only.
    #[cfg_attr(windows, allow(dead_code))]
    FinishedUrl {
        url: String,
        path: Option<String>,
        success: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Progress,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: DownloadId,
    pub url: String,
    /// Where the file is (or will be) saved.
    pub path: String,
    pub state: State,
    pub received: u64,
    /// Total size, when the server sent it.
    pub total: Option<u64>,
    /// Unix time, in seconds.
    pub started: u64,
}

pub struct Downloads {
    /// Most recent first.
    list: Vec<Download>,
    /// Where the list is saved; `None` keeps it in memory (tests).
    file: Option<PathBuf>,
}

impl Downloads {
    pub fn load() -> Self {
        let file = dirs::data_dir().map(|dir| dir.join("rustsearch").join("downloads.json"));
        let mut list: Vec<Download> = file
            .as_deref()
            .and_then(|file| fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        // Ids are only unique within a run: give the saved ones fresh ids.
        for download in &mut list {
            download.id = next_id();
        }
        Self { list, file }
    }

    #[cfg(test)]
    fn in_memory() -> Self {
        Self {
            list: Vec::new(),
            file: None,
        }
    }

    pub fn list(&self) -> &[Download] {
        &self.list
    }

    pub fn get(&self, id: DownloadId) -> Option<&Download> {
        self.list.iter().find(|d| d.id == id)
    }

    pub fn start(&mut self, id: DownloadId, url: String, path: String, total: Option<u64>) {
        self.list.insert(
            0,
            Download {
                id,
                url,
                path,
                state: State::Progress,
                received: 0,
                total,
                started: now(),
            },
        );
    }

    pub fn progress(&mut self, id: DownloadId, received: u64, total: Option<u64>) {
        if let Some(download) = self.get_mut(id) {
            download.received = received;
            if total.is_some() {
                download.total = total;
            }
        }
    }

    /// Records the end of a download. `path` replaces the planned path when given.
    pub fn finish(&mut self, id: DownloadId, state: State, path: Option<String>) {
        let Some(download) = self.get_mut(id) else {
            return;
        };
        download.state = state;
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            download.path = path;
        }
        if state == State::Done
            && let Ok(meta) = fs::metadata(&download.path)
        {
            download.received = meta.len();
            download.total = Some(meta.len());
        }
        self.save();
    }

    /// Applies an event from the web engine.
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Started {
                id,
                url,
                path,
                total,
            } => self.start(id, url, path, total),
            Event::Progress {
                id,
                received,
                total,
            } => self.progress(id, received, total),
            Event::Finished { id, state, path } => self.finish(id, state, path),
            Event::FinishedUrl { url, path, success } => {
                if let Some(id) = self.in_progress_with_url(&url) {
                    let state = if success { State::Done } else { State::Failed };
                    self.finish(id, state, path);
                }
            }
        }
    }

    /// Without progress reports (Linux, macOS), the end is matched by URL: the oldest
    /// download of `url` still in progress.
    pub fn in_progress_with_url(&self, url: &str) -> Option<DownloadId> {
        self.list
            .iter()
            .rev()
            .find(|d| d.state == State::Progress && d.url == url)
            .map(|d| d.id)
    }

    /// Removes a finished download from the list (the file stays).
    pub fn remove(&mut self, id: DownloadId) {
        let before = self.list.len();
        self.list
            .retain(|d| d.id != id || d.state == State::Progress);
        if self.list.len() != before {
            self.save();
        }
    }

    /// Removes every finished download from the list (the files stay).
    pub fn clear(&mut self) {
        self.list.retain(|d| d.state == State::Progress);
        self.save();
    }

    /// Downloads in progress, and their overall progress (0 to 1) when every size is known.
    pub fn activity(&self) -> (usize, Option<f64>) {
        let active: Vec<_> = self
            .list
            .iter()
            .filter(|d| d.state == State::Progress)
            .collect();
        let total: Option<u64> = active.iter().map(|d| d.total.filter(|&t| t > 0)).sum();
        let received: u64 = active.iter().map(|d| d.received).sum();
        let progress = total.map(|total| (received as f64 / total as f64).min(1.0));
        (active.len(), progress.filter(|_| !active.is_empty()))
    }

    fn get_mut(&mut self, id: DownloadId) -> Option<&mut Download> {
        self.list.iter_mut().find(|d| d.id == id)
    }

    /// Saves the finished downloads (one in progress at exit is lost).
    fn save(&self) {
        let Some(file) = &self.file else { return };
        let finished: Vec<&Download> = self
            .list
            .iter()
            .filter(|d| d.state != State::Progress)
            .take(MAX_DOWNLOADS)
            .collect();
        let result = (|| {
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir)?;
            }
            let tmp = file.with_extension("json.tmp");
            fs::write(&tmp, serde_json::to_vec(&finished)?)?;
            fs::rename(tmp, file)
        })();
        if let Err(err) = result {
            eprintln!("downloads: could not save the list: {err}");
        }
    }
}

/// Where to save a download of `url` when the web engine suggests nothing: the Downloads
/// folder, under the last part of the URL, with " (1)", " (2)"… if the name is taken.
pub fn default_path(url: &str, suggested: &Path) -> PathBuf {
    if suggested.is_absolute() && suggested.file_name().is_some() {
        return suggested.to_path_buf();
    }
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    let name = suggested
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .or_else(|| file_name_from_url(url))
        .unwrap_or_else(|| "download".to_owned());
    unique_path(&dir, &name)
}

fn file_name_from_url(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let last = url.path_segments()?.rev().find(|s| !s.is_empty())?;
    let decoded = percent_decode(last);
    let clean: String = decoded
        .chars()
        .map(|c| {
            if r#"\/:*?"<>|"#.contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.').to_owned();
    (!clean.is_empty()).then_some(clean)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(high << 4 | low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|path| !path.exists())
        .expect("an unused name exists")
}

/// Opens a downloaded file with its default application.
/// File types the browser shows itself, so a finished download opens in a tab. Linux's
/// WebKitGTK has no PDF viewer, so there PDFs go to the system's viewer.
const SHOWN_IN_BROWSER: &[&str] = if cfg!(target_os = "linux") {
    &[]
} else {
    &["pdf"]
};

/// The `file://` URL to open `path` in a tab, if the browser can show that kind of file.
pub fn browser_url(path: &str) -> Option<String> {
    let path = std::path::Path::new(path);
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !SHOWN_IN_BROWSER.contains(&extension.as_str()) || !path.is_file() {
        return None;
    }
    url::Url::from_file_path(path).ok().map(String::from)
}

pub fn open(path: &str) {
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(path).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(path).spawn();
    if let Err(err) = result {
        eprintln!("downloads: could not open {path}: {err}");
    }
}

/// Shows a downloaded file in the file manager (selected, where supported).
pub fn show_in_folder(path: &str) {
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        // `/select,` needs the path in quotes right after the comma, as one argument.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .args(["-R", path])
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = {
        let dir = Path::new(path).parent().unwrap_or(Path::new("/"));
        std::process::Command::new("xdg-open").arg(dir).spawn()
    };
    if let Err(err) = result {
        eprintln!("downloads: could not show {path}: {err}");
    }
}

/// Opens the Downloads folder.
pub fn open_folder() {
    if let Some(dir) = dirs::download_dir() {
        open(&dir.to_string_lossy());
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_goes_from_start_to_finish() {
        let mut downloads = Downloads::in_memory();
        downloads.start(
            7,
            "https://a.com/f.zip".into(),
            "C:/d/f.zip".into(),
            Some(100),
        );
        downloads.progress(7, 40, None);
        assert_eq!(downloads.activity(), (1, Some(0.4)));
        downloads.finish(7, State::Done, Some("C:/d/f (1).zip".into()));
        let d = downloads.get(7).unwrap();
        assert_eq!((d.state, d.path.as_str()), (State::Done, "C:/d/f (1).zip"));
        assert_eq!(downloads.activity(), (0, None));
    }

    #[test]
    fn unknown_sizes_give_no_overall_progress() {
        let mut downloads = Downloads::in_memory();
        downloads.start(1, "https://a.com/a".into(), "a".into(), Some(10));
        downloads.start(2, "https://a.com/b".into(), "b".into(), None);
        assert_eq!(downloads.activity(), (2, None));
    }

    #[test]
    fn ends_are_matched_by_url_oldest_first() {
        let mut downloads = Downloads::in_memory();
        downloads.start(1, "https://a.com/x".into(), "x".into(), None);
        downloads.start(2, "https://a.com/x".into(), "x (1)".into(), None);
        assert_eq!(downloads.in_progress_with_url("https://a.com/x"), Some(1));
        downloads.finish(1, State::Failed, None);
        assert_eq!(downloads.in_progress_with_url("https://a.com/x"), Some(2));
    }

    #[test]
    fn only_finished_downloads_are_removed() {
        let mut downloads = Downloads::in_memory();
        downloads.start(1, "https://a.com/a".into(), "a".into(), None);
        downloads.start(2, "https://a.com/b".into(), "b".into(), None);
        downloads.finish(2, State::Cancelled, None);
        downloads.remove(1);
        assert_eq!(downloads.list().len(), 2, "a download in progress stays");
        downloads.clear();
        assert_eq!(downloads.list().len(), 1);
        assert_eq!(downloads.list()[0].id, 1);
    }

    #[test]
    fn file_names_come_from_the_url() {
        assert_eq!(
            file_name_from_url("https://a.com/files/My%20Report.pdf?x=1").as_deref(),
            Some("My Report.pdf")
        );
        assert_eq!(
            file_name_from_url("https://a.com/a%2F..%5Cb.txt").as_deref(),
            Some("a_.._b.txt"),
            "no path separators"
        );
        assert_eq!(
            file_name_from_url("https://a.com/%C3%A9t%C3%A9.txt").as_deref(),
            Some("été.txt")
        );
        assert_eq!(file_name_from_url("https://a.com/"), None);
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = std::env::temp_dir().join(format!("rustsearch-dl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("f.zip"), "").unwrap();
        fs::write(dir.join("f (1).zip"), "").unwrap();
        let path = unique_path(&dir, "f.zip");
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(path.file_name().unwrap(), "f (2).zip");
    }

    #[test]
    fn an_absolute_suggestion_is_kept() {
        let suggested = std::env::temp_dir().join("x.bin");
        assert_eq!(default_path("https://a.com/y", &suggested), suggested);
    }
}
