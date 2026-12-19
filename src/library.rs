//! History and bookmarks, saved as JSON in the user's app data folder
//! (`rustsearch/history.json` and `rustsearch/bookmarks.json`).

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

/// Oldest history entries are dropped past this many pages.
const MAX_HISTORY: usize = 3000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    /// Unix time, in seconds.
    pub last_visit: u64,
    pub visits: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Unix time, in seconds.
    pub added: u64,
}

pub struct Library {
    /// Most recent first, one entry per page.
    history: Vec<HistoryEntry>,
    /// Most recently added first.
    bookmarks: Vec<Bookmark>,
    /// Where the files go; `None` keeps everything in memory (tests).
    dir: Option<PathBuf>,
}

impl Library {
    pub fn load() -> Self {
        let dir = dirs::data_dir().map(|dir| dir.join("rustsearch"));
        let path = |name: &str| dir.as_deref().map(|dir| dir.join(name));
        Self {
            history: path("history.json").and_then(read_json).unwrap_or_default(),
            bookmarks: path("bookmarks.json")
                .and_then(read_json)
                .unwrap_or_default(),
            dir,
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            history: Vec::new(),
            bookmarks: Vec::new(),
            dir: None,
        }
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    /// Records a finished page load. Internal pages (`about:`, `data:`…) are skipped.
    pub fn record_visit(&mut self, url: &str, title: &str) {
        if !is_recordable(url) {
            return;
        }
        let mut entry = match self.history.iter().position(|e| e.url == url) {
            Some(index) => self.history.remove(index),
            None => HistoryEntry {
                url: url.to_owned(),
                title: String::new(),
                last_visit: 0,
                visits: 0,
            },
        };
        entry.visits = entry.visits.saturating_add(1);
        entry.last_visit = now();
        if !title.is_empty() {
            entry.title = title.to_owned();
        }
        self.history.insert(0, entry);
        self.history.truncate(MAX_HISTORY);
        self.save_history();
    }

    /// A page's title often arrives after it has loaded.
    pub fn update_title(&mut self, url: &str, title: &str) {
        if title.is_empty() {
            return;
        }
        if let Some(entry) = self.history.iter_mut().find(|e| e.url == url)
            && entry.title != title
        {
            entry.title = title.to_owned();
            self.save_history();
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    /// Adds `url` to the bookmarks, or removes it if it is there. Returns whether it is now
    /// bookmarked.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        if !is_recordable(url) {
            return false;
        }
        if self.is_bookmarked(url) {
            self.remove_bookmark(url);
            return false;
        }
        let title = if title.is_empty() { url } else { title };
        self.bookmarks.insert(
            0,
            Bookmark {
                url: url.to_owned(),
                title: title.to_owned(),
                added: now(),
            },
        );
        self.save_bookmarks();
        true
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.url != url);
        if self.bookmarks.len() != before {
            self.save_bookmarks();
        }
    }

    pub fn remove_history(&mut self, url: &str) {
        let before = self.history.len();
        self.history.retain(|e| e.url != url);
        if self.history.len() != before {
            self.save_history();
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.save_history();
    }

    fn save_history(&self) {
        self.save("history.json", &self.history);
    }

    fn save_bookmarks(&self) {
        self.save("bookmarks.json", &self.bookmarks);
    }

    fn save<T: Serialize>(&self, name: &str, value: &T) {
        let Some(dir) = &self.dir else { return };
        if let Err(err) = write_json(dir, name, value) {
            eprintln!("library: could not save {name}: {err}");
        }
    }
}

/// Pages worth keeping: web pages and local files.
pub fn is_recordable(url: &str) -> bool {
    ["http://", "https://", "file://"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
        && !crate::whats_new::is_internal(url)
}

/// Unix time, in seconds.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: PathBuf) -> Option<T> {
    let bytes = fs::read(&path).ok()?;
    serde_json::from_slice(&bytes)
        .inspect_err(|err| eprintln!("library: ignoring {}: {err}", path.display()))
        .ok()
}

/// Writes to a temporary file first, so a crash never leaves a half-written file.
fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, serde_json::to_vec(value)?)?;
    fs::rename(tmp, dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visits_move_to_the_top_and_count() {
        let mut lib = Library::in_memory();
        lib.record_visit("https://a.com/", "A");
        lib.record_visit("https://b.com/", "");
        lib.record_visit("https://a.com/", "");
        let urls: Vec<_> = lib.history().iter().map(|e| e.url.as_str()).collect();
        assert_eq!(urls, ["https://a.com/", "https://b.com/"]);
        assert_eq!(lib.history()[0].visits, 2);
        assert_eq!(
            lib.history()[0].title,
            "A",
            "an empty title keeps the old one"
        );
    }

    #[test]
    fn internal_pages_are_not_recorded() {
        let mut lib = Library::in_memory();
        lib.record_visit("about:blank", "");
        lib.record_visit("data:text/html,hi", "");
        assert!(lib.history().is_empty());
        assert!(!lib.toggle_bookmark("about:blank", ""));
    }

    #[test]
    fn titles_arrive_later() {
        let mut lib = Library::in_memory();
        lib.record_visit("https://a.com/", "");
        lib.update_title("https://a.com/", "Page A");
        assert_eq!(lib.history()[0].title, "Page A");
    }

    #[test]
    fn history_is_capped() {
        let mut lib = Library::in_memory();
        for i in 0..MAX_HISTORY + 10 {
            lib.record_visit(&format!("https://a.com/{i}"), "");
        }
        assert_eq!(lib.history().len(), MAX_HISTORY);
        assert_eq!(
            lib.history()[0].url,
            format!("https://a.com/{}", MAX_HISTORY + 9)
        );
    }

    #[test]
    fn bookmarks_toggle() {
        let mut lib = Library::in_memory();
        assert!(lib.toggle_bookmark("https://a.com/", "A"));
        assert!(lib.toggle_bookmark("https://b.com/", ""));
        assert_eq!(
            lib.bookmarks()[0].title,
            "https://b.com/",
            "no title: the URL"
        );
        assert!(lib.is_bookmarked("https://a.com/"));
        assert!(!lib.toggle_bookmark("https://a.com/", "A"));
        assert!(!lib.is_bookmarked("https://a.com/"));
    }

    #[test]
    fn removing_and_clearing() {
        let mut lib = Library::in_memory();
        lib.record_visit("https://a.com/", "");
        lib.record_visit("https://b.com/", "");
        lib.remove_history("https://a.com/");
        assert_eq!(lib.history().len(), 1);
        lib.clear_history();
        assert!(lib.history().is_empty());
    }

    #[test]
    fn files_round_trip() {
        let dir = std::env::temp_dir().join(format!("rustsearch-library-{}", std::process::id()));
        let mut lib = Library::in_memory();
        lib.dir = Some(dir.clone());
        lib.record_visit("https://a.com/", "A");
        lib.toggle_bookmark("https://b.com/", "B");

        let history: Vec<HistoryEntry> = read_json(dir.join("history.json")).unwrap();
        let bookmarks: Vec<Bookmark> = read_json(dir.join("bookmarks.json")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(history, lib.history());
        assert_eq!(bookmarks, lib.bookmarks());
    }
}
