//! The list of tabs in one window, and which one is showing.

use serde::Serialize;

pub type TabId = u64;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tab {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub loading: bool,
}

/// What the sidebar needs to draw the tab list.
#[derive(Debug, Serialize)]
pub struct Snapshot<'a> {
    pub tabs: &'a [Tab],
    pub active: Option<TabId>,
}

#[derive(Debug, Default)]
pub struct TabStrip {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: TabId,
}

impl TabStrip {
    /// Adds a tab at the end. The first tab always becomes active.
    pub fn open(&mut self, url: &str, activate: bool) -> TabId {
        self.next_id += 1;
        let id = self.next_id;
        self.tabs.push(Tab {
            id,
            title: url.to_string(),
            url: url.to_string(),
            loading: true,
        });
        if activate || self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    /// Removes a tab. If it was showing, the tab below it takes over,
    /// or the one above when it was last.
    pub fn close(&mut self, id: TabId) -> Option<Tab> {
        let index = self.tabs.iter().position(|tab| tab.id == id)?;
        let tab = self.tabs.remove(index);
        if self.active == Some(id) {
            let next = index.min(self.tabs.len().saturating_sub(1));
            self.active = self.tabs.get(next).map(|tab| tab.id);
        }
        Some(tab)
    }

    pub fn activate(&mut self, id: TabId) -> bool {
        let exists = self.tabs.iter().any(|tab| tab.id == id);
        if exists {
            self.active = Some(id);
        }
        exists
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            tabs: &self.tabs,
            active: self.active,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_with(n: usize) -> (TabStrip, Vec<TabId>) {
        let mut strip = TabStrip::default();
        let ids = (0..n).map(|i| strip.open(&format!("https://{i}.test"), true)).collect();
        (strip, ids)
    }

    #[test]
    fn first_tab_is_active_even_in_background() {
        let mut strip = TabStrip::default();
        let id = strip.open("https://a.test", false);
        assert_eq!(strip.active(), Some(id));
        let second = strip.open("https://b.test", false);
        assert_eq!(strip.active(), Some(id));
        assert_ne!(second, id);
    }

    #[test]
    fn closing_active_tab_moves_to_the_one_below() {
        let (mut strip, ids) = strip_with(3);
        strip.activate(ids[1]);
        strip.close(ids[1]);
        assert_eq!(strip.active(), Some(ids[2]));
    }

    #[test]
    fn closing_last_active_tab_moves_up() {
        let (mut strip, ids) = strip_with(3);
        strip.close(ids[2]);
        assert_eq!(strip.active(), Some(ids[1]));
    }

    #[test]
    fn closing_background_tab_keeps_active() {
        let (mut strip, ids) = strip_with(3);
        strip.close(ids[0]);
        assert_eq!(strip.active(), Some(ids[2]));
    }

    #[test]
    fn closing_only_tab_leaves_none_active() {
        let (mut strip, ids) = strip_with(1);
        assert!(strip.close(ids[0]).is_some());
        assert_eq!(strip.active(), None);
        assert!(strip.close(ids[0]).is_none());
    }

    #[test]
    fn activating_unknown_tab_does_nothing() {
        let (mut strip, ids) = strip_with(2);
        assert!(!strip.activate(999));
        assert_eq!(strip.active(), Some(ids[1]));
    }
}
