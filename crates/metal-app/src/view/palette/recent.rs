//! The recent items of the palette, kept per project in `.metal/ui.toml`: the last twelve things the
//! user opened (an agent, a note, an artifact, a workflow run, a tool server), newest first, one
//! entry per kind and key. The palette shows the first eight that still exist.

use serde::{Deserialize, Serialize};

/// How many are kept, and how many the palette shows.
pub const KEEP: usize = 12;
pub const SHOWN: usize = 8;

/// The kinds of thing that are recorded.
pub const AGENT: &str = "agent";
pub const NOTE: &str = "note";
pub const ARTIFACT: &str = "artifact";
pub const RUN: &str = "run";
pub const SERVER: &str = "server";

/// One thing the user opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentItem {
    pub kind: String,
    pub key: String,
    pub title: String,
    /// Epoch seconds of the last time it was opened.
    pub at: i64,
}

/// The key of a note: its scope, role and path.
pub fn note_key(scope: metal_protocol::NoteScope, role: Option<&str>, path: &str) -> String {
    match (scope, role) {
        (metal_protocol::NoteScope::Role, Some(role)) => format!("role:{role}:{path}"),
        (metal_protocol::NoteScope::Role, None) => format!("role::{path}"),
        (metal_protocol::NoteScope::Shared, _) => format!("shared:{path}"),
    }
}

/// Puts the item in front: an entry with the same kind and key moves up and takes the new title
/// and time, and the list is cut to [`KEEP`]. An empty key is not recorded.
pub fn touch(list: &mut Vec<RecentItem>, kind: &str, key: &str, title: &str, at: i64) {
    if key.is_empty() {
        return;
    }
    list.retain(|r| !(r.kind == kind && r.key == key));
    list.insert(0, RecentItem { kind: kind.into(), key: key.into(), title: title.into(), at });
    list.truncate(KEEP);
}

/// The items to show: newest first, those for which `exists` says no longer exist left out, at
/// most [`SHOWN`].
pub fn shown<'a>(list: &'a [RecentItem], exists: impl Fn(&RecentItem) -> bool) -> Vec<&'a RecentItem> {
    list.iter().filter(|r| exists(r)).take(SHOWN).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn newest_first_one_entry_per_kind_and_key() {
        let mut list = Vec::new();
        touch(&mut list, AGENT, "a1", "Developer #1", 10);
        touch(&mut list, NOTE, "shared:x.md", "x.md", 20);
        touch(&mut list, AGENT, "a1", "Developer #1 (renamed)", 30);
        assert_eq!(list.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["a1", "shared:x.md"]);
        assert_eq!((list[0].title.as_str(), list[0].at), ("Developer #1 (renamed)", 30));
        // The same key under another kind is another item.
        touch(&mut list, ARTIFACT, "a1", "a1", 40);
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn the_list_is_capped_at_twelve() {
        let mut list = Vec::new();
        for n in 0..20 {
            touch(&mut list, AGENT, &format!("a{n}"), "x", n);
        }
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].key, "a19");
        assert_eq!(list[KEEP - 1].key, "a8");
    }

    #[test]
    fn an_empty_key_is_not_recorded() {
        let mut list = Vec::new();
        touch(&mut list, AGENT, "", "x", 1);
        assert!(list.is_empty());
    }

    #[test]
    fn items_that_are_gone_are_dropped_and_eight_are_shown() {
        let mut list = Vec::new();
        for n in 0..12 {
            touch(&mut list, RUN, &format!("w{n}"), "x", n);
        }
        let all = shown(&list, |_| true);
        assert_eq!(all.len(), SHOWN);
        assert_eq!(all[0].key, "w11");
        // w10 and w9 no longer exist: the next ones move up, order kept.
        let some = shown(&list, |r| r.key != "w10" && r.key != "w9");
        assert_eq!(some.iter().map(|r| r.key.as_str()).take(3).collect::<Vec<_>>(), ["w11", "w8", "w7"]);
        assert_eq!(some.len(), SHOWN);
    }

    #[test]
    fn note_keys_tell_shared_and_role_notes_apart() {
        use metal_protocol::NoteScope::{Role, Shared};
        assert_eq!(note_key(Shared, None, "a.md"), "shared:a.md");
        assert_eq!(note_key(Role, Some("tester"), "a.md"), "role:tester:a.md");
        assert_ne!(note_key(Shared, None, "a.md"), note_key(Role, Some("tester"), "a.md"));
    }
}
