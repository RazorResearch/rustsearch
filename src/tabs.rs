//! The list of open tabs and which one is active.
//!
//! Generic over the view type so the bookkeeping can be tested without real webviews.

use serde::Serialize;

pub type TabId = u32;

pub struct Tab<V> {
    pub id: TabId,
    pub view: V,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Requests blocked by the shields on the current page.
    pub blocked: u32,
}

/// What the toolbar needs to draw one tab.
#[derive(Serialize)]
pub struct TabInfo<'a> {
    pub id: TabId,
    pub url: &'a str,
    pub title: &'a str,
    pub loading: bool,
    pub blocked: u32,
}

pub struct Tabs<V> {
    items: Vec<Tab<V>>,
    active: usize,
    next_id: TabId,
}

impl<V> Tabs<V> {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            active: 0,
            next_id: 1,
        }
    }

    /// Id the next added tab will get (lets callers wire callbacks before adding it).
    pub fn next_id(&self) -> TabId {
        self.next_id
    }

    /// Adds a tab right after the active one and makes it active.
    pub fn add(&mut self, view: V, url: &str) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let index = if self.items.is_empty() {
            0
        } else {
            self.active + 1
        };
        self.items.insert(
            index,
            Tab {
                id,
                view,
                url: url.to_owned(),
                title: String::new(),
                loading: true,
                blocked: 0,
            },
        );
        self.active = index;
        id
    }

    /// Removes a tab. When it was the active one, its right neighbour (or else its left
    /// one) becomes active, like in most browsers.
    pub fn remove(&mut self, id: TabId) -> Option<Tab<V>> {
        let index = self.index_of(id)?;
        let tab = self.items.remove(index);
        if index < self.active || (index == self.active && self.active >= self.items.len()) {
            self.active = self.active.saturating_sub(1);
        }
        Some(tab)
    }

    pub fn select(&mut self, id: TabId) -> bool {
        match self.index_of(id) {
            Some(index) => {
                self.active = index;
                true
            }
            None => false,
        }
    }

    /// Moves a tab to `index` (clamped to the end). The active tab stays the same.
    pub fn move_to(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let active = self.active_id();
        let tab = self.items.remove(from);
        let to = index.min(self.items.len());
        self.items.insert(to, tab);
        if let Some(index) = active.and_then(|id| self.index_of(id)) {
            self.active = index;
        }
        true
    }

    /// Moves the selection by `step` tabs, wrapping around.
    pub fn cycle(&mut self, step: isize) {
        let len = self.items.len() as isize;
        if len > 0 {
            self.active = (self.active as isize + step).rem_euclid(len) as usize;
        }
    }

    pub fn active(&self) -> Option<&Tab<V>> {
        self.items.get(self.active)
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active().map(|tab| tab.id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab<V>> {
        self.items.iter_mut().find(|tab| tab.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab<V>> {
        self.items.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn info(&self) -> Vec<TabInfo<'_>> {
        self.items
            .iter()
            .map(|tab| TabInfo {
                id: tab.id,
                url: &tab.url,
                title: &tab.title,
                loading: tab.loading,
                blocked: tab.blocked,
            })
            .collect()
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.items.iter().position(|tab| tab.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(n: usize) -> Tabs<()> {
        let mut tabs = Tabs::new();
        for _ in 0..n {
            tabs.add((), "about:blank");
        }
        tabs
    }

    fn order(tabs: &Tabs<()>) -> Vec<TabId> {
        tabs.iter().map(|t| t.id).collect()
    }

    #[test]
    fn new_tab_opens_after_active_and_is_selected() {
        let mut t = tabs(3); // [1, 2, 3], active 3
        t.select(1);
        let id = t.add((), "about:blank");
        assert_eq!(order(&t), vec![1, 4, 2, 3]);
        assert_eq!(t.active_id(), Some(id));
    }

    #[test]
    fn closing_active_selects_right_then_left_neighbour() {
        let mut t = tabs(3);
        t.select(2);
        t.remove(2);
        assert_eq!(t.active_id(), Some(3));
        t.remove(3);
        assert_eq!(t.active_id(), Some(1));
        t.remove(1);
        assert!(t.is_empty());
        assert_eq!(t.active_id(), None);
    }

    #[test]
    fn closing_inactive_tab_keeps_selection() {
        let mut t = tabs(3);
        t.select(3);
        t.remove(1);
        assert_eq!(t.active_id(), Some(3));
        t.remove(2);
        assert_eq!(t.active_id(), Some(3));
    }

    #[test]
    fn cycle_wraps_around() {
        let mut t = tabs(3);
        t.select(3);
        t.cycle(1);
        assert_eq!(t.active_id(), Some(1));
        t.cycle(-1);
        assert_eq!(t.active_id(), Some(3));
    }

    #[test]
    fn move_reorders_and_keeps_active_tab() {
        let mut t = tabs(4); // [1, 2, 3, 4]
        t.select(2);
        assert!(t.move_to(1, 3));
        assert_eq!(order(&t), vec![2, 3, 4, 1]);
        assert_eq!(t.active_id(), Some(2));

        assert!(t.move_to(2, 2)); // move the active tab itself
        assert_eq!(order(&t), vec![3, 4, 2, 1]);
        assert_eq!(t.active_id(), Some(2));

        assert!(t.move_to(3, 99)); // index past the end goes last
        assert_eq!(order(&t), vec![4, 2, 1, 3]);
        assert!(!t.move_to(42, 0));
    }

    #[test]
    fn unknown_ids_are_ignored() {
        let mut t = tabs(2);
        assert!(!t.select(42));
        assert!(t.remove(42).is_none());
        assert_eq!(t.active_id(), Some(2));
    }
}
