//! The Code area (screens.md 3.17 to 3.20). Only Worktrees has data today: the branch of each
//! agent, whether it can be merged, and removing it. Changes, History and Report need git status,
//! diffs, commits and line counts from the sidecar (round 3); their tabs are here as the design
//! has them and say what will appear. The pure parts come first.

use super::*;
use crate::ui::data::{Column, DataTable};

// ---- pure logic ---------------------------------------------------------------

/// The four parts of the Code area, as the tabs of its header.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodeTab {
    Changes,
    History,
    Worktrees,
    Report,
}

impl CodeTab {
    pub const ALL: [CodeTab; 4] = [CodeTab::Changes, CodeTab::History, CodeTab::Worktrees, CodeTab::Report];

    pub fn label(self) -> &'static str {
        match self {
            Self::Changes => "Changes",
            Self::History => "History",
            Self::Worktrees => "Worktrees",
            Self::Report => "Report",
        }
    }

    /// True for the parts that have data to show today.
    pub fn is_ready(self) -> bool {
        self == Self::Worktrees
    }

    pub fn empty_icon(self) -> &'static str {
        match self {
            Self::Changes => "git-commit-horizontal",
            Self::History => "git-branch",
            Self::Worktrees => "git-branch",
            Self::Report => "chart-column",
        }
    }

    pub fn empty_title(self) -> &'static str {
        match self {
            Self::Changes => "Changes are not available yet",
            Self::History => "History is not available yet",
            Self::Worktrees => "No worktrees",
            Self::Report => "The report is not available yet",
        }
    }

    /// What will appear in the part, and what it waits for.
    pub fn empty_text(self) -> &'static str {
        match self {
            Self::Changes => "This will list the files changed in the project folder and in each agent's worktree, with stage, commit and discard. It needs git status and diffs from the sidecar, which come in a later version. Until then, Worktrees lets you merge or remove an agent's branch.",
            Self::History => "This will show the commits of each branch, the branches themselves, and push, pull and pull request. It needs git history from the sidecar, which comes in a later version. Until then, Worktrees shows each agent's branch and how far it is ahead.",
            Self::Worktrees => "A Developer gets its own branch and folder under .metal/worktrees when it starts. They appear here, with whether each can be merged or removed.",
            Self::Report => "This will show the lines added and removed per day, role, agent and run. It needs line counts per agent and branch from the sidecar, which come in a later version.",
        }
    }
}

fn commits(n: u32) -> String {
    if n == 1 { "1 commit".into() } else { format!("{n} commits") }
}

fn unmerged(n: u32) -> String {
    if n == 1 { "1 unmerged commit".into() } else { format!("{n} unmerged commits") }
}

/// The tags of the State column: who uses it, what is uncommitted, what is not merged. A clean
/// worktree without commits ahead is merged.
pub fn worktree_tags(worktree: &Worktree) -> Vec<(&'static str, TagKind)> {
    let mut tags = Vec::new();
    if worktree.state == WorktreeState::Active {
        tags.push(("In use", TagKind::Info));
    }
    if worktree.dirty {
        tags.push(("Uncommitted", TagKind::Amber));
    }
    if worktree.ahead > 0 {
        tags.push(("Not merged", TagKind::Neutral));
    }
    if tags.is_empty() {
        tags.push(("Merged", TagKind::Success));
        tags.push(("clean", TagKind::Neutral));
    }
    tags
}

/// The Changes column: the commits ahead of the base; the sidecar does not count files or lines yet.
pub fn changes_text(worktree: &Worktree) -> String {
    if worktree.ahead > 0 { format!("{} ahead", commits(worktree.ahead)) } else { "\u{2014}".into() }
}

/// Merge needs a worktree no agent works in and nothing uncommitted.
pub fn can_merge(worktree: &Worktree) -> bool {
    worktree.state != WorktreeState::Active && !worktree.dirty
}

pub fn can_remove(worktree: &Worktree) -> bool {
    worktree.state != WorktreeState::Active
}

/// Why Merge is off, as its tooltip; `None` when it is on.
pub fn merge_reason(worktree: &Worktree) -> Option<String> {
    if worktree.state == WorktreeState::Active {
        let who = worktree.agent.split(" #").next().unwrap_or(&worktree.agent);
        Some(format!("Unavailable while {who} is using it"))
    } else if worktree.dirty {
        Some("Commit or discard the uncommitted change first".into())
    } else {
        None
    }
}

/// Why Remove is off, as its tooltip; `None` when it is on.
pub fn remove_reason(worktree: &Worktree) -> Option<&'static str> {
    (worktree.state == WorktreeState::Active).then_some("Unavailable while in use")
}

/// What removing would throw away, as the question the row asks. `None` when nothing is lost, so
/// the removal needs no confirmation.
pub fn removal_warning(worktree: &Worktree) -> Option<String> {
    match (worktree.ahead, worktree.dirty) {
        (0, false) => None,
        (0, true) => Some("Remove uncommitted changes?".into()),
        (n, false) => Some(format!("Remove {}?", unmerged(n))),
        (n, true) => Some(format!("Remove {} and uncommitted changes?", unmerged(n))),
    }
}

/// The label of the Remove button: an ellipsis when it asks first.
pub fn remove_label(worktree: &Worktree) -> &'static str {
    if removal_warning(worktree).is_some() { "Remove\u{2026}" } else { "Remove" }
}

pub fn remove_title(worktree: &Worktree) -> String {
    format!("Remove worktree {}?", worktree.branch)
}

/// What the removal throws away, one line each.
pub fn lost_items(worktree: &Worktree) -> Vec<String> {
    let mut items = Vec::new();
    if worktree.dirty {
        items.push("uncommitted changes in the worktree".to_string());
    }
    if worktree.ahead > 0 {
        items.push(format!("{} not merged into {}", commits(worktree.ahead), worktree.base));
    }
    items
}

/// The folder as the dialog names it: from `.metal` on when the path has it.
pub fn short_path(path: &str) -> &str {
    path.find(".metal/").map_or(path, |at| &path[at..])
}

/// The note under the table. The base is named when all worktrees share one.
pub fn worktree_footer(worktrees: &[Worktree]) -> String {
    let base = match worktrees.first() {
        Some(first) if worktrees.iter().all(|w| w.base == first.base) => first.base.as_str(),
        _ => "its base",
    };
    format!("Each Developer works on its own branch. Merge brings the branch into {base}; a clean, merged worktree is removed by itself.")
}

// ---- state changes ----------------------------------------------------------------

impl AppView {
    pub(in crate::view) fn set_worktrees(&mut self, worktrees: Vec<Worktree>) {
        self.memory.errors.clear();
        self.memory.confirm = self.memory.confirm.take().filter(|b| worktrees.iter().any(|w| &w.branch == b && can_remove(w)));
        self.memory.worktrees = worktrees;
    }

    pub(in crate::view) fn set_code_tab(&mut self, tab: CodeTab, cx: &mut Context<Self>) {
        self.memory.code_tab = tab;
        cx.notify();
    }

    pub(in crate::view) fn worktree(&self, branch: &str) -> Option<&Worktree> {
        self.memory.worktrees.iter().find(|w| w.branch == branch)
    }

    pub(in crate::view) fn busy(&self, branch: &str) -> bool {
        self.memory.pending.values().any(|c| matches!(c, Call::Merge { branch: b } | Call::Remove { branch: b } if b == branch))
    }

    pub(in crate::view) fn merge_worktree(&mut self, branch: String, cx: &mut Context<Self>) {
        if !self.worktree(&branch).is_some_and(can_merge) || self.busy(&branch) {
            return;
        }
        self.memory.errors.remove(&branch);
        self.memory.confirm = None;
        if let Some(id) = self.request(Command::WorktreeMerge { branch: branch.clone() }) {
            self.memory.pending.insert(id, Call::Merge { branch });
        }
        cx.notify();
    }

    /// The Remove button: asks first when something would be lost.
    pub(in crate::view) fn ask_remove_worktree(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(worktree) = self.worktree(&branch).filter(|w| can_remove(w)) else { return };
        if removal_warning(worktree).is_some() {
            self.memory.errors.remove(&branch);
            self.memory.confirm = Some(branch);
            cx.notify();
        } else {
            self.remove_worktree(branch, false, cx);
        }
    }

    pub(in crate::view) fn remove_worktree(&mut self, branch: String, force: bool, cx: &mut Context<Self>) {
        if !self.worktree(&branch).is_some_and(can_remove) || self.busy(&branch) {
            return;
        }
        self.memory.errors.remove(&branch);
        self.memory.confirm = None;
        if let Some(id) = self.request(Command::WorktreeRemove { branch: branch.clone(), force }) {
            self.memory.pending.insert(id, Call::Remove { branch });
        }
        cx.notify();
    }
}

// ---- rendering --------------------------------------------------------------------

/// A tooltip around an element, for the reason a disabled button is off.
fn with_tip(id: impl Into<ElementId>, tip: Option<String>, element: impl IntoElement) -> Stateful<Div> {
    div().id(id).flex_none().when_some(tip, |d, tip| d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))).child(element)
}

impl AppView {
    /// The four tabs of the Code header. The branch chip, Pull and Push of the design need the git
    /// state of the project, which the sidecar does not report yet.
    pub(in crate::view) fn declare_code_header(&self, cx: &mut Context<Self>) {
        let view = cx.entity();
        let mut spec = HeaderSpec::new();
        for tab in CodeTab::ALL {
            let view = view.clone();
            spec = spec.tab(HeaderTab::new(("code-tab", tab as usize), tab.label(), self.memory.code_tab == tab).on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.set_code_tab(tab, cx));
            }));
        }
        declare_header(cx, spec);
    }

    pub(in crate::view) fn render_code(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        self.declare_code_header(cx);
        let tab = self.memory.code_tab;
        if !tab.is_ready() {
            let to_worktrees = Btn::new("code-to-worktrees", "Show worktrees")
                .icon("git-branch")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_code_tab(CodeTab::Worktrees, cx)));
            return centred(empty_state(tab.empty_icon(), tab.empty_title(), tab.empty_text(), Some(to_worktrees.into_any_element()), cx));
        }
        self.render_worktrees(narrow, cx)
    }

    pub(in crate::view) fn render_worktrees(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let worktrees = &self.memory.worktrees;
        if worktrees.is_empty() {
            return centred(empty_state(CodeTab::Worktrees.empty_icon(), CodeTab::Worktrees.empty_title(), CodeTab::Worktrees.empty_text(), None, cx));
        }
        let mono = mono_font(cx);
        let mut table = DataTable::new(
            "worktrees",
            vec![
                Column::new("Branch", 200.).grow(),
                Column::new("Agent", 170.),
                Column::new("Base", 70.),
                Column::new("State", 240.).grow(),
                Column::new("Changes", 150.),
                Column::new("", 190.).end(),
            ],
        )
        .row_height(52.);
        if narrow {
            table = table.fixed_first();
        }
        for (ix, w) in worktrees.iter().enumerate() {
            let busy = self.busy(&w.branch);
            let confirming = self.memory.confirm.as_deref() == Some(w.branch.as_str());
            let (merge_branch, remove_branch) = (w.branch.clone(), w.branch.clone());
            let merge_off = !can_merge(w) || busy;
            let remove_off = !can_remove(w) || busy || confirming;
            let tags = div().flex().flex_wrap().gap(px(5.)).children(worktree_tags(w).into_iter().map(|(label, kind)| small_tag(label, kind, cx)));
            let agent: AnyElement = if self.agent_status(w.agent_id.as_deref()).is_some() {
                agent_chip(self, ("worktree-agent", ix), &w.agent, w.agent_id.as_deref(), cx).into_any_element()
            } else {
                div().text_size(px(12.)).text_color(t.tx2).child(w.agent.clone()).into_any_element()
            };
            let actions = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(6.))
                .child(with_tip(
                    ("worktree-merge-tip", ix),
                    merge_reason(w),
                    Btn::new(("worktree-merge", ix), "Merge")
                        .size(BtnSize::Small)
                        .icon("git-merge")
                        .disabled(merge_off)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.merge_worktree(merge_branch.clone(), cx))),
                ))
                .child(with_tip(
                    ("worktree-remove-tip", ix),
                    remove_reason(w).map(str::to_string),
                    Btn::new(("worktree-remove", ix), remove_label(w))
                        .kind(BtnKind::Destructive)
                        .size(BtnSize::Small)
                        .disabled(remove_off)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_worktree(remove_branch.clone(), cx))),
                ));
            table = table.row(vec![
                div().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(w.branch.clone()).into_any_element(),
                agent,
                div().text_size(px(11.)).text_color(t.tx2).child(w.base.clone()).into_any_element(),
                tags.into_any_element(),
                div().text_size(px(12.)).text_color(t.tx2).child(changes_text(w)).into_any_element(),
                actions.into_any_element(),
            ]);
        }
        let errors: Vec<AnyElement> = worktrees
            .iter()
            .filter_map(|w| self.memory.errors.get(&w.branch).map(|e| (w, e)))
            .map(|(w, error)| {
                let branch = w.branch.clone();
                Notice::new(SharedString::from(format!("worktree-error-{}", w.branch)), NoticeKind::Error, error.clone())
                    .lead(format!("{}:", w.branch))
                    .on_dismiss(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.memory.errors.remove(&branch);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let dialog = self.render_worktree_dialog(cx);
        div()
            .id("worktrees-screen")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .child(
                div()
                    .id("worktrees-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(12.))
                    .px(px(18.))
                    .py(px(16.))
                    .children(errors)
                    .child(table)
                    .child(div().text_size(px(12.)).line_height(relative(1.5)).text_color(t.fa).child(worktree_footer(worktrees))),
            )
            .children(dialog)
            .into_any_element()
    }

    /// "Remove worktree agent/dev-3-docs?" with the list of what is lost (screens.md 3.19).
    pub(in crate::view) fn render_worktree_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let worktree = self.memory.confirm.as_deref().and_then(|b| self.worktree(b))?;
        let branch = worktree.branch.clone();
        let items = lost_items(worktree);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().child(format!("This deletes the folder {} and the branch.", short_path(&worktree.path))))
            .when(!items.is_empty(), |d| {
                d.child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("You will lose:")).children(items.into_iter().map(|item| {
                    div().flex().gap(px(6.)).child(div().flex_none().child("\u{2022}")).child(div().min_w_0().child(item))
                }))
            });
        let dialog = confirmation(
            ConfirmTone::Destructive,
            remove_title(worktree),
            body,
            vec![
                Btn::new("worktree-remove-no", "Cancel")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.memory.confirm = None;
                        cx.notify();
                    }))
                    .into_any_element(),
                Btn::new("worktree-remove-yes", "Remove worktree and branch")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_worktree(branch.clone(), true, cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(
            modal(
                "worktree-dialog",
                dialog,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.memory.confirm = None;
                    cx.notify();
                }),
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::worktree;
    use super::super::TagKind;
    use super::{
        CodeTab, can_merge, can_remove, changes_text, lost_items, merge_reason, remove_label, remove_reason, remove_title, removal_warning, short_path, worktree_footer,
        worktree_tags,
    };
    use core::prelude::v1::test;
    use metal_protocol::WorktreeState;

    #[test]
    fn a_worktree_row_tags_who_uses_it_what_is_uncommitted_and_what_is_not_merged() {
        let tags = |w| worktree_tags(&w).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(tags(worktree(WorktreeState::Active, 2, true)), ["In use", "Uncommitted", "Not merged"]);
        assert_eq!(tags(worktree(WorktreeState::Dirty, 0, true)), ["Uncommitted"]);
        assert_eq!(tags(worktree(WorktreeState::Unmerged, 1, false)), ["Not merged"]);
        assert_eq!(worktree_tags(&worktree(WorktreeState::Unmerged, 0, false)), [("Merged", TagKind::Success), ("clean", TagKind::Neutral)]);
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 1, false)), "1 commit ahead");
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 3, false)), "3 commits ahead");
        assert_eq!(changes_text(&worktree(WorktreeState::Dirty, 0, true)), "\u{2014}");
    }

    #[test]
    fn merge_and_remove_are_enabled_only_when_nobody_works_in_the_worktree() {
        assert!(!can_merge(&worktree(WorktreeState::Active, 1, false)));
        assert!(!can_remove(&worktree(WorktreeState::Active, 1, false)));
        assert!(!can_merge(&worktree(WorktreeState::Dirty, 0, true)));
        assert!(can_remove(&worktree(WorktreeState::Dirty, 0, true)));
        assert!(can_merge(&worktree(WorktreeState::Unmerged, 2, false)));
        assert!(can_remove(&worktree(WorktreeState::Unmerged, 2, false)));
    }

    #[test]
    fn a_disabled_button_says_why() {
        assert_eq!(merge_reason(&worktree(WorktreeState::Active, 0, false)).as_deref(), Some("Unavailable while Developer is using it"));
        assert_eq!(merge_reason(&worktree(WorktreeState::Dirty, 0, true)).as_deref(), Some("Commit or discard the uncommitted change first"));
        assert_eq!(merge_reason(&worktree(WorktreeState::Unmerged, 1, false)), None);
        assert_eq!(remove_reason(&worktree(WorktreeState::Active, 0, false)), Some("Unavailable while in use"));
        assert_eq!(remove_reason(&worktree(WorktreeState::Dirty, 0, true)), None);
    }

    #[test]
    fn removal_asks_only_when_something_would_be_lost_and_lists_it() {
        assert_eq!(removal_warning(&worktree(WorktreeState::Unmerged, 0, false)), None);
        assert_eq!(removal_warning(&worktree(WorktreeState::Dirty, 0, true)).as_deref(), Some("Remove uncommitted changes?"));
        assert_eq!(removal_warning(&worktree(WorktreeState::Unmerged, 1, false)).as_deref(), Some("Remove 1 unmerged commit?"));
        assert_eq!(removal_warning(&worktree(WorktreeState::Dirty, 3, true)).as_deref(), Some("Remove 3 unmerged commits and uncommitted changes?"));
        assert_eq!(remove_label(&worktree(WorktreeState::Unmerged, 0, false)), "Remove");
        assert_eq!(remove_label(&worktree(WorktreeState::Dirty, 0, true)), "Remove\u{2026}");
        assert_eq!(lost_items(&worktree(WorktreeState::Dirty, 2, true)), ["uncommitted changes in the worktree", "2 commits not merged into main"]);
        assert!(lost_items(&worktree(WorktreeState::Unmerged, 0, false)).is_empty());
        assert_eq!(remove_title(&worktree(WorktreeState::Dirty, 0, true)), "Remove worktree metal/run-2/developer-1?");
    }

    #[test]
    fn the_folder_is_named_from_the_metal_folder_on() {
        assert_eq!(short_path("/Users/me/harbor/.metal/worktrees/dev-3"), ".metal/worktrees/dev-3");
        assert_eq!(short_path("/p"), "/p");
    }

    #[test]
    fn the_footer_names_the_base_when_there_is_one() {
        let a = worktree(WorktreeState::Dirty, 0, true);
        let mut b = a.clone();
        assert!(worktree_footer(&[a.clone(), b.clone()]).contains("brings the branch into main;"));
        b.base = "develop".into();
        assert!(worktree_footer(&[a, b]).contains("into its base;"));
    }

    #[test]
    fn only_worktrees_has_data_and_the_others_say_what_they_wait_for() {
        assert_eq!(CodeTab::ALL.map(|t| t.label()), ["Changes", "History", "Worktrees", "Report"]);
        assert_eq!(CodeTab::ALL.map(|t| t.is_ready()), [false, false, true, false]);
        for tab in [CodeTab::Changes, CodeTab::History, CodeTab::Report] {
            assert!(tab.empty_title().contains("not available yet"));
            assert!(tab.empty_text().contains("sidecar"));
        }
    }
}
