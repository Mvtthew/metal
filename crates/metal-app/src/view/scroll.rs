//! Scroll handles that outlive their element: a `ScrollHandle` keeps its offset while the list is not drawn.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::gpui::{ScrollHandle, SharedString};

/// One shared `ScrollHandle` per key (an agent, a panel, a screen).
#[derive(Default)]
pub struct ScrollStore {
    handles: RefCell<HashMap<SharedString, ScrollHandle>>,
    /// Keys whose list was at its end when it was last left. A stored offset is in pixels, so it
    /// stops meaning "the end" once the content or the viewport changes while the list is hidden.
    at_end: RefCell<HashSet<SharedString>>,
}

impl ScrollStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The handle for the key; made on first use.
    pub fn handle(&self, key: impl Into<SharedString>) -> ScrollHandle {
        self.handle_new(key).0
    }

    /// The handle for the key, and whether this call made it.
    pub fn handle_new(&self, key: impl Into<SharedString>) -> (ScrollHandle, bool) {
        let mut handles = self.handles.borrow_mut();
        match handles.entry(key.into()) {
            std::collections::hash_map::Entry::Occupied(e) => (e.get().clone(), false),
            std::collections::hash_map::Entry::Vacant(e) => (e.insert(ScrollHandle::new()).clone(), true),
        }
    }

    /// Records, on leaving a list, whether it was at its end.
    pub fn set_at_end(&self, key: impl Into<SharedString>, at_end: bool) {
        let key = key.into();
        let mut set = self.at_end.borrow_mut();
        if at_end {
            set.insert(key);
        } else {
            set.remove(&key);
        }
    }

    /// Whether the list was at its end when it was last left.
    pub fn was_at_end(&self, key: impl Into<SharedString>) -> bool {
        self.at_end.borrow().contains(&key.into())
    }

    #[allow(dead_code)]
    pub fn clear(&self) {
        self.handles.borrow_mut().clear();
        self.at_end.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpui::{point, px};

    #[test]
    fn same_key_shares_state() {
        let store = ScrollStore::new();
        store.handle("a").set_offset(point(px(0.), px(-40.)));
        assert_eq!(f32::from(store.handle("a").offset().y), -40.);
    }

    #[test]
    fn different_keys_are_independent() {
        let store = ScrollStore::new();
        store.handle("a").set_offset(point(px(0.), px(-40.)));
        assert_eq!(f32::from(store.handle("b").offset().y), 0.);
    }

    #[test]
    fn at_end_is_kept_per_key() {
        let store = ScrollStore::new();
        assert!(!store.was_at_end("a"));
        store.set_at_end("a", true);
        assert!(store.was_at_end("a"));
        assert!(!store.was_at_end("b"));
        store.set_at_end("a", false);
        assert!(!store.was_at_end("a"));
    }

    #[test]
    fn handle_new_reports_once() {
        let store = ScrollStore::new();
        assert!(store.handle_new("a").1);
        assert!(!store.handle_new("a").1);
        store.clear();
        assert!(store.handle_new("a").1);
    }
}
