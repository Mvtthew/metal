//! Trash, pins and cleanup of the Memory screen: the state the two lists share (selection, trash,
//! the last notice), the requests to the sidecar and the pure text and selection logic, which is
//! unit tested. The views of `notes` and `artifacts` call the methods below.

use super::*;
use proto::{CleanupMode, CleanupResult, CleanupTarget, ItemRef, TrashItem, TrashKind, TrashRestored};

/// The title and the body of the question before the trash is emptied.
pub const EMPTY_TRASH_TITLE: &str = "Empty the trash?";
pub const EMPTY_TRASH_BODY: &str = "This permanently deletes everything in the trash, notes and artifacts. It cannot be undone.";

// ---- pure logic ---------------------------------------------------------------

/// The counts of a cleanup: "3 moved to trash, 1 shortened, 4.1 KB saved"; `None` when nothing changed.
pub(crate) fn cleanup_counts(mode: CleanupMode, trashed: u64, changed: u64, saved_chars: u64) -> Option<String> {
    let mut parts = Vec::new();
    if mode == CleanupMode::Optimize && changed > 0 {
        parts.push(format!("{changed} rewritten"));
    }
    if trashed > 0 {
        parts.push(format!("{trashed} moved to trash"));
    }
    if mode == CleanupMode::Clean && changed > 0 {
        parts.push(format!("{changed} shortened"));
    }
    if saved_chars > 0 {
        parts.push(format!("{} saved", artifact_size(saved_chars)));
    }
    if parts.is_empty() { None } else { Some(parts.join(", ")) }
}

/// The line after a cleanup: "Cleaned up: 3 moved to trash, 1 shortened, 4.1 KB saved" or
/// "Optimized: 2 rewritten, 3 moved to trash, 3.4 KB saved".
pub fn cleanup_notice(result: &CleanupResult, mode: CleanupMode) -> String {
    match (cleanup_counts(mode, result.trashed, result.changed, result.saved_chars), mode) {
        (Some(counts), CleanupMode::Clean) => format!("Cleaned up: {counts}"),
        (Some(counts), CleanupMode::Optimize) => format!("Optimized: {counts}"),
        (None, CleanupMode::Clean) => "Nothing to clean up".into(),
        (None, CleanupMode::Optimize) => "Nothing to optimize".into(),
    }
}

/// The line after a cleanup that the sidecar started by itself.
pub fn auto_cleanup_notice(mode: CleanupMode, trashed: u64, changed: u64, saved_chars: u64) -> Option<String> {
    cleanup_counts(mode, trashed, changed, saved_chars).map(|counts| format!("Automatic cleanup: {counts}"))
}

/// The line after a restore that failed for some items; `None` when all came back.
pub fn restore_notice(restored: &TrashRestored) -> Option<String> {
    let first = restored.failed.first()?;
    let count = restored.failed.len();
    let what = if count == 1 { "1 item".to_string() } else { format!("{count} items") };
    Some(format!("Could not restore {what}: {}", first.error))
}

/// Adds `item` to the selection or takes it out when it is in.
pub fn toggle_in<T: PartialEq>(selected: &mut Vec<T>, item: T) {
    match selected.iter().position(|s| *s == item) {
        Some(ix) => {
            selected.remove(ix);
        }
        None => selected.push(item),
    }
}

/// Keeps the selected items for which `exists` holds.
pub fn prune<T>(selected: &mut Vec<T>, exists: impl Fn(&T) -> bool) {
    selected.retain(|s| exists(s));
}

// ---- helpers and requests -------------------------------------------------------

/// What the memory screen asks the sidecar about a note.
pub fn note_ref(note: &Note) -> ItemRef {
    ItemRef { kind: TrashKind::Note, scope: Some(note.scope), role: note.role.clone(), path: note.path.clone() }
}

/// What the memory screen asks the sidecar about an artifact.
pub fn artifact_ref(name: &str) -> ItemRef {
    ItemRef { kind: TrashKind::Artifact, scope: None, role: None, path: name.to_string() }
}

impl AppView {
    /// Sends `command` and remembers `call`; a missing sidecar shows as the notice.
    fn cleanup_request(&mut self, command: Command, call: Call) -> bool {
        self.memory.cleanup_notice = None;
        match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, call);
                true
            }
            None => {
                self.memory.cleanup_notice = Some("The sidecar is not running.".into());
                false
            }
        }
    }

    pub(in crate::view) fn trash_items(&mut self, items: Vec<ItemRef>, cx: &mut Context<Self>) {
        self.cleanup_request(Command::TrashPut { items }, Call::TrashPut);
        cx.notify();
    }

    pub(in crate::view) fn restore_trash(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.cleanup_request(Command::TrashRestore { ids }, Call::TrashRestore);
        cx.notify();
    }

    pub(in crate::view) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        self.cleanup_request(Command::TrashEmpty {}, Call::TrashEmpty);
        cx.notify();
    }

    pub(in crate::view) fn set_pin(&mut self, item: ItemRef, pinned: bool, cx: &mut Context<Self>) {
        self.cleanup_request(Command::PinSet { item, pinned }, Call::PinSet);
        cx.notify();
    }

    pub(in crate::view) fn run_cleanup(&mut self, target: CleanupTarget, role: Option<String>, mode: CleanupMode, items: Option<Vec<ItemRef>>, cx: &mut Context<Self>) {
        if self.memory.cleanup_busy {
            return;
        }
        self.memory.cleanup_busy = self.cleanup_request(Command::CleanupRun { target, role, mode, items }, Call::CleanupRun { mode });
        self.memory.cleanup_mode = self.memory.cleanup_busy.then_some(mode);
        cx.notify();
    }

    /// Undoes the last cleanup, when there is one to undo.
    pub(in crate::view) fn undo_cleanup(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.memory.last_cleanup.clone() {
            self.cleanup_request(Command::CleanupUndo { id }, Call::CleanupUndo);
            cx.notify();
        }
    }

    /// A cleanup the sidecar ran by itself: its line and the id to undo it by.
    pub(in crate::view) fn set_auto_cleanup(&mut self, id: String, mode: CleanupMode, trashed: u64, changed: u64, saved_chars: u64) {
        if let Some(notice) = auto_cleanup_notice(mode, trashed, changed, saved_chars) {
            self.memory.cleanup_notice = Some(notice);
            self.memory.last_cleanup = Some(id);
        }
    }

    pub(in crate::view) fn cleanup_is_busy(&self) -> bool {
        self.memory.cleanup_busy
    }

    /// The notice line of a cleanup with Undo after it; `None` without a notice.
    pub(in crate::view) fn render_cleanup_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.memory.cleanup_notice.clone()?;
        let t = tokens(cx);
        let can_undo = self.memory.last_cleanup.is_some();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(11.5))
                .text_color(t.mu)
                .child(notice)
                .when(can_undo, |d| {
                    d.child(
                        Btn::new("cleanup-undo", "Undo")
                            .size(BtnSize::Small)
                            .kind(BtnKind::Ghost)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.undo_cleanup(cx))),
                    )
                }),
        )
    }

    pub(in crate::view) fn set_trash(&mut self, trash: Vec<TrashItem>) {
        self.memory.trash = trash;
    }

    pub(in crate::view) fn toggle_show_trash(&mut self, cx: &mut Context<Self>) {
        self.memory.show_trash = !self.memory.show_trash;
        cx.notify();
    }

    pub(in crate::view) fn ask_delete_note(&mut self, key: NoteKey, cx: &mut Context<Self>) {
        self.memory.note_delete_confirm = Some(key);
        cx.notify();
    }

    pub(in crate::view) fn cancel_delete_note(&mut self, cx: &mut Context<Self>) {
        self.memory.note_delete_confirm = None;
        cx.notify();
    }

    pub(in crate::view) fn ask_empty_trash(&mut self, cx: &mut Context<Self>) {
        self.memory.empty_trash_confirm = true;
        cx.notify();
    }

    pub(in crate::view) fn cancel_empty_trash(&mut self, cx: &mut Context<Self>) {
        self.memory.empty_trash_confirm = false;
        cx.notify();
    }

    pub(in crate::view) fn toggle_note_selected(&mut self, key: NoteKey, cx: &mut Context<Self>) {
        toggle_in(&mut self.memory.selected_notes, key);
        cx.notify();
    }

    pub(in crate::view) fn toggle_artifact_selected(&mut self, name: String, cx: &mut Context<Self>) {
        toggle_in(&mut self.memory.selected_artifacts, name);
        cx.notify();
    }

    pub(in crate::view) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.memory.selected_notes.clear();
        self.memory.selected_artifacts.clear();
        cx.notify();
    }

    /// The answer to one of the requests above.
    pub(super) fn finish_cleanup_call(&mut self, call: Call, response: proto::Response, error: Option<String>) {
        match call {
            Call::CleanupRun { mode } => {
                self.memory.cleanup_busy = false;
                self.memory.cleanup_mode = None;
                self.memory.cleanup_notice = Some(match error {
                    Some(error) => error,
                    None => match serde_json::from_value::<CleanupResult>(response.result) {
                        Ok(result) => {
                            self.memory.last_cleanup = result.id.clone();
                            cleanup_notice(&result, mode)
                        }
                        Err(_) => "The sidecar answered without the result of the cleanup.".into(),
                    },
                });
            }
            Call::CleanupUndo => match error {
                Some(error) => self.memory.cleanup_notice = Some(error),
                None => {
                    self.memory.last_cleanup = None;
                    self.memory.cleanup_notice = Some("Cleanup undone".into());
                }
            },
            Call::TrashRestore => {
                self.memory.cleanup_notice = match error {
                    Some(error) => Some(error),
                    None => serde_json::from_value::<TrashRestored>(response.result).ok().and_then(|r| restore_notice(&r)),
                };
            }
            Call::TrashPut => match error {
                Some(error) => self.memory.cleanup_notice = Some(error),
                None => {
                    self.memory.selected_notes.clear();
                    self.memory.selected_artifacts.clear();
                }
            },
            _ => self.memory.cleanup_notice = error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{auto_cleanup_notice, cleanup_notice, prune, restore_notice, toggle_in};
    use core::prelude::v1::test;
    use metal_protocol::{CleanupMode, CleanupResult, TrashRestoreFailure, TrashRestored};

    fn result(trashed: u64, changed: u64, saved_chars: u64) -> CleanupResult {
        CleanupResult { id: None, trashed, changed, saved_chars }
    }

    #[test]
    fn the_cleanup_notice_names_what_happened() {
        assert_eq!(cleanup_notice(&result(3, 1, 4200), CleanupMode::Clean), "Cleaned up: 3 moved to trash, 1 shortened, 4.1 KB saved");
        assert_eq!(cleanup_notice(&result(2, 0, 0), CleanupMode::Clean), "Cleaned up: 2 moved to trash");
        assert_eq!(cleanup_notice(&result(0, 0, 0), CleanupMode::Clean), "Nothing to clean up");
        assert_eq!(cleanup_notice(&result(3, 2, 3500), CleanupMode::Optimize), "Optimized: 2 rewritten, 3 moved to trash, 3.4 KB saved");
        assert_eq!(cleanup_notice(&result(0, 0, 0), CleanupMode::Optimize), "Nothing to optimize");
        assert_eq!(auto_cleanup_notice(CleanupMode::Clean, 1, 0, 0).unwrap(), "Automatic cleanup: 1 moved to trash");
        assert_eq!(auto_cleanup_notice(CleanupMode::Clean, 0, 0, 0), None);
    }

    #[test]
    fn the_restore_notice_names_the_first_error() {
        let fail = |id: &str, error: &str| TrashRestoreFailure { id: id.into(), error: error.into() };
        assert_eq!(restore_notice(&TrashRestored { restored: 2, failed: vec![] }), None);
        assert_eq!(restore_notice(&TrashRestored { restored: 0, failed: vec![fail("a", "exists")] }).unwrap(), "Could not restore 1 item: exists");
        assert_eq!(restore_notice(&TrashRestored { restored: 0, failed: vec![fail("a", "exists"), fail("b", "gone")] }).unwrap(), "Could not restore 2 items: exists");
    }

    #[test]
    fn selection_toggles_and_drops_what_is_gone() {
        let mut selected = vec!["a".to_string()];
        toggle_in(&mut selected, "b".to_string());
        assert_eq!(selected, ["a", "b"]);
        toggle_in(&mut selected, "a".to_string());
        assert_eq!(selected, ["b"]);
        prune(&mut selected, |s| s == "a");
        assert!(selected.is_empty());
    }
}
