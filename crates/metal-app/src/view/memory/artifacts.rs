//! The Artifacts part of Notes & artifacts (screens.md 3.16): the files agents hand to each other by
//! name, one of them read in full (a diff as a diff, markdown as markdown), copied or removed.
//! The pure parts come first.

use super::*;
use crate::ui::components::card;
use crate::ui::data::parse_unified;
use crate::ui::forms::{CheckState, Checkbox};
use super::cleanup::{EMPTY_TRASH_BODY, EMPTY_TRASH_TITLE};
use proto::{CleanupMode, CleanupTarget, ItemRef, TrashItem, TrashKind};

/// The most lines of the diff view before it folds the unchanged ones.
const DIFF_FOLD: usize = 6;

// ---- pure logic ---------------------------------------------------------------

/// The line under the list, and the second line of the empty state.
pub const ARTIFACTS_HINT: &str = "Agents pass artifacts by name. The content is not pasted into messages, so a reader's context only grows when it opens one.";

/// The note over a body that was cut.
pub const ARTIFACT_TRUNCATED: &str = "Showing the first part only. Long artifacts are cut here to keep the app responsive.";

/// The small tag of a list row and of the detail: the word and the colour of the kind.
pub fn artifact_tag(kind: ArtifactKind) -> (&'static str, TagKind) {
    match kind {
        ArtifactKind::Plan => ("plan", TagKind::Info),
        ArtifactKind::Report => ("report", TagKind::Neutral),
        ArtifactKind::Diff => ("diff", TagKind::Success),
        ArtifactKind::Other => ("other", TagKind::Neutral),
    }
}

/// The artifacts by name, ascending (plain string order), so the list does not move when one changes.
pub fn artifacts_sorted(artifacts: &[Artifact]) -> Vec<&Artifact> {
    let mut list: Vec<&Artifact> = artifacts.iter().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The second line of a list row: "<newest writer> \u{b7} <time> \u{b7} <size>", or a file somebody
/// added by hand.
pub fn artifact_meta(artifact: &Artifact, now: i64) -> String {
    let size = artifact_size(artifact.size);
    match newest_access(&artifact.writers) {
        Some(writer) => format!("{} \u{b7} {} \u{b7} {size}", writer.name, time_label(&writer.time, now)),
        None => format!("Added outside Metal \u{b7} {} \u{b7} {size}", time_label(&artifact.updated_at, now)),
    }
}

/// Whether the artifact passes the filter of the header: its name or the name of one who wrote it.
pub fn artifact_matches(artifact: &Artifact, filter: &str) -> bool {
    let mut fields: Vec<&str> = vec![artifact.name.as_str()];
    fields.extend(artifact.writers.iter().map(|w| w.name.as_str()));
    matches_filter(&fields, filter)
}

/// Whether the body is shown as markdown: the name ends in `.md`.
pub fn is_markdown(name: &str) -> bool {
    name.len() >= 3 && name.is_char_boundary(name.len() - 3) && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

/// Whether the body is shown as a diff: a diff by kind, or a name that says so.
pub fn is_diff(artifact: &Artifact) -> bool {
    let name = artifact.name.to_ascii_lowercase();
    artifact.kind == ArtifactKind::Diff || name.ends_with(".diff") || name.ends_with(".patch")
}

/// Whether the body of `artifact` must be asked for. `have` is the name and the `updatedAt` the
/// body on screen (or on its way) was asked for. Only a new name or a new `updatedAt` asks again:
/// the readers changing, which the user's own read causes, must not.
pub fn needs_read(have: Option<(&str, &str)>, artifact: &Artifact) -> bool {
    have != Some((artifact.name.as_str(), artifact.updated_at.as_str()))
}

/// The chosen artifact while it is still in the list; the selection is cleared when it is gone.
pub fn kept_selection(chosen: Option<&str>, artifacts: &[Artifact]) -> Option<String> {
    chosen.filter(|name| artifacts.iter().any(|a| a.name == *name)).map(str::to_string)
}

/// "1,212": a count with a comma between the thousands.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1,212 lines" of a body that came whole; nothing for one that was cut.
pub fn lines_text(text: &str, truncated: bool) -> Option<String> {
    (!truncated).then(|| {
        let n = text.lines().count();
        format!("{} {}", thousands(n), if n == 1 { "line" } else { "lines" })
    })
}

/// The size of all artifacts together, as in a list row.
pub fn artifacts_total(artifacts: &[Artifact]) -> String {
    let n = artifacts.len();
    format!("{n} {} \u{b7} {}", if n == 1 { "artifact" } else { "artifacts" }, artifact_size(artifacts.iter().map(|a| a.size).sum()))
}

/// The trash toggle of the header: "Trash (3)"; hidden when it is empty and not shown.
pub fn trash_toggle_label(count: usize, shown: bool) -> Option<String> {
    (count > 0 || shown).then(|| format!("Trash ({count})"))
}

/// "3 selected" over the list.
pub fn selected_label(count: usize) -> String {
    format!("{count} selected")
}

/// The trashed artifacts, newest first as the sidecar lists them.
pub fn trashed_artifacts(trash: &[TrashItem]) -> Vec<&TrashItem> {
    trash.iter().filter(|t| t.kind == TrashKind::Artifact).collect()
}

/// The second line of a trash row: "3.1 KB \u{b7} 4 Dec 17:12 \u{b7} Cleanup \u{b7} <reason>".
pub fn trash_meta(item: &TrashItem, now: i64) -> String {
    let mut parts = vec![artifact_size(item.size), time_label(&item.deleted_at, now), format!("by {}", item.by)];
    if !item.reason.trim().is_empty() {
        parts.push(item.reason.trim().to_string());
    }
    parts.join(" \u{b7} ")
}

/// The requests that move the ticked artifacts to the trash.
pub fn selected_refs(names: &[String]) -> Vec<ItemRef> {
    names.iter().map(|n| cleanup::artifact_ref(n)).collect()
}

/// The label of the pin button of the detail.
pub fn pin_label(pinned: bool) -> &'static str {
    if pinned { "Unpin" } else { "Pin" }
}

pub fn remove_artifact_title(name: &str) -> String {
    format!("Remove {name}?")
}

/// What removing an artifact does to those who asked for it.
pub fn remove_artifact_body(readers: &[Access]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for r in readers {
        if !names.contains(&r.name.as_str()) {
            names.push(r.name.as_str());
        }
    }
    let read = match names.as_slice() {
        [] => String::new(),
        [one] => format!(" {one} has read it; what it already read stays in its context."),
        [rest @ .., last] => format!(" {} and {last} have read it; what they already read stays in their context.", rest.join(", ")),
    };
    format!("Agents that ask for it by name will get \u{201c}not found\u{201d}.{read} The artifact moves to the trash and can be restored for 30 days.")
}

// ---- state changes ----------------------------------------------------------------

impl AppView {
    pub(in crate::view) fn set_artifacts(&mut self, artifacts: Vec<Artifact>) {
        self.memory.artifacts = artifacts;
        let artifacts = &self.memory.artifacts;
        cleanup::prune(&mut self.memory.selected_artifacts, |n| artifacts.iter().any(|a| a.name == *n));
        self.memory.artifact_selected = kept_selection(self.memory.artifact_selected.as_deref(), &self.memory.artifacts);
        if self.memory.artifact_selected.is_none() {
            self.memory.artifact_body = None;
        }
        if self.memory.artifact_confirm.as_deref() != self.memory.artifact_selected.as_deref() {
            self.memory.artifact_confirm = None;
        }
        self.sync_artifact_body();
    }

    /// Makes the text on screen belong to the artifact on screen: asks for it when the artifact was
    /// picked or written again. Nothing is asked while another tab is open; picking the tab asks.
    pub(in crate::view) fn sync_artifact_body(&mut self) {
        if self.memory.tab != Tab::Artifacts {
            return;
        }
        let Some(artifact) = self.memory.artifact_selected.as_deref().and_then(|n| self.memory.artifacts.iter().find(|a| a.name == n)) else {
            return;
        };
        let have = self.memory.artifact_body.as_ref().map(|b| (b.name.as_str(), b.updated_at.as_str()));
        if !needs_read(have, artifact) {
            return;
        }
        let (name, updated_at) = (artifact.name.clone(), artifact.updated_at.clone());
        // Keep the old text while the new one loads, so the pane does not flash.
        let (text, truncated) = match self.memory.artifact_body.take().filter(|b| b.name == name) {
            Some(b) => (b.text, b.truncated),
            None => (None, false),
        };
        let error = match self.request(Command::ArtifactRead { name: name.clone() }) {
            Some(id) => {
                self.memory.pending.insert(id, Call::ReadArtifact { name: name.clone(), updated_at: updated_at.clone() });
                None
            }
            None => Some("The sidecar is not running.".to_string()),
        };
        self.memory.artifact_body = Some(ArtifactText { name, updated_at, text, truncated, error });
    }

    pub(in crate::view) fn select_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.touch_recent(crate::view::palette::recent::ARTIFACT, &name, &name);
        let failed = self.memory.artifact_body.as_ref().is_some_and(|b| b.error.is_some());
        if self.memory.artifact_selected.as_deref() == Some(name.as_str()) && !failed {
            return;
        }
        self.memory.artifact_selected = Some(name);
        (self.memory.artifact_confirm, self.memory.artifact_error) = (None, None);
        // Another artifact, or the same one after a failure: start over.
        self.memory.artifact_body = None;
        self.sync_artifact_body();
        cx.notify();
    }

    pub(in crate::view) fn ask_remove_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.artifact_error = None;
        self.memory.artifact_confirm = Some(name);
        cx.notify();
    }

    pub(in crate::view) fn cancel_remove_artifact(&mut self, cx: &mut Context<Self>) {
        self.memory.artifact_confirm = None;
        cx.notify();
    }

    pub(in crate::view) fn remove_artifact(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.artifact_error = None;
        self.memory.artifact_confirm = None;
        self.trash_items(vec![cleanup::artifact_ref(&name)], cx);
    }
}

// ---- rendering --------------------------------------------------------------------

impl AppView {
    pub(in crate::view) fn render_artifacts(&self, cx: &mut Context<Self>) -> AnyElement {
        self.declare_notes_header(cx);
        let now = resume_time::now_epoch();
        if self.memory.artifacts.is_empty() && !self.memory.show_trash && trashed_artifacts(&self.memory.trash).is_empty() {
            return centred(empty_state(
                "package",
                "No artifacts yet",
                "Agents hand files to each other by name: plans, reports, diffs. They show up here as soon as one is put, and you can read, copy or remove them.",
                None,
                cx,
            ));
        }
        let list = artifacts_sorted(&self.memory.artifacts);
        let selected = self.memory.artifact_selected.as_deref().and_then(|n| list.iter().copied().find(|a| a.name == n));
        let detail: AnyElement = match selected {
            Some(artifact) => self.render_artifact_detail(artifact, now, cx).into_any_element(),
            None => centred(empty_state("package", "Pick an artifact", "Select one in the list to read it here. Reading an artifact is recorded, like an agent reading it.", None, cx)),
        };
        let dialog = if self.memory.empty_trash_confirm {
            Some(self.render_empty_trash_dialog(cx))
        } else {
            selected.and_then(|a| self.render_artifact_dialog(a, cx))
        };
        div()
            .id("artifacts")
            .relative()
            .flex()
            .flex_1()
            .size_full()
            .child(AreaScreen::new("artifacts-area").scrolls(&self.scrolls, "artifacts").pane_scroll(&self.scrolls, "detail", format!("artifacts/detail/{}", selected.map(|a| a.name.as_str()).unwrap_or(""))).list(300., self.render_artifact_list(&list, selected, now, cx)).detail(detail))
            .children(dialog)
            .into_any_element()
    }

    pub(in crate::view) fn render_artifact_list(&self, list: &[&Artifact], selected: Option<&Artifact>, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let filter = self.filter_text(cx);
        let shown: Vec<&Artifact> = list.iter().copied().filter(|a| artifact_matches(a, &filter)).collect();
        if self.memory.show_trash {
            return self.render_artifact_trash(now, cx);
        }
        let selection = &self.memory.selected_artifacts;
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, artifact)| {
                let name = artifact.name.clone();
                let is_selected = selected.is_some_and(|s| s.name == artifact.name);
                let (word, kind) = artifact_tag(artifact.kind);
                let ticked = selection.contains(&artifact.name);
                let tick_name = artifact.name.clone();
                let check = div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(Checkbox::new(("artifact-tick", ix), if ticked { CheckState::On } else { CheckState::Off }).on_click({
                    let view = cx.entity();
                    move |_, _, cx| {
                        let name = tick_name.clone();
                        view.update(cx, |this, cx| this.toggle_artifact_selected(name, cx));
                    }
                }));
                div()
                    .id(("artifact-row", ix))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if is_selected { t.ac_line } else { clear() })
                    .bg(if is_selected { t.sel } else { clear() })
                    .cursor_pointer()
                    .when(!is_selected, |d| d.hover(move |s| s.bg(t.s2)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_artifact(name.clone(), cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(check)
                            .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(artifact.name.clone()))
                            .when(artifact.pinned, |d| d.child(small_tag("pinned", TagKind::Info, cx)))
                            .child(small_tag(word, kind, cx)),
                    )
                    .child(div().truncate().text_size(px(11.5)).text_color(t.tx2).child(artifact_meta(artifact, now)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .child(self.render_artifact_toolbar(cx))
            .children(rows)
            .when(shown.is_empty(), |d| d.child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).text_color(t.mu).child(format!("No artifact matches \u{201c}{}\u{201d}.", filter.trim()))))
            .child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).line_height(relative(1.5)).text_color(t.fa).child(ARTIFACTS_HINT))
    }

    pub(in crate::view) fn render_artifact_detail(&self, artifact: &Artifact, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let body = self.memory.artifact_body.as_ref().filter(|b| b.name == artifact.name);
        let text = body.and_then(|b| b.text.clone());
        let truncated = body.is_some_and(|b| b.text.is_some() && b.truncated);
        let (word, kind) = artifact_tag(artifact.kind);
        let name = artifact.name.clone();
        let path = std::path::PathBuf::from(&self.project).join(".metal").join("artifacts").join(&artifact.name);

        let copy_text = text.clone();
        let title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().font_family(mono.clone()).text_size(px(13.)).text_color(t.tx).child(artifact.name.clone()))
            .child(small_tag(word, kind, cx))
            .child(div().flex_1())
            .child(Btn::new("artifact-copy", "Copy").icon("copy").disabled(text.is_none()).on_click(move |_, _, cx| {
                if let Some(text) = copy_text.clone() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .child(Btn::new("artifact-pin", pin_label(artifact.pinned)).on_click({
                let item = cleanup::artifact_ref(&artifact.name);
                let pinned = artifact.pinned;
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_pin(item.clone(), !pinned, cx))
            }))
            .child(
                Btn::new("artifact-remove", "Remove\u{2026}")
                    .kind(BtnKind::Destructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_artifact(name.clone(), cx))),
            );

        // Who made it, how big it is, who read it.
        let made = {
            let line = div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.tx2);
            let size = artifact_size(artifact.size);
            let lines = text.as_deref().and_then(|text| lines_text(text, truncated));
            let tail = [Some(size), lines].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
            let line = match newest_access(&artifact.writers) {
                Some(w) => line
                    .child("Made by")
                    .child(agent_chip(self, "artifact-writer", &w.name, w.agent_id.as_deref(), cx))
                    .child(format!("at {} \u{b7} {tail}", exact_time(&w.time, now))),
                None => line.child(format!("Added outside Metal at {} \u{b7} {tail}", exact_time(&artifact.updated_at, now))),
            };
            if artifact.readers.is_empty() {
                line.child("\u{b7} not read by an agent yet")
            } else {
                let mut seen: Vec<&str> = Vec::new();
                let mut line = line.child("\u{b7} read by");
                for (ix, r) in artifact.readers.iter().enumerate() {
                    if seen.contains(&r.name.as_str()) {
                        continue;
                    }
                    seen.push(r.name.as_str());
                    line = line.child(agent_chip(self, ("artifact-reader", ix), &r.name, r.agent_id.as_deref(), cx));
                }
                line
            }
        };

        let content: AnyElement = match (body, text.as_deref()) {
            (_, Some(text)) if is_diff(artifact) && !parse_unified(text).is_empty() => {
                DiffView::new("artifact-diff", parse_unified(text)).fold(DIFF_FOLD).expanded(self.memory.diff_expanded.clone()).on_expand({
                    let view = cx.entity();
                    move |key, _, cx| {
                        view.update(cx, |this, cx| {
                            this.memory.diff_expanded.insert(key);
                            cx.notify();
                        });
                    }
                })
                .into_any_element()
            }
            (_, Some(text)) if is_markdown(&artifact.name) => card(cx)
                .text_size(px(13.))
                .line_height(relative(1.5))
                .text_color(t.tx2)
                .child(markdown(SharedString::from(format!("artifact-md-{}", artifact.name)), text.to_string()))
                .into_any_element(),
            // Plain text keeps its line breaks and its spaces.
            (_, Some(text)) => card(cx).font_family(mono).text_size(px(12.)).line_height(relative(1.6)).text_color(t.tx2).child(text.to_string()).into_any_element(),
            (Some(ArtifactText { error: Some(error), .. }), None) => Notice::new("artifact-read-error", NoticeKind::Error, error.clone()).into_any_element(),
            _ => div().text_size(px(12.)).text_color(t.mu).child("Loading\u{2026}").into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(22.))
            .py(px(16.))
            .child(title)
            .when_some(self.memory.artifact_error.clone(), |d, error| {
                d.child(Notice::new("artifact-error", NoticeKind::Error, error).on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.memory.artifact_error = None;
                    cx.notify();
                })))
            })
            .child(made)
            .child(content)
            .when(truncated, |d| {
                d.child(
                    Notice::new("artifact-truncated", NoticeKind::Info, ARTIFACT_TRUNCATED)
                        .action(Btn::new("artifact-open", "Open whole file").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(move |_, _, cx| cx.reveal_path(&path))),
                )
            })
    }

    /// The size of all artifacts, "Clean up", the trash toggle, the last notice and the selection bar.
    fn render_artifact_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let busy = self.memory.cleanup_busy;
        let trash_count = trashed_artifacts(&self.memory.trash).len();
        let selected = self.memory.selected_artifacts.clone();
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .child(div().flex_1().text_size(px(11.5)).text_color(t.tx2).child(artifacts_total(&self.memory.artifacts)))
            .child(
                Btn::new("artifact-cleanup", "Clean up")
                    .kind(BtnKind::Ghost)
                    .size(BtnSize::Small)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_cleanup(CleanupTarget::Artifacts, None, CleanupMode::Clean, None, cx))),
            )
            .children(trash_toggle_label(trash_count, self.memory.show_trash).map(|label| {
                Btn::new("artifact-trash-toggle", label).kind(BtnKind::Ghost).size(BtnSize::Small).icon("trash-2").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_show_trash(cx)))
            }));
        let selection = (!selected.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(t.sel)
                .child(div().flex_1().text_size(px(11.5)).text_color(t.tx).child(selected_label(selected.len())))
                .child(Btn::new("artifact-sel-delete", "Delete").kind(BtnKind::Destructive).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let refs = selected_refs(&this.memory.selected_artifacts);
                    this.trash_items(refs, cx);
                })))
                .child(Btn::new("artifact-sel-clear", "Clear").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_selection(cx))))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pb(px(6.))
            .child(bar)
            .children(self.render_cleanup_notice(cx).map(|line| line.px(px(6.))))
            .children(selection)
    }

    /// The list pane while the trash is shown: the trashed artifacts with a Restore each.
    fn render_artifact_trash(&self, now: i64, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let items = trashed_artifacts(&self.memory.trash);
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let id = item.id.clone();
                div()
                    .id(("artifact-trash-row", ix))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(item.path.clone()))
                            .child(Btn::new(("artifact-restore", ix), "Restore").size(BtnSize::Small).icon("undo-2").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.restore_trash(vec![id.clone()], cx)))),
                    )
                    .child(div().text_size(px(11.5)).text_color(t.tx2).child(trash_meta(item, now)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .pb(px(6.))
                    .child(Btn::new("artifact-trash-back", "Back to artifacts").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_show_trash(cx))))
                    .child(div().flex_1())
                    .child(Btn::new("artifact-trash-empty", "Empty trash\u{2026}").kind(BtnKind::Destructive).size(BtnSize::Small).disabled(self.memory.trash.is_empty()).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_empty_trash(cx)))),
            )
            .children(self.render_cleanup_notice(cx).map(|line| line.px(px(6.)).pb(px(6.))))
            .children(rows)
            .when(items.is_empty(), |d| d.child(div().px(px(6.)).py(px(8.)).text_size(px(11.5)).text_color(t.mu).child("The trash has no artifacts.")))
    }

    fn render_empty_trash_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let dialog = confirmation(
            ConfirmTone::Destructive,
            EMPTY_TRASH_TITLE,
            EMPTY_TRASH_BODY,
            vec![
                Btn::new("artifact-trash-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_empty_trash(cx))).into_any_element(),
                Btn::new("artifact-trash-yes", "Empty trash")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.memory.empty_trash_confirm = false;
                        this.empty_trash(cx);
                    }))
                    .into_any_element(),
            ],
            cx,
        );
        modal("artifact-trash-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_empty_trash(cx)), cx).into_any_element()
    }

    /// "Remove dev-2-store.diff?" with what it does to the readers (screens.md 3.16).
    pub(in crate::view) fn render_artifact_dialog(&self, artifact: &Artifact, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.memory.artifact_confirm.as_deref() != Some(artifact.name.as_str()) {
            return None;
        }
        let name = artifact.name.clone();
        let dialog = confirmation(
            ConfirmTone::Destructive,
            remove_artifact_title(&artifact.name),
            remove_artifact_body(&artifact.readers),
            vec![
                Btn::new("artifact-remove-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_artifact(cx))).into_any_element(),
                Btn::new("artifact-remove-yes", "Remove artifact")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_artifact(name.clone(), cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("artifact-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_artifact(cx)), cx).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{access, artifact, now};
    use super::super::{TagKind, time_label};
    use super::{
        ARTIFACTS_HINT, EMPTY_TRASH_BODY, artifacts_total, pin_label, selected_label, selected_refs, trash_meta, trash_toggle_label, trashed_artifacts, artifact_matches, artifact_meta, artifact_tag, artifacts_sorted, is_diff, is_markdown, kept_selection, lines_text, needs_read, remove_artifact_body,
        remove_artifact_title, thousands,
    };
    use core::prelude::v1::test;
    use metal_protocol::ArtifactKind;

    #[test]
    fn artifact_rows_tag_the_kind_and_name_the_newest_writer() {
        assert_eq!(artifact_tag(ArtifactKind::Plan), ("plan", TagKind::Info));
        assert_eq!(artifact_tag(ArtifactKind::Report), ("report", TagKind::Neutral));
        assert_eq!(artifact_tag(ArtifactKind::Diff), ("diff", TagKind::Success));
        assert_eq!(artifact_tag(ArtifactKind::Other), ("other", TagKind::Neutral));
        let mut a = artifact("plan.md", ArtifactKind::Plan, "2026-12-07T14:11:00.000+01:00");
        a.size = 3174;
        assert_eq!(artifact_meta(&a, now()), "Added outside Metal \u{b7} 14:11 \u{b7} 3.1 KB");
        a.writers = vec![access("Planner #1", "2026-12-07T14:01:00.000+01:00"), access("Planner #2", "2026-12-07T14:11:00.000+01:00")];
        assert_eq!(artifact_meta(&a, now()), "Planner #2 \u{b7} 14:11 \u{b7} 3.1 KB");
        assert_eq!(time_label("2026-12-04T17:12:00.000+01:00", now()), "4 Dec 17:12");
    }

    #[test]
    fn artifacts_list_by_name_whatever_their_change_time() {
        let list = [
            artifact("b", ArtifactKind::Other, "2026-12-07T14:20:00.000+01:00"),
            artifact("a", ArtifactKind::Other, "2026-12-06T10:00:00.000+01:00"),
            artifact("B", ArtifactKind::Other, "2026-12-05T10:00:00.000+01:00"),
        ];
        let names: Vec<&str> = artifacts_sorted(&list).iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["B", "a", "b"]);
    }

    #[test]
    fn the_filter_looks_at_the_name_and_at_who_made_it() {
        let mut a = artifact("dev-2-store.diff", ArtifactKind::Diff, "");
        a.writers = vec![access("Developer #2", "")];
        assert!(artifact_matches(&a, ""));
        assert!(artifact_matches(&a, "store"));
        assert!(artifact_matches(&a, "developer"));
        assert!(!artifact_matches(&a, "plan"));
    }

    #[test]
    fn only_names_ending_in_md_are_markdown_and_diffs_are_found_by_kind_or_name() {
        assert!(is_markdown("plan-v2.md"));
        assert!(is_markdown("reports/auth-map.MD"));
        assert!(!is_markdown("dev-1.diff"));
        assert!(!is_markdown("notes.md.txt"));
        assert!(!is_markdown("md"));
        assert!(!is_markdown("\u{e9}.m"));
        assert!(is_diff(&artifact("x", ArtifactKind::Diff, "")));
        assert!(is_diff(&artifact("dev-1.PATCH", ArtifactKind::Other, "")));
        assert!(!is_diff(&artifact("plan.md", ArtifactKind::Plan, "")));
    }

    #[test]
    fn a_body_is_read_again_only_for_a_new_artifact_or_a_new_updated_at() {
        let mut a = artifact("plan.md", ArtifactKind::Plan, "2026-12-07T14:01:00.000+01:00");
        // Nothing on screen yet, or another artifact.
        assert!(needs_read(None, &a));
        assert!(needs_read(Some(("other.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // The same version.
        assert!(!needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // The user's own read adds a reader and makes `artifacts.updated` follow: no new request.
        a.readers = vec![access("You", "2026-12-07T14:05:00.000+01:00")];
        assert!(!needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
        // Written again.
        a.updated_at = "2026-12-07T14:30:00.000+01:00".into();
        assert!(needs_read(Some(("plan.md", "2026-12-07T14:01:00.000+01:00")), &a));
    }

    #[test]
    fn the_selection_goes_when_the_artifact_leaves_the_list() {
        let list = [artifact("a.md", ArtifactKind::Plan, ""), artifact("reports/b.md", ArtifactKind::Report, "")];
        assert_eq!(kept_selection(Some("reports/b.md"), &list).as_deref(), Some("reports/b.md"));
        assert_eq!(kept_selection(Some("gone.md"), &list), None);
        assert_eq!(kept_selection(None, &list), None);
        assert_eq!(kept_selection(Some("a.md"), &[]), None);
    }

    #[test]
    fn counts_get_commas_and_a_cut_body_has_no_line_count() {
        assert_eq!([0, 7, 999, 1000, 1212, 1_234_567].map(thousands), ["0", "7", "999", "1,000", "1,212", "1,234,567"]);
        assert_eq!(lines_text("a\nb\nc\n", false).as_deref(), Some("3 lines"));
        assert_eq!(lines_text("a", false).as_deref(), Some("1 line"));
        assert_eq!(lines_text("a\nb", true), None);
    }

    #[test]
    fn removing_names_the_file_and_what_the_readers_keep() {
        assert_eq!(remove_artifact_title("dev-2-store.diff"), "Remove dev-2-store.diff?");
        assert_eq!(
            remove_artifact_body(&[]),
            "Agents that ask for it by name will get \u{201c}not found\u{201d}. The artifact moves to the trash and can be restored for 30 days."
        );
        let one = [access("Leader #1", ""), access("Leader #1", "")];
        assert!(remove_artifact_body(&one).contains(" Leader #1 has read it; what it already read stays in its context."));
        let two = [access("Leader #1", ""), access("Reviewer #1", "")];
        assert!(remove_artifact_body(&two).contains(" Leader #1 and Reviewer #1 have read it; what they already read stays in their context."));
        let three = [access("A", ""), access("B", ""), access("C", "")];
        assert!(remove_artifact_body(&three).contains(" A, B and C have read it;"));
    }

    #[test]
    fn trash_and_selection_text() {
        let mut a = artifact("a", ArtifactKind::Other, "");
        a.size = 1024;
        assert_eq!(artifacts_total(&[a.clone()]), "1 artifact \u{b7} 1.0 KB");
        assert_eq!(artifacts_total(&[a.clone(), a]), "2 artifacts \u{b7} 2.0 KB");
        assert_eq!(trash_toggle_label(0, false), None);
        assert_eq!(trash_toggle_label(0, true).as_deref(), Some("Trash (0)"));
        assert_eq!(trash_toggle_label(3, false).as_deref(), Some("Trash (3)"));
        assert_eq!(selected_label(2), "2 selected");
        assert_eq!(pin_label(true), "Unpin");
        assert_eq!(pin_label(false), "Pin");
        let refs = selected_refs(&["a.md".to_string()]);
        assert_eq!(refs[0].path, "a.md");
        assert!(trashed_artifacts(&[]).is_empty());
        assert!(EMPTY_TRASH_BODY.contains("permanently deletes everything in the trash, notes and artifacts"));
        let item = metal_protocol::TrashItem {
            id: "t1".into(),
            kind: metal_protocol::TrashKind::Artifact,
            scope: None,
            role: None,
            path: "a.md".into(),
            size: 3174,
            deleted_at: "2026-12-07T14:11:00.000+01:00".into(),
            by: "Cleanup".into(),
            reason: "stale".into(),
            cleanup_id: None,
        };
        assert_eq!(trash_meta(&item, now()), "3.1 KB \u{b7} 14:11 \u{b7} by Cleanup \u{b7} stale");
        assert_eq!(trashed_artifacts(&[item]).len(), 1);
    }

    #[test]
    fn the_artifact_hint_says_content_is_not_pasted_into_messages() {
        assert!(ARTIFACTS_HINT.starts_with("Agents pass artifacts by name."));
        assert!(ARTIFACTS_HINT.contains("only grows when it opens one"));
    }
}
