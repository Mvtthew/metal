//! The Code area (screens.md 3.17 to 3.20): the header (tabs, branch chip, Pull and Push), Worktrees
//! (the branch of each agent, its lines, whether it can be merged, and removing it) and the way the
//! four tabs are told apart. Changes are in `code_changes.rs`, History in `code_history.rs`, Report
//! in `code_report.rs`; the git state and its requests are in `code_git.rs` and the questions in
//! `code_dialogs.rs`. The pure parts come first.

use super::code_git::{GitCall, NO_REMOTE, chip_text, is_agent_branch, pull_button, push_button};
use super::*;
use crate::ui::data::{Column, DataTable};
use proto::DiskState;

// ---- pure logic ---------------------------------------------------------------

/// The key of the low disk notice among the dismissed ones.
pub const LOW_DISK_KEY: &str = "low-disk";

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
            Self::Changes | Self::History => super::code_git::NO_REPO_TITLE,
            Self::Worktrees => "No worktrees",
            Self::Report => "No lines recorded in this range",
        }
    }

    /// What will appear in the part, and what it waits for. Changes and History show it only for a
    /// folder that is not a repository.
    pub fn empty_text(self) -> &'static str {
        match self {
            Self::Changes | Self::History => super::code_git::NO_REPO_TEXT,
            Self::Worktrees => "A Developer gets its own branch and folder under .metal/worktrees when it starts. They appear here, with whether each can be merged or removed.",
            Self::Report => "Metal counts the lines an agent adds and removes in its branch and through its edits. They appear here once an agent has changed a file or made a commit.",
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
    if worktree.kind == proto::WorktreeKind::Feature {
        tags.push(("feature", TagKind::Info));
    }
    if worktree.parent.is_some() {
        match worktree.integrated {
            Some(proto::Integrated::Merged) => tags.push(("merged", TagKind::Success)),
            Some(proto::Integrated::Conflict) => tags.push(("conflict", TagKind::Invalid)),
            None if worktree.state == WorktreeState::Active => tags.push(("working", TagKind::Neutral)),
            None => {}
        }
    }
    tags
}

/// The rows in display order as (index, is_child): each feature row followed by the rows whose
/// parent is its branch, then all other rows. A row whose parent is not listed is a normal row.
pub fn worktree_order(list: &[Worktree]) -> Vec<(usize, bool)> {
    let mut order = Vec::with_capacity(list.len());
    let mut placed = vec![false; list.len()];
    for (i, f) in list.iter().enumerate().filter(|(_, w)| w.kind == proto::WorktreeKind::Feature) {
        order.push((i, false));
        placed[i] = true;
        for (j, c) in list.iter().enumerate() {
            if !placed[j] && c.parent.as_deref() == Some(f.branch.as_str()) {
                order.push((j, true));
                placed[j] = true;
            }
        }
    }
    order.extend(placed.iter().enumerate().filter(|(_, p)| !**p).map(|(i, _)| (i, false)));
    order
}

/// The Changes column: `4 files · +214 −38 · 5 commits`.
pub fn changes_text(worktree: &Worktree) -> String {
    let text = figures::worktree_changes(worktree.files, worktree.added, worktree.removed, worktree.ahead);
    if text == "\u{2014}" {
        "no changes".into()
    } else {
        figures::stale_text(text, worktree.stale)
    }
}

/// The folder was removed to save disk; the row and the branch are kept.
pub fn is_removed(worktree: &Worktree) -> bool {
    worktree.state == WorktreeState::Removed
}

/// Merge needs a worktree no agent works in and nothing uncommitted. A removed one has no folder
/// to merge from.
pub fn can_merge(worktree: &Worktree) -> bool {
    worktree.parent.is_none() && !matches!(worktree.state, WorktreeState::Active | WorktreeState::Removed) && !worktree.dirty
}

/// Remove needs a folder no agent works in. On a removed row it would only delete the branch, which
/// the sidecar allows but the app does not offer.
pub fn can_remove(worktree: &Worktree) -> bool {
    !matches!(worktree.state, WorktreeState::Active | WorktreeState::Removed)
}

/// A worktree with a folder: the only kind that can be the place whose changes are shown.
pub fn has_folder(worktree: &Worktree) -> bool {
    !is_removed(worktree)
}

/// What a folder takes, as the Worktrees tab writes it: "<1 MB", "740 MB", "1.4 GB" (1024-based).
pub fn size_text(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if bytes < MB {
        "<1 MB".into()
    } else if bytes < GB {
        // 1023.6 MB must not read "1024 MB".
        let mb = (bytes + MB / 2) / MB;
        if mb >= 1024 { "1.0 GB".into() } else { format!("{mb} MB") }
    } else {
        let gb = bytes as f64 / GB as f64;
        if gb >= 100. { format!("{} GB", gb.round() as u64) } else { format!("{gb:.1} GB") }
    }
}

/// The size of one row; nothing while it is not measured (or for a removed folder).
pub fn size_cell(worktree: &Worktree) -> Option<String> {
    worktree.size_bytes.filter(|_| has_folder(worktree)).map(size_text)
}

/// Why a folder is kept, in plain words. A removed row has none.
pub fn kept_reason(worktree: &Worktree) -> Option<&'static str> {
    match worktree.state {
        WorktreeState::Active => Some("In use"),
        WorktreeState::Dirty => Some("Uncommitted changes"),
        WorktreeState::Unmerged => Some("Not merged or pushed"),
        WorktreeState::Removed => None,
    }
}

/// The worktrees with a folder, then the removed ones, each in the order given.
pub fn split_removed(worktrees: &[Worktree]) -> (Vec<&Worktree>, Vec<&Worktree>) {
    worktrees.iter().partition(|w| has_folder(w))
}

/// The line at the top of the tab: "4 worktrees on disk, 3.2 GB". Sizes arrive one by one, so
/// "so far" says that some are missing. While the disk is low it ends with the free space.
pub fn worktrees_summary(worktrees: &[Worktree], disk: Option<&DiskState>) -> String {
    let kept: Vec<&Worktree> = worktrees.iter().filter(|w| has_folder(w)).collect();
    let measured: Vec<u64> = kept.iter().filter_map(|w| w.size_bytes).collect();
    let mut text = match (kept.len(), measured.len()) {
        (0, _) => "No worktree folders on disk".to_string(),
        (n, 0) => format!("{n} {} on disk", if n == 1 { "worktree" } else { "worktrees" }),
        (n, m) => {
            let so_far = if m < n { " so far" } else { "" };
            format!("{n} {} on disk, {}{so_far}", if n == 1 { "worktree" } else { "worktrees" }, size_text(measured.iter().sum()))
        }
    };
    if let Some(disk) = disk.filter(|d| d.low) {
        text.push_str(&format!(" \u{b7} {} free", size_text(disk.free_bytes)));
    }
    text
}

/// The warning while the disk is low (the sidecar holds back new worktrees).
pub fn low_disk_text(disk: &DiskState) -> String {
    format!(
        "Low disk space: {} free. The worktrees take {}. Agents that need a new worktree wait until there is more space.",
        size_text(disk.free_bytes),
        size_text(disk.worktrees_bytes)
    )
}

/// The quiet line of a removed row: "Removed 6 Dec 14:03, branch kept".
pub fn removed_note(worktree: &Worktree, now: i64) -> String {
    match worktree.removed_at.as_deref().map(|t| time_label(t, now)).filter(|t| !t.is_empty()) {
        Some(when) => format!("Removed {when}, branch kept"),
        None => "Removed, branch kept".into(),
    }
}

/// The header of the group of removed rows.
pub fn removed_group_label(count: usize) -> String {
    format!("Removed ({count})")
}

/// Why Merge is off, as its tooltip; `None` when it is on.
pub fn merge_reason(worktree: &Worktree) -> Option<String> {
    if let Some(parent) = &worktree.parent {
        Some(format!("Merged through {parent}"))
    } else if worktree.state == WorktreeState::Removed {
        Some("The folder is removed; the branch is kept".into())
    } else if worktree.state == WorktreeState::Active {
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
    match worktree.state {
        WorktreeState::Active => Some("Unavailable while in use"),
        WorktreeState::Removed => Some("The folder is already removed"),
        _ => None,
    }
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

/// What the removal throws away, one line each: the commits with their subjects, the uncommitted
/// changes, and the size of everything the branch changed.
pub fn lost_items(worktree: &Worktree) -> Vec<String> {
    let mut items = Vec::new();
    if worktree.dirty {
        items.push("uncommitted changes in the worktree".to_string());
    }
    if worktree.ahead > 0 {
        // Work that is pushed is safe too, so "not merged" alone would say less than the sidecar checks.
        let mut line = format!("{} not merged into {} or pushed", commits(worktree.ahead), worktree.base);
        if !worktree.unmerged_commits.is_empty() {
            let subjects: Vec<String> = worktree.unmerged_commits.iter().map(|c| format!("\u{201c}{}\u{201d}", c.subject)).collect();
            line.push_str(&format!(": {}", subjects.join(", ")));
            let more = (worktree.ahead as usize).saturating_sub(worktree.unmerged_commits.len());
            if more > 0 {
                line.push_str(&format!(" and {more} more"));
            }
        }
        items.push(line);
    }
    if (worktree.dirty || worktree.ahead > 0) && (worktree.files > 0 || worktree.added > 0 || worktree.removed > 0) {
        items.push(format!("in all, {} changed: {}", figures::files_label(worktree.files as u64), figures::lines_label(worktree.added as u64, worktree.removed as u64)));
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
    format!("Each Developer works on its own branch. Merge brings the branch into {base}. A clean worktree whose work is merged or pushed is removed by itself, and its branch is kept.")
}

// ---- state changes ----------------------------------------------------------------

impl AppView {
    pub(in crate::view) fn set_worktrees(&mut self, worktrees: Vec<Worktree>) {
        self.memory.errors.clear();
        self.memory.confirm = self.memory.confirm.take().filter(|b| worktrees.iter().any(|w| &w.branch == b && can_remove(w)));
        // A worktree that is gone, or whose folder is removed, cannot stay the place whose changes are shown.
        if self.memory.code.place.as_ref().is_some_and(|b| !worktrees.iter().any(|w| &w.branch == b && has_folder(w))) {
            self.memory.code.place = None;
            self.memory.code.selected = None;
            self.memory.code.diffs.clear();
        }
        self.memory.worktrees = worktrees;
    }

    /// The free space, from the snapshot or `disk.updated`. A warning the user dismissed comes back
    /// the next time the disk gets low, so the dismissal ends when the disk is fine again.
    pub(in crate::view) fn set_disk(&mut self, disk: Option<DiskState>) {
        if disk.as_ref().is_none_or(|d| !d.low) {
            self.shell.dismissed.remove(LOW_DISK_KEY);
        }
        self.disk = disk;
    }

    pub(in crate::view) fn set_code_tab(&mut self, tab: CodeTab, cx: &mut Context<Self>) {
        self.memory.code_tab = tab;
        self.code_tab_opened();
        cx.notify();
    }

    /// The tab of the Code area that is open.
    pub(in crate::view) fn code_tab_now(&self) -> CodeTab {
        self.memory.code_tab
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
pub(in crate::view) fn with_tip(id: impl Into<ElementId>, tip: Option<String>, element: impl IntoElement) -> Stateful<Div> {
    div().id(id).flex_none().when_some(tip, |d, tip| d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))).child(element)
}

impl AppView {
    /// The header of the Code area: the four tabs, then the branch chip with Pull and Push. Narrow
    /// windows keep the tabs and Push (screens.md 1.11).
    pub(in crate::view) fn declare_code_header(&self, narrow: bool, cx: &mut Context<Self>) {
        let view = cx.entity();
        let mut spec = HeaderSpec::new();
        for tab in CodeTab::ALL {
            let view = view.clone();
            spec = spec.tab(HeaderTab::new(("code-tab", tab as usize), tab.label(), self.memory.code_tab == tab).on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.set_code_tab(tab, cx));
            }));
        }
        let t = tokens(cx);
        if let Some(summary) = self.git.clone().filter(|g| g.repo) {
            let busy = self.remote_busy().is_some();
            if !narrow {
                if let Some(text) = chip_text(&summary) {
                    spec = spec.action(self.branch_chip(&summary, text, view.clone()));
                }
            }
            if summary.remote.is_some() {
                if !narrow {
                    let (label, reason) = pull_button(&summary);
                    let working = self.memory.pending.values().any(|c| matches!(c, Call::Git(GitCall::Pull)));
                    spec = spec.action(with_tip(
                        "code-pull-tip",
                        reason.clone(),
                        Btn::new("code-pull", if working { "Pulling\u{2026}".to_string() } else { label })
                            .kind(BtnKind::Ghost)
                            .icon("download")
                            .disabled(reason.is_some() || busy)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_pull(cx))),
                    ));
                }
                let (label, reason) = push_button(&summary);
                let working = self.memory.pending.values().any(|c| matches!(c, Call::Git(GitCall::Push)));
                spec = spec.action(with_tip(
                    "code-push-tip",
                    reason.clone(),
                    Btn::new("code-push", if working { "Pushing\u{2026}".to_string() } else { label })
                        .icon("upload")
                        .disabled(reason.is_some() || busy)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_push(cx))),
                ));
            } else if !narrow {
                spec = spec.action(div().flex_none().text_size(px(12.)).text_color(t.fa).child(NO_REMOTE));
            }
        }
        declare_header(cx, spec);
    }

    /// The branch chip: the branch with how far it is from its remote; it opens the branches to
    /// switch to, creating one, and Fetch.
    fn branch_chip(&self, summary: &proto::GitSummary, text: String, view: Entity<AppView>) -> Select {
        let local: Vec<(String, bool)> = match &self.memory.code.branches {
            Some(b) => b.branches.iter().filter(|b| !is_agent_branch(b)).map(|b| (b.name.clone(), b.current)).collect(),
            None => summary.branch.iter().map(|b| (b.clone(), true)).collect(),
        };
        let from = summary.branch.clone().unwrap_or_else(|| "HEAD".into());
        let remote = summary.remote.clone();
        let fetched = summary.fetched_at.as_deref().map(|t| format!("Last fetched {}", time_label(t, resume_time::now_epoch())));
        let off = self.remote_busy().is_some();
        let width = (text.chars().count() as f32 * 7. + 56.).clamp(120., 280.);
        Select::new("code-branch-chip", text).lead("git-branch").compact().width(width).disabled(off).menu(move || {
            let mut entries = vec![MenuEntry::Label("Local".into())];
            for (name, current) in &local {
                let (view, target) = (view.clone(), name.clone());
                entries.push(MenuEntry::item(MenuOption::new(name.clone()).checked(*current).on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| this.ask_switch(target.clone(), cx));
                })));
            }
            entries.push(MenuEntry::Separator);
            let create = view.clone();
            entries.push(MenuEntry::item(MenuOption::new(format!("Create branch from {from}\u{2026}")).icon("plus").on_click(move |_, _, cx| {
                create.update(cx, |this, cx| this.open_create_branch(cx));
            })));
            if let Some(remote) = &remote {
                let fetch = view.clone();
                entries.push(MenuEntry::item(MenuOption::new(format!("Fetch {remote}\u{2026}")).icon("refresh-cw").on_click(move |_, _, cx| {
                    fetch.update(cx, |this, cx| this.ask_fetch(cx));
                })));
                if let Some(fetched) = &fetched {
                    entries.push(MenuEntry::Label(fetched.clone().into()));
                }
            }
            entries.push(MenuEntry::Label("Agent branches are switched in their own worktrees, not here.".into()));
            entries
        })
    }

    pub(in crate::view) fn render_code(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        self.declare_code_header(narrow, cx);
        match self.memory.code_tab {
            CodeTab::Changes => self.render_changes(narrow, cx),
            CodeTab::History => self.render_history(narrow, cx),
            CodeTab::Report => self.render_code_report(narrow, cx),
            CodeTab::Worktrees => self.render_worktrees(narrow, cx),
        }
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
                Column::new("Branch", 170.).grow(),
                Column::new("Agent", 120.),
                Column::new("Base", 56.),
                Column::new("State", 150.).grow(),
                Column::new("Kept", 140.),
                Column::new("Changes", 160.),
                Column::new("", 190.).end(),
            ],
        )
        .row_height(52.);
        if narrow {
            table = table.fixed_first();
        }
        let (kept, removed) = split_removed(worktrees);
        for (ix, is_child) in worktree_order(worktrees) {
            let w = &worktrees[ix];
            if !has_folder(w) {
                continue;
            }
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
                .children((!is_child).then(|| {
                    with_tip(
                        ("worktree-merge-tip", ix),
                        merge_reason(w),
                        Btn::new(("worktree-merge", ix), "Merge")
                            .size(BtnSize::Small)
                            .icon("git-merge")
                            .disabled(merge_off)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.merge_worktree(merge_branch.clone(), cx))),
                    )
                }))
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
                div().min_w_0().truncate().when(is_child, |d| d.pl(px(14.))).font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(w.branch.clone()).into_any_element(),
                agent,
                div().text_size(px(11.)).text_color(t.tx2).child(w.base.clone()).into_any_element(),
                tags.into_any_element(),
                // The size, and under it why the folder is kept.
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_family(mono.clone()).text_size(px(12.)).text_color(t.tx2).child(size_cell(w).unwrap_or_default()))
                    .children(kept_reason(w).map(|reason| div().text_size(px(11.)).text_color(t.mu).child(reason)))
                    .into_any_element(),
                {
                    // `4 files · +214 −38 · 5 commits` on two lines when it has three parts: the cell is narrow.
                    let text = changes_text(w);
                    let (top, bottom) = match text.rsplit_once(" \u{b7} ") {
                        Some((a, b)) if a.contains(" \u{b7} ") => (a.to_string(), Some(b.to_string())),
                        _ => (text, None),
                    };
                    div().text_size(px(12.)).text_color(t.tx2).child(div().whitespace_nowrap().child(top)).children(bottom.map(|b| div().whitespace_nowrap().child(b))).into_any_element()
                },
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
        let summary = div().text_size(px(12.5)).text_color(t.tx2).child(worktrees_summary(worktrees, self.disk.as_ref()));
        let removed_group = (!removed.is_empty()).then(|| self.render_removed_group(&removed, cx));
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
                    .track_scroll(&self.scrolls.handle("worktrees-scroll"))
                    .gap(px(12.))
                    .px(px(18.))
                    .py(px(16.))
                    .child(summary)
                    .children(errors)
                    .children((!kept.is_empty()).then_some(table))
                    .children(removed_group)
                    .child(div().text_size(px(12.)).line_height(relative(1.5)).text_color(t.fa).child(worktree_footer(worktrees))),
            )
            .children(dialog)
            .into_any_element()
    }

    /// "Removed (2)": the worktrees whose folder is gone, collapsed until the user opens them. Each
    /// is one quiet line with no actions.
    fn render_removed_group(&self, removed: &[&Worktree], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let open = self.memory.removed_open;
        let now = resume_time::now_epoch();
        let mono = mono_font(cx);
        let header = div()
            .id("worktrees-removed-toggle")
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(4.))
            .py(px(4.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(t.s1))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.tx2)
            .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.fa))
            .child(removed_group_label(removed.len()))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.memory.removed_open = !this.memory.removed_open;
                cx.notify();
            }));
        let rows = open.then(|| {
            div().flex().flex_col().pl(px(22.)).children(removed.iter().enumerate().map(|(ix, w)| {
                div()
                    .id(("worktree-removed", ix))
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .py(px(5.))
                    .text_size(px(12.))
                    .child(div().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx2).child(w.branch.clone()))
                    .child(div().flex_none().text_color(t.mu).child(w.agent.clone()))
                    .child(div().flex_none().text_size(px(11.5)).text_color(t.fa).child(removed_note(w, now)))
                    .child(div().flex_none().text_size(px(11.5)).text_color(t.fa).child(changes_text(w)))
            }))
        });
        div().flex().flex_col().gap(px(2.)).child(header).children(rows).into_any_element()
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
        CodeTab, can_merge, can_remove, changes_text, has_folder, kept_reason, lost_items, low_disk_text, merge_reason, remove_label, remove_reason, remove_title, removal_warning,
        removed_group_label, removed_note, worktree_order, short_path, size_cell, size_text, split_removed, worktree_footer, worktree_tags, worktrees_summary,
    };
    use core::prelude::v1::test;
    use metal_protocol::{DiskState, WorktreeState};

    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;

    fn disk(free: u64, low: bool) -> DiskState {
        DiskState { free_bytes: free, threshold_bytes: GB, low, worktrees_bytes: 4 * GB }
    }

    fn sized(state: WorktreeState, bytes: Option<u64>) -> metal_protocol::Worktree {
        let mut w = worktree(state, 0, false);
        w.size_bytes = bytes;
        w
    }

    #[test]
    fn a_size_is_written_in_megabytes_or_gigabytes() {
        assert_eq!(size_text(0), "<1 MB");
        assert_eq!(size_text(MB - 1), "<1 MB");
        assert_eq!(size_text(MB), "1 MB");
        assert_eq!(size_text(734_003_200), "700 MB");
        assert_eq!(size_text(740 * MB), "740 MB");
        assert_eq!(size_text(1_500_000_000), "1.4 GB");
        assert_eq!(size_text(4 * GB), "4.0 GB");
        assert_eq!(size_text(48 * GB), "48.0 GB");
        assert_eq!(size_text(250 * GB), "250 GB");
        // Rounding up to 1024 MB reads as a gigabyte.
        assert_eq!(size_text(GB - 1), "1.0 GB");
    }

    #[test]
    fn a_kept_row_says_how_big_it_is_and_why_it_is_kept() {
        assert_eq!(kept_reason(&worktree(WorktreeState::Active, 0, false)), Some("In use"));
        assert_eq!(kept_reason(&worktree(WorktreeState::Dirty, 0, true)), Some("Uncommitted changes"));
        assert_eq!(kept_reason(&worktree(WorktreeState::Unmerged, 1, false)), Some("Not merged or pushed"));
        assert_eq!(kept_reason(&worktree(WorktreeState::Removed, 1, false)), None);
        assert_eq!(size_cell(&sized(WorktreeState::Unmerged, Some(740 * MB))).as_deref(), Some("740 MB"));
        // Nothing while it is not measured, and nothing for a removed folder.
        assert_eq!(size_cell(&sized(WorktreeState::Unmerged, None)), None);
        assert_eq!(size_cell(&sized(WorktreeState::Removed, Some(MB))), None);
    }

    #[test]
    fn the_total_counts_the_folders_on_disk_and_says_when_some_are_not_measured() {
        let a = sized(WorktreeState::Active, Some(2 * GB));
        let b = sized(WorktreeState::Unmerged, Some(1_200 * MB));
        let gone = sized(WorktreeState::Removed, None);
        assert_eq!(worktrees_summary(&[], None), "No worktree folders on disk");
        assert_eq!(worktrees_summary(&[gone.clone()], None), "No worktree folders on disk");
        assert_eq!(worktrees_summary(&[a.clone(), b.clone(), gone.clone()], None), "2 worktrees on disk, 3.2 GB");
        assert_eq!(worktrees_summary(&[a.clone()], None), "1 worktree on disk, 2.0 GB");
        let unknown = sized(WorktreeState::Dirty, None);
        assert_eq!(worktrees_summary(&[a.clone(), unknown.clone()], None), "2 worktrees on disk, 2.0 GB so far");
        assert_eq!(worktrees_summary(&[unknown], None), "1 worktree on disk");
        // The free space is added only while the disk is low.
        assert_eq!(worktrees_summary(&[a.clone(), b.clone()], Some(&disk(48 * GB, false))), "2 worktrees on disk, 3.2 GB");
        assert_eq!(worktrees_summary(&[a, b], Some(&disk(612 * MB, true))), "2 worktrees on disk, 3.2 GB \u{b7} 612 MB free");
    }

    #[test]
    fn the_low_disk_warning_names_the_free_space_and_what_the_worktrees_take() {
        assert_eq!(
            low_disk_text(&disk(600 * MB, true)),
            "Low disk space: 600 MB free. The worktrees take 4.0 GB. Agents that need a new worktree wait until there is more space."
        );
    }

    #[test]
    fn a_removed_row_has_no_actions_no_folder_and_goes_to_its_own_group() {
        let removed = worktree(WorktreeState::Removed, 3, false);
        assert!(!can_merge(&removed) && !can_remove(&removed) && !has_folder(&removed));
        assert!(merge_reason(&removed).is_some() && remove_reason(&removed).is_some());
        let kept = worktree(WorktreeState::Unmerged, 1, false);
        assert!(has_folder(&kept));
        let all = [kept.clone(), removed.clone(), worktree(WorktreeState::Dirty, 0, true)];
        let (on_disk, gone) = split_removed(&all);
        assert_eq!((on_disk.len(), gone.len()), (2, 1));
        assert_eq!(gone[0].state, WorktreeState::Removed);
        assert_eq!(removed_group_label(gone.len()), "Removed (1)");
    }

    #[test]
    fn a_removed_row_says_when_it_was_removed_and_that_the_branch_is_kept() {
        let mut w = worktree(WorktreeState::Removed, 3, false);
        assert_eq!(removed_note(&w, super::super::fixtures::now()), "Removed, branch kept");
        w.removed_at = Some("2026-12-06T14:03:00.000+01:00".into());
        assert_eq!(removed_note(&w, super::super::fixtures::now()), "Removed 6 Dec 14:03, branch kept");
    }

    #[test]
    fn a_worktree_row_tags_who_uses_it_what_is_uncommitted_and_what_is_not_merged() {
        let tags = |w| worktree_tags(&w).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(tags(worktree(WorktreeState::Active, 2, true)), ["In use", "Uncommitted", "Not merged"]);
        assert_eq!(tags(worktree(WorktreeState::Dirty, 0, true)), ["Uncommitted"]);
        assert_eq!(tags(worktree(WorktreeState::Unmerged, 1, false)), ["Not merged"]);
        assert_eq!(worktree_tags(&worktree(WorktreeState::Unmerged, 0, false)), [("Merged", TagKind::Success), ("clean", TagKind::Neutral)]);
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 1, false)), "1 commit");
        assert_eq!(changes_text(&worktree(WorktreeState::Unmerged, 3, false)), "3 commits");
        assert_eq!(changes_text(&worktree(WorktreeState::Dirty, 0, true)), "no changes");
        let mut counted = worktree(WorktreeState::Active, 5, true);
        (counted.files, counted.added, counted.removed) = (4, 214, 38);
        assert_eq!(changes_text(&counted), "4 files \u{b7} +214 \u{2212}38 \u{b7} 5 commits");
        counted.stale = true;
        assert_eq!(changes_text(&counted), "~4 files \u{b7} +214 \u{2212}38 \u{b7} 5 commits");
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

    fn child(branch: &str, parent: &str) -> metal_protocol::Worktree {
        let mut w = worktree(WorktreeState::Unmerged, 1, false);
        (w.branch, w.parent) = (branch.into(), Some(parent.into()));
        w
    }

    fn named(branch: &str, kind: metal_protocol::WorktreeKind) -> metal_protocol::Worktree {
        let mut w = worktree(WorktreeState::Unmerged, 1, false);
        (w.branch, w.kind) = (branch.into(), kind);
        w
    }

    #[test]
    fn children_follow_their_feature_row_and_orphans_stay_normal() {
        use metal_protocol::WorktreeKind::{Agent, Feature};
        let list = [named("loose", Agent), child("c1", "feat"), named("feat", Feature), child("c2", "feat")];
        assert_eq!(worktree_order(&list), [(2, false), (1, true), (3, true), (0, false)]);
        let orphan = [named("a", Agent), child("c", "gone")];
        assert_eq!(worktree_order(&orphan), [(0, false), (1, false)]);
    }

    #[test]
    fn a_child_row_cannot_be_merged_and_tags_how_it_was_integrated() {
        use metal_protocol::Integrated;
        let mut c = child("c", "feat");
        assert!(!can_merge(&c));
        assert_eq!(merge_reason(&c).as_deref(), Some("Merged through feat"));
        c.integrated = Some(Integrated::Merged);
        assert!(worktree_tags(&c).contains(&("merged", TagKind::Success)));
        c.integrated = Some(Integrated::Conflict);
        assert!(worktree_tags(&c).contains(&("conflict", TagKind::Invalid)));
        c.integrated = None;
        assert!(!worktree_tags(&c).iter().any(|(l, _)| matches!(*l, "merged" | "conflict" | "working")));
        c.state = WorktreeState::Active;
        assert!(worktree_tags(&c).contains(&("working", TagKind::Neutral)));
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
        assert_eq!(lost_items(&worktree(WorktreeState::Dirty, 2, true)), ["uncommitted changes in the worktree", "2 commits not merged into main or pushed"]);
        assert!(lost_items(&worktree(WorktreeState::Unmerged, 0, false)).is_empty());
        assert_eq!(remove_title(&worktree(WorktreeState::Dirty, 0, true)), "Remove worktree metal/run-2/developer-1?");
    }

    #[test]
    fn the_remove_dialog_names_the_commits_it_would_lose() {
        let mut w = worktree(WorktreeState::Unmerged, 2, true);
        w.unmerged_commits = vec![
            metal_protocol::UnmergedCommit { hash: "c0ffee1d".into(), short: "c0ffee1".into(), subject: "Document 429 responses".into() },
            metal_protocol::UnmergedCommit { hash: "b1d2e3f4".into(), short: "b1d2e3f".into(), subject: "Add limits table".into() },
        ];
        (w.files, w.added, w.removed) = (1, 40, 0);
        assert_eq!(
            lost_items(&w),
            [
                "uncommitted changes in the worktree",
                "2 commits not merged into main or pushed: \u{201c}Document 429 responses\u{201d}, \u{201c}Add limits table\u{201d}",
                "in all, 1 file changed: +40 \u{2212}0"
            ]
        );
        // More commits than the sidecar lists (it sends at most 10).
        w.ahead = 12;
        w.dirty = false;
        assert!(lost_items(&w)[0].ends_with("and 10 more"));
        // Nothing counted, nothing said about size.
        assert_eq!(lost_items(&worktree(WorktreeState::Unmerged, 1, false)), ["1 commit not merged into main or pushed"]);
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
        assert!(worktree_footer(&[a.clone(), b.clone()]).contains("brings the branch into main."));
        assert!(worktree_footer(&[a.clone()]).contains("merged or pushed is removed by itself, and its branch is kept"));
        b.base = "develop".into();
        assert!(worktree_footer(&[a, b]).contains("into its base."));
    }

    #[test]
    fn changes_and_history_keep_only_the_no_repository_text() {
        assert_eq!(CodeTab::ALL.map(|t| t.label()), ["Changes", "History", "Worktrees", "Report"]);
        for tab in [CodeTab::Changes, CodeTab::History] {
            assert_eq!(tab.empty_title(), "This folder is not a git repository");
            assert!(tab.empty_text().contains("git init"));
        }
    }
}
