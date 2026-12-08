//! The git half of the Code area (round3.md part 3): what the Changes and History tabs hold, the
//! requests that fill it, the answers, and the actions the buttons run. The pure parts come first
//! and are unit tested; the drawing is in `code_changes.rs`, `code_history.rs` and `code_dialogs.rs`.

use std::collections::HashMap;

use super::*;
use crate::ui::forms::CheckState;
use proto::{
    GitAuthorKind, GitBranch, GitBranches, GitCommitted, GitDiff, GitDiffLine, GitDiffSide, GitDiscarded, GitFile, GitItem, GitLineKind, GitLog, GitPulled, GitPullOutcome, GitPullRequest,
    GitPushed, GitStatus, GitSummary, GitSummaryResult,
};

// ---- pure logic ---------------------------------------------------------------

/// Where changes are: `None` is the project folder, a string is the branch of an agent's worktree.
pub type Place = Option<String>;

/// The page size of the history.
pub const LOG_PAGE: u32 = 50;

/// Why every button that changes something is off for this status; `None` when they are on. It is
/// the tooltip of each of them.
pub fn write_reason(status: &GitStatus) -> Option<String> {
    if status.can_write {
        None
    } else {
        Some(status.write_blocked_reason.clone().unwrap_or_else(|| "Nothing can be changed here.".to_string()))
    }
}

/// How an error of git is shown: the demo's "nothing was sent" is information, the rest are errors.
pub fn error_kind(error: &str) -> NoticeKind {
    if crate::demo_server::is_demo_notice(error) { NoticeKind::Info } else { NoticeKind::Error }
}

/// The checkbox of a file: checked when everything is staged, partly checked when part is, empty
/// when nothing is (an untracked file is empty).
pub fn check_state(file: &GitFile) -> CheckState {
    match (file.index.is_empty(), file.worktree.is_empty()) {
        (false, true) => CheckState::On,
        (false, false) if file.worktree != "?" => CheckState::Some,
        _ => CheckState::Off,
    }
}

/// The letter of the status column: the index letter when everything is staged, otherwise the
/// working tree's (an untracked file reads `?`).
pub fn status_letter(file: &GitFile) -> char {
    let pick = if !file.index.is_empty() && file.worktree.is_empty() { &file.index } else { &file.worktree };
    let letter = if pick.is_empty() { &file.index } else { pick };
    letter.chars().next().unwrap_or(' ')
}

/// How the letter is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetterTone {
    Added,
    Removed,
    Changed,
    Conflict,
}

pub fn letter_tone(letter: char) -> LetterTone {
    match letter {
        'A' | '?' | 'C' => LetterTone::Added,
        'D' => LetterTone::Removed,
        'U' => LetterTone::Conflict,
        _ => LetterTone::Changed,
    }
}

/// True for a file that is not in git yet (untracked, or added to the index and not committed).
pub fn is_new_file(file: &GitFile) -> bool {
    file.worktree == "?" || file.index == "A"
}

/// How many files have something staged.
pub fn staged_count(files: &[GitFile]) -> usize {
    files.iter().filter(|f| !f.index.is_empty()).count()
}

/// How many files have changes that are not staged (untracked ones included).
pub fn unstaged_count(files: &[GitFile]) -> usize {
    files.iter().filter(|f| !f.worktree.is_empty()).count()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The line under the commit box: `2 files, 1 hunk staged · as you`. `hunks` is the number of hunks
/// of the selected file's staged diff, when that is known and the file has something staged.
pub fn staged_footer(staged: usize, hunks: Option<usize>) -> String {
    if staged == 0 {
        return "Nothing staged \u{b7} as you".into();
    }
    let files = plural(staged, "file", "files");
    match hunks {
        Some(h) if h > 0 => format!("{files}, {} staged \u{b7} as you", plural(h, "hunk", "hunks")),
        _ => format!("{files} staged \u{b7} as you"),
    }
}

/// `+8 −2` for a file row; only the side that has lines, `binary` for a binary file.
pub fn file_counts(file: &GitFile) -> String {
    if file.binary {
        return "binary".into();
    }
    match (file.added, file.removed) {
        (0, 0) => String::new(),
        (a, 0) => figures::added_label(a as u64),
        (0, r) => figures::removed_label(r as u64),
        (a, r) => figures::lines_label(a as u64, r as u64),
    }
}

/// The sums of a file list, for the row of a place in "Where".
pub fn sum_lines(files: &[GitFile]) -> (u32, u32) {
    files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed))
}

/// The selected file: the one asked for when it is still in the list, otherwise the first.
pub fn selected_file<'a>(files: &'a [GitFile], wanted: Option<&str>) -> Option<&'a GitFile> {
    wanted.and_then(|w| files.iter().find(|f| f.path == w)).or_else(|| files.first())
}

/// The side of the diff to show: the one the user picked when the file has it, otherwise the
/// working tree's changes, otherwise the staged ones.
pub fn side_for(file: &GitFile, pick: Option<GitDiffSide>) -> GitDiffSide {
    let has = |side| match side {
        GitDiffSide::Unstaged => !file.worktree.is_empty(),
        GitDiffSide::Staged => !file.index.is_empty(),
        GitDiffSide::Commit => false,
    };
    match pick {
        Some(side) if has(side) => side,
        _ if !file.worktree.is_empty() => GitDiffSide::Unstaged,
        _ => GitDiffSide::Staged,
    }
}

/// The sides of the selected file that have a diff to ask for.
pub fn sides_of(file: &GitFile) -> Vec<GitDiffSide> {
    let mut sides = Vec::new();
    if !file.worktree.is_empty() {
        sides.push(GitDiffSide::Unstaged);
    }
    if !file.index.is_empty() {
        sides.push(GitDiffSide::Staged);
    }
    sides
}

/// A whole file as a request item.
pub fn file_item(path: &str) -> GitItem {
    GitItem { path: path.to_string(), hunk: None, diff_hash: None }
}

/// One hunk, with the hash of the diff on screen.
pub fn hunk_item(path: &str, hunk: u32, hash: &str) -> GitItem {
    GitItem { path: path.to_string(), hunk: Some(hunk), diff_hash: Some(hash.to_string()) }
}

/// "Stage all": every file with changes that are not staged.
pub fn stage_all_items(files: &[GitFile]) -> Vec<GitItem> {
    files.iter().filter(|f| !f.worktree.is_empty()).map(|f| file_item(&f.path)).collect()
}

/// A list of names as a sentence: `A`, `A and B`, `A, B and C`.
pub fn names_sentence(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// What switching or pulling does to the agents working in the project folder; `None` when none are.
pub fn agents_warning(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{one} works in this folder. Its files change under it when you switch.")),
        many => Some(format!("{} work in this folder. Their files change under them when you switch.", names_sentence(many))),
    }
}

/// The question before switching: `None` when the switch needs none (no agent works in the folder
/// and nothing is uncommitted).
pub fn switch_warning(agents: &[String], dirty: usize) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(agents) = agents_warning(agents) {
        parts.push(agents);
    }
    if dirty > 0 {
        parts.push(format!("{} uncommitted. They come along if git can carry them over; if not, git refuses and nothing changes.", plural(dirty, "file is", "files are")));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The lines of the discard confirmation, one per path. An untracked file is not in git and cannot
/// be brought back, so it says it is deleted.
pub fn discard_line(file: &GitFile, hunk: Option<u32>) -> String {
    let counts = if file.binary { "binary".to_string() } else { figures::lines_label(file.added as u64, file.removed as u64) };
    if let Some(h) = hunk {
        return format!("{}, hunk {} of the unstaged changes ({})", file.path, h + 1, counts);
    }
    if is_new_file(file) {
        let what = if file.binary { "new file, binary".to_string() } else { format!("new file, {}", plural(file.added as usize, "line", "lines")) };
        format!("{} ({what}, deleted)", file.path)
    } else {
        format!("{} ({counts})", file.path)
    }
}

/// Everything the discard dialog says: what is asked and what will be lost.
#[derive(Clone, Debug, PartialEq)]
pub struct DiscardPlan {
    pub place: Place,
    pub items: Vec<GitItem>,
    pub lines: Vec<String>,
    /// Some of the paths are not in git: they cannot be restored.
    pub deletes: bool,
    pub title: String,
}

/// Plans discarding the whole of each of `files` (`Discard file` and `Discard changes`).
pub fn plan_discard_files(place: &Place, files: &[&GitFile]) -> DiscardPlan {
    let title = match files {
        [one] => format!("Discard the changes to {}?", one.path),
        many => format!("Discard the changes to {}?", plural(many.len(), "file", "files")),
    };
    DiscardPlan {
        place: place.clone(),
        items: files.iter().map(|f| file_item(&f.path)).collect(),
        lines: files.iter().map(|f| discard_line(f, None)).collect(),
        deletes: files.iter().any(|f| is_new_file(f)),
        title,
    }
}

/// Plans discarding one hunk of the unstaged diff of `file`.
pub fn plan_discard_hunk(place: &Place, file: &GitFile, hunk: u32, hash: &str, counts: (u32, u32)) -> DiscardPlan {
    let mut shown = file.clone();
    (shown.added, shown.removed) = counts;
    DiscardPlan {
        place: place.clone(),
        items: vec![hunk_item(&file.path, hunk, hash)],
        lines: vec![discard_line(&shown, Some(hunk))],
        deletes: false,
        title: format!("Discard hunk {} of {}?", hunk + 1, file.path),
    }
}

/// "You will lose: " and the lines, as one sentence (the dialog draws them as a list).
#[cfg(test)]
pub fn discard_summary(plan: &DiscardPlan) -> String {
    format!("You will lose: {}", plan.lines.join(", "))
}

/// The branch chip: the branch and, after it, how far it is from its remote. `None` without a repository.
pub fn chip_parts(summary: &GitSummary) -> Option<(String, String)> {
    if !summary.repo {
        return None;
    }
    if summary.detached {
        return Some((format!("HEAD {} (detached)", summary.head.as_deref().unwrap_or("?")), String::new()));
    }
    let branch = summary.branch.clone().unwrap_or_else(|| "(no branch)".into());
    let remote = summary.remote.clone().or_else(|| summary.upstream.as_deref().and_then(|u| u.split('/').next()).map(str::to_string));
    let meta = match (&summary.upstream, remote) {
        (Some(_), remote) => format!("\u{2191}{} \u{2193}{}{}", summary.ahead, summary.behind, remote.map(|r| format!(" {r}")).unwrap_or_default()),
        (None, Some(remote)) => format!("\u{2191}\u{2014} \u{2193}\u{2014} {remote}"),
        (None, None) => String::new(),
    };
    Some((branch, meta))
}

/// The whole chip text: `main ↑2 ↓0 origin`.
pub fn chip_text(summary: &GitSummary) -> Option<String> {
    chip_parts(summary).map(|(branch, meta)| if meta.is_empty() { branch } else { format!("{branch}  {meta}") })
}

/// A write is off while something else holds the repository: a merge, a rebase and so on.
pub fn operation_text(summary: &GitSummary) -> Option<String> {
    summary.operation.map(|op| {
        let name = match op {
            proto::GitOperation::Merge => "merge",
            proto::GitOperation::Rebase => "rebase",
            proto::GitOperation::CherryPick => "cherry-pick",
            proto::GitOperation::Revert => "revert",
        };
        format!("A {name} is in progress. Finish or abort it in a terminal first.")
    })
}

/// The Push button: its label and, when it is off, why. A branch without an upstream can still be
/// pushed (that sets the upstream); one with nothing ahead cannot.
pub fn push_button(summary: &GitSummary) -> (String, Option<String>) {
    let label = if summary.ahead > 0 { format!("Push {}", summary.ahead) } else { "Push".to_string() };
    let reason = if summary.detached {
        Some("HEAD is detached. Switch to a branch to push.".to_string())
    } else if let Some(op) = operation_text(summary) {
        Some(op)
    } else if summary.upstream.is_some() && summary.ahead == 0 {
        Some("Nothing to push: the branch is level with its upstream.".to_string())
    } else {
        None
    };
    (label, reason)
}

/// The Pull button: its label and, when it is off, why.
pub fn pull_button(summary: &GitSummary) -> (String, Option<String>) {
    let label = if summary.behind > 0 { format!("Pull {}", summary.behind) } else { "Pull".to_string() };
    let reason = if summary.detached {
        Some("HEAD is detached. Switch to a branch to pull.".to_string())
    } else if let Some(op) = operation_text(summary) {
        Some(op)
    } else if summary.upstream.is_none() {
        Some(format!("{} has no upstream branch to pull from.", summary.branch.as_deref().unwrap_or("This branch")))
    } else {
        None
    };
    (label, reason)
}

/// The remote the header actions talk to, for the texts of their confirmations.
pub fn remote_name(summary: &GitSummary) -> String {
    summary.remote.clone().unwrap_or_else(|| "origin".into())
}

/// The confirmation of Fetch: what will happen.
pub fn fetch_text(summary: &GitSummary) -> (String, String) {
    let remote = remote_name(summary);
    (format!("Fetch from {remote}?"), format!("Downloads new commits and branch names from {remote}, and forgets branches deleted there. It does not change your files, your branches or the work of any agent."))
}

/// The confirmation of Pull: what will happen.
pub fn pull_text(summary: &GitSummary, agents: &[String]) -> (String, String) {
    let branch = summary.branch.as_deref().unwrap_or("this branch");
    let upstream = summary.upstream.as_deref().unwrap_or("its upstream");
    let behind = if summary.behind > 0 { format!("{} behind as of the last fetch. ", plural(summary.behind as usize, "commit", "commits")) } else { String::new() };
    let mut body = format!(
        "Fetches {} and moves {branch} forward to {upstream}. {behind}Fast-forward only: if both have commits the other lacks, Metal stops and changes nothing; it never merges, rebases or forces.",
        remote_name(summary)
    );
    if let Some(warning) = agents_warning(agents) {
        body.push(' ');
        body.push_str(&warning.replace("when you switch", "when you pull"));
    }
    (format!("Pull {upstream} into {branch}?"), body)
}

/// The confirmation of Push: its title and the lines of the body. `subjects` are the first commits
/// that would be sent (`None` while they load).
pub fn push_text(summary: &GitSummary, subjects: Option<&[String]>) -> (String, Vec<String>) {
    let branch = summary.branch.as_deref().unwrap_or("this branch");
    let remote = remote_name(summary);
    let (title, lead) = match &summary.upstream {
        Some(upstream) => (format!("Push {} to {upstream}?", plural(summary.ahead as usize, "commit", "commits")), None),
        None => (format!("Push {branch} to {remote}?"), Some(format!("{branch} has no upstream yet. This creates {remote}/{branch} and makes it the upstream."))),
    };
    let mut lines = Vec::new();
    lines.extend(lead);
    if let Some(subjects) = subjects {
        let shown = subjects.len().min(3);
        lines.extend(subjects.iter().take(3).map(|s| format!("\u{2022} {s}")));
        let more = (summary.ahead as usize).saturating_sub(shown);
        if summary.upstream.is_some() && more > 0 {
            lines.push(format!("\u{2022} and {more} more"));
        }
    }
    lines.push(format!("Sends the commits to {remote}, where others can see them. Metal never forces a push: if {remote} has commits you do not have, it is rejected and nothing changes."));
    (title, lines)
}

/// The subtitle of a branch in the history: where it stands.
pub fn branch_subtitle(branch: &GitBranch) -> String {
    match (&branch.base, branch.ahead_of_base) {
        (Some(base), Some(n)) => {
            let mut text = format!("{} ahead of {base}", plural(n as usize, "commit", "commits"));
            if branch.in_use {
                match &branch.agent_name {
                    Some(name) => text.push_str(&format!(" \u{b7} worktree in use by {name}")),
                    None => text.push_str(" \u{b7} worktree in use"),
                }
            }
            text
        }
        _ => match &branch.upstream {
            Some(upstream) => format!("\u{2191}{} \u{2193}{} against {upstream}", branch.ahead, branch.behind),
            None => "Not on a remote".to_string(),
        },
    }
}

/// The second line of a branch row in the list.
pub fn branch_row_meta(branch: &GitBranch) -> String {
    match (&branch.agent_name, &branch.base, branch.ahead_of_base) {
        (Some(name), Some(base), Some(n)) if branch.in_use => format!("{name} \u{b7} +{n} on {base}"),
        (Some(name), _, Some(n)) if n > 0 => format!("{name} \u{b7} +{n} \u{b7} not merged"),
        (Some(name), _, _) => format!("{name} \u{b7} merged"),
        (None, ..) if branch.upstream.is_some() => format!("You \u{b7} \u{2191}{} \u{2193}{}", branch.ahead, branch.behind),
        _ => "You".to_string(),
    }
}

/// True for the branches an agent works on: they are switched in their worktrees, not in the folder.
pub fn is_agent_branch(branch: &GitBranch) -> bool {
    branch.base.is_some() || branch.agent_id.is_some()
}

/// The base a pull request of `branch` would go to: the base of an agent branch, otherwise `main` or
/// `master`, whichever exists and is not the branch itself.
pub fn pr_base(branch: &str, branches: &[GitBranch]) -> Option<String> {
    if let Some(b) = branches.iter().find(|b| b.name == branch) {
        if let Some(base) = &b.base {
            return Some(base.clone());
        }
    }
    ["main", "master"].into_iter().find(|name| *name != branch && branches.iter().any(|b| b.name == *name)).map(str::to_string)
}

/// Whether sending `branch` needs a push first: it has no upstream, or it is ahead of it.
pub fn pr_needs_push(branch: &GitBranch) -> bool {
    branch.upstream.is_none() || branch.ahead > 0
}

/// `22:07` today, `4 Dec 17:52` otherwise: the one time format of the app.
pub fn commit_time(time: &str, now: i64) -> String {
    time_label(time, now)
}

/// The text of the run tag of a commit: `run-7` reads `run #7`.
pub fn run_tag(run_id: &str) -> String {
    match run_id.strip_prefix("run-") {
        Some(n) if !n.is_empty() => format!("run #{n}"),
        _ => run_id.to_string(),
    }
}

/// `+14 −3` for a commit row.
pub fn commit_counts(commit: &proto::GitCommit) -> String {
    figures::lines_label(commit.added as u64, commit.removed as u64)
}

/// The sentence of a successful commit, for the notice.
pub fn committed_text(commit: &proto::GitCommit) -> String {
    format!("{} {}", commit.short, commit.subject)
}

/// The empty state of a folder that is not a repository.
pub const NO_REPO_TITLE: &str = "This folder is not a git repository";
pub const NO_REPO_TEXT: &str = "Agents work in the folder itself and Metal cannot show changes or history. Run `git init` and make a first commit to turn this on.";

/// What the sidecar says when the repository has no remote.
pub const NO_REMOTE: &str = "No remote configured";

/// One row of a split diff: the old side and the new side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitRow {
    pub left: Option<SplitCell>,
    pub right: Option<SplitCell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitCell {
    pub number: u32,
    pub text: String,
    pub kind: SplitKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitKind {
    Context,
    Added,
    Removed,
}

/// Lays the lines of a hunk side by side: context on both sides, a run of removed lines next to the
/// added lines that follow it (the shorter side is left empty). The "no newline" marker is skipped.
pub fn split_rows(lines: &[GitDiffLine]) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let mut removed: Vec<SplitCell> = Vec::new();
    let mut added: Vec<SplitCell> = Vec::new();
    fn flush(rows: &mut Vec<SplitRow>, removed: &mut Vec<SplitCell>, added: &mut Vec<SplitCell>) {
        let n = removed.len().max(added.len());
        let mut left = std::mem::take(removed).into_iter();
        let mut right = std::mem::take(added).into_iter();
        for _ in 0..n {
            rows.push(SplitRow { left: left.next(), right: right.next() });
        }
    }
    for line in lines {
        match line.kind {
            GitLineKind::Del => removed.push(SplitCell { number: line.old.unwrap_or(0), text: line.text.clone(), kind: SplitKind::Removed }),
            GitLineKind::Add => added.push(SplitCell { number: line.new.unwrap_or(0), text: line.text.clone(), kind: SplitKind::Added }),
            GitLineKind::Noeol => {}
            GitLineKind::Context => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push(SplitRow {
                    left: Some(SplitCell { number: line.old.unwrap_or(0), text: line.text.clone(), kind: SplitKind::Context }),
                    right: Some(SplitCell { number: line.new.unwrap_or(0), text: line.text.clone(), kind: SplitKind::Context }),
                });
            }
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

/// The hunks of a diff as the shared `DiffView` takes them. The "no newline" marker is dropped; the
/// hunk numbers stay the same, so a hunk of the view is the hunk of the request.
pub fn view_hunks(diff: &GitDiff) -> Vec<crate::ui::data::DiffHunk> {
    use crate::ui::data::{DiffHunk, DiffLine};
    diff.hunks
        .iter()
        .map(|h| DiffHunk {
            header: h.header.clone(),
            lines: h
                .lines
                .iter()
                .filter_map(|l| match l.kind {
                    GitLineKind::Context => Some(DiffLine::Context { old: l.old.unwrap_or(0), new: l.new.unwrap_or(0), text: l.text.clone() }),
                    GitLineKind::Add => Some(DiffLine::Added { new: l.new.unwrap_or(0), text: l.text.clone() }),
                    GitLineKind::Del => Some(DiffLine::Removed { old: l.old.unwrap_or(0), text: l.text.clone() }),
                    GitLineKind::Noeol => None,
                })
                .collect(),
        })
        .collect()
}

/// The `+3 −1` of one hunk of a diff.
pub fn hunk_counts(diff: &GitDiff, hunk: usize) -> (u32, u32) {
    diff.hunks.get(hunk).map_or((0, 0), |h| {
        h.lines.iter().fold((0, 0), |(a, r), l| match l.kind {
            GitLineKind::Add => (a + 1, r),
            GitLineKind::Del => (a, r + 1),
            _ => (a, r),
        })
    })
}

/// True when the diff's hunks can be staged or discarded one by one: it is complete and has them.
pub fn hunks_actionable(diff: &GitDiff, file: &GitFile) -> bool {
    !diff.truncated && !diff.too_large && !diff.binary && !diff.hunks.is_empty() && !file.binary && file.worktree != "?" && file.index != "A"
}

// ---- state ----------------------------------------------------------------------

/// The requests of the git half that the screen waits for.
#[derive(Clone, Debug, PartialEq)]
pub enum GitCall {
    Status(Place),
    Diff { place: Place, path: String, side: GitDiffSide },
    Write { place: Place, what: Write },
    Log { reference: String, more: bool },
    /// The commits a push would send, for its confirmation.
    PushPreview,
    Branches,
    Switch(String),
    Create(String),
    Fetch,
    Pull,
    Push,
    Pr { branch: String },
    Refresh,
}

/// The writes that answer with the status of the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    Stage,
    Unstage,
    Discard,
    Commit,
}

impl Write {
    /// What the button says while the request is on its way.
    pub fn busy_label(self) -> &'static str {
        match self {
            Write::Stage => "Staging\u{2026}",
            Write::Unstage => "Unstaging\u{2026}",
            Write::Discard => "Discarding\u{2026}",
            Write::Commit => "Committing\u{2026}",
        }
    }
}

/// The two ways to lay out a diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffMode {
    Unified,
    Split,
}

/// A notice of the Code area: an answer of git the user should read.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeNotice {
    pub id: u64,
    pub kind: NoticeKind,
    pub lead: Option<String>,
    pub text: String,
    /// A page the notice can open (the pull request).
    pub url: Option<String>,
}

/// The history of one ref as far as it was read.
#[derive(Clone, Debug)]
pub struct HeldLog {
    pub log: GitLog,
    pub loading_more: bool,
}

/// What the user must confirm before the app sends it.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    Discard(DiscardPlan),
    Fetch,
    Pull,
    /// The subjects of the commits that would be pushed, once they are known.
    Push { subjects: Option<Vec<String>> },
    Switch { name: String },
    CreateBranch,
    PullRequest { branch: String },
}

/// A value the next frame puts into one of the inputs (they need the window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputId {
    Message,
    BranchName,
    PrTitle,
    PrBody,
}

/// What the Changes and History tabs hold.
pub struct CodeState {
    /// The place whose changes are shown; the project folder at first.
    pub place: Place,
    pub statuses: HashMap<Place, GitStatus>,
    /// The path of the selected file; the first of the list when none or gone.
    pub selected: Option<String>,
    pub side_pick: Option<GitDiffSide>,
    /// The diffs of the selected file, by side, with the place and path they were asked for.
    pub diffs: HashMap<GitDiffSide, (Place, String, GitDiff)>,
    pub diff_error: Option<String>,
    pub mode: DiffMode,
    pub drafts: HashMap<Place, String>,
    pub branches: Option<GitBranches>,
    /// The branch the history shows; the current one when `None`.
    pub history_ref: Option<String>,
    pub logs: HashMap<String, HeldLog>,
    pub log_error: Option<String>,
    pub notices: Vec<CodeNotice>,
    next_notice: u64,
    pub confirm: Option<Confirm>,
    /// Values to put into inputs at the start of the next frame, and the input to focus.
    pub input_sets: Vec<(InputId, String)>,
    pub focus: Option<InputId>,
    /// The base picked in the pull request dialog.
    pub pr_base: Option<String>,
    pub pr_draft: bool,
    /// The sentence under the name box of the create dialog when the name is refused.
    pub create_error: Option<String>,
    pub create_from: Option<String>,
    pub inputs: Option<super::code_dialogs::CodeInputs>,
}

impl Default for CodeState {
    fn default() -> Self {
        Self {
            place: None,
            statuses: HashMap::new(),
            selected: None,
            side_pick: None,
            diffs: HashMap::new(),
            diff_error: None,
            mode: DiffMode::Unified,
            drafts: HashMap::new(),
            branches: None,
            history_ref: None,
            logs: HashMap::new(),
            log_error: None,
            notices: Vec::new(),
            next_notice: 1,
            confirm: None,
            input_sets: Vec::new(),
            focus: None,
            pr_base: None,
            pr_draft: false,
            create_error: None,
            create_from: None,
            inputs: None,
        }
    }
}

/// How many notices stay on screen.
const NOTICE_KEEP: usize = 4;

impl CodeState {
    /// Adds a notice; the same text twice shows once, a success replaces the earlier ones. The oldest go when there are more than four.
    pub fn notify(&mut self, kind: NoticeKind, lead: Option<&str>, text: impl Into<String>, url: Option<String>) {
        let text = text.into();
        self.notices.retain(|n| n.text != text);
        // News of what went well is superseded by the next piece of news; errors and warnings stay until dismissed.
        if kind == NoticeKind::Success {
            self.notices.retain(|n| n.kind != NoticeKind::Success);
        }
        let id = self.next_notice;
        self.next_notice += 1;
        self.notices.push(CodeNotice { id, kind, lead: lead.map(str::to_string), text, url });
        let extra = self.notices.len().saturating_sub(NOTICE_KEEP);
        self.notices.drain(..extra);
    }

    pub fn dismiss(&mut self, id: u64) {
        self.notices.retain(|n| n.id != id);
    }

    pub fn status(&self) -> Option<&GitStatus> {
        self.statuses.get(&self.place)
    }

    /// Sets an input's value at the next frame.
    pub fn set_input(&mut self, id: InputId, text: impl Into<String>) {
        self.input_sets.retain(|(i, _)| *i != id);
        self.input_sets.push((id, text.into()));
    }

    /// The held diff of the selected file's side, when it is the one asked for.
    pub fn diff_of(&self, side: GitDiffSide) -> Option<&GitDiff> {
        let selected = self.selected.as_deref()?;
        self.diffs.get(&side).filter(|(place, path, _)| *place == self.place && path == selected).map(|(_, _, d)| d)
    }

    /// Forgets what depends on the repository (after a new snapshot or a switch).
    pub fn forget_repository(&mut self) {
        self.statuses.clear();
        self.diffs.clear();
        self.diff_error = None;
        self.branches = None;
        self.logs.clear();
        self.log_error = None;
    }
}

// ---- requests --------------------------------------------------------------------

impl AppView {
    fn git_in_flight(&self, wanted: impl Fn(&GitCall) -> bool) -> bool {
        self.memory.pending.values().any(|c| matches!(c, Call::Git(g) if wanted(g)))
    }

    fn send_git(&mut self, command: Command, call: GitCall) -> bool {
        match self.request(command) {
            Some(id) => {
                self.memory.pending.insert(id, Call::Git(call));
                true
            }
            None => false,
        }
    }

    /// The write on its way for this place, if any.
    pub(in crate::view) fn write_in_flight(&self, place: &Place) -> Option<Write> {
        self.memory.pending.values().find_map(|c| match c {
            Call::Git(GitCall::Write { place: p, what }) if p == place => Some(*what),
            _ => None,
        })
    }

    /// True while a request of this kind is on its way (the header buttons show it).
    pub(in crate::view) fn remote_busy(&self) -> Option<&'static str> {
        self.memory.pending.values().find_map(|c| match c {
            Call::Git(GitCall::Fetch) => Some("Fetching\u{2026}"),
            Call::Git(GitCall::Pull) => Some("Pulling\u{2026}"),
            Call::Git(GitCall::Push) => Some("Pushing\u{2026}"),
            Call::Git(GitCall::Switch(_)) => Some("Switching\u{2026}"),
            Call::Git(GitCall::Create(_)) => Some("Creating\u{2026}"),
            Call::Git(GitCall::Pr { .. }) => Some("Opening\u{2026}"),
            _ => None,
        })
    }

    pub(in crate::view) fn request_status(&mut self, place: Place) {
        if !self.has_project || self.git_in_flight(|g| matches!(g, GitCall::Status(p) if *p == place)) {
            return;
        }
        self.send_git(Command::GitStatus { branch: place.clone() }, GitCall::Status(place));
    }

    pub(in crate::view) fn request_branches(&mut self) {
        if !self.has_project || self.git_in_flight(|g| matches!(g, GitCall::Branches)) {
            return;
        }
        self.send_git(Command::GitBranches {}, GitCall::Branches);
    }

    /// The branch whose history is on show: the one picked, else the checked-out one.
    pub(in crate::view) fn history_ref_now(&self) -> Option<String> {
        self.memory.code.history_ref.clone().or_else(|| self.memory.code.branches.as_ref().and_then(|b| b.current.clone())).or_else(|| self.git.as_ref().and_then(|g| g.branch.clone()))
    }

    pub(in crate::view) fn request_log(&mut self, reference: String, more: bool) {
        if !self.has_project || self.git_in_flight(|g| matches!(g, GitCall::Log { reference: r, .. } if *r == reference)) {
            return;
        }
        let base = self.memory.code.branches.as_ref().and_then(|b| b.branches.iter().find(|b| b.name == reference)).and_then(|b| b.base.clone());
        let cursor = if more { self.memory.code.logs.get(&reference).and_then(|l| l.log.next_cursor.clone()) } else { None };
        if more && cursor.is_none() {
            return;
        }
        if more {
            if let Some(held) = self.memory.code.logs.get_mut(&reference) {
                held.loading_more = true;
            }
        }
        self.send_git(Command::GitLog { reference: reference.clone(), base, limit: LOG_PAGE, cursor }, GitCall::Log { reference, more });
    }

    /// Asks for the diffs of the selected file, each side it has.
    pub(in crate::view) fn request_diffs(&mut self) {
        let place = self.memory.code.place.clone();
        let Some(status) = self.memory.code.statuses.get(&place) else { return };
        let Some(file) = selected_file(&status.files, self.memory.code.selected.as_deref()) else {
            self.memory.code.diffs.clear();
            return;
        };
        let (path, sides) = (file.path.clone(), sides_of(file));
        self.memory.code.diffs.retain(|side, _| sides.contains(side));
        for side in sides {
            if self.git_in_flight(|g| matches!(g, GitCall::Diff { place: p, path: pa, side: s } if *p == place && *pa == path && *s == side)) {
                continue;
            }
            self.send_git(
                Command::GitDiff { branch: place.clone(), path: path.clone(), side, commit: None, context: 3 },
                GitCall::Diff { place: place.clone(), path: path.clone(), side },
            );
        }
    }

    /// Asks for what the open tab of the Code area shows. Called when the area opens, when a tab or
    /// a place is picked, and when `git.updated` names the place.
    pub(in crate::view) fn code_tab_opened(&mut self) {
        match self.memory.code_tab {
            CodeTab::Changes => {
                self.request_status(self.memory.code.place.clone());
                self.request_branches();
            }
            CodeTab::History => {
                self.request_branches();
                if let Some(reference) = self.history_ref_now() {
                    self.request_log(reference, false);
                }
            }
            CodeTab::Worktrees => {
                self.refresh_worktrees();
                self.request_branches();
            }
            CodeTab::Report => {
                self.request_lines_report();
                self.request_branches();
            }
        }
    }

    /// `git.updated` named these places: ask again for the one on screen.
    pub(in crate::view) fn git_changed(&mut self, changed: &[Option<String>]) {
        if self.route != Route::Code || changed.is_empty() {
            return;
        }
        match self.memory.code_tab {
            CodeTab::Changes if changed.contains(&self.memory.code.place) => self.request_status(self.memory.code.place.clone()),
            CodeTab::History => {
                if changed.contains(&None) || changed.iter().any(|c| c.is_some() && *c == self.history_ref_now()) {
                    self.request_branches();
                    if let Some(reference) = self.history_ref_now() {
                        self.request_log(reference, false);
                    }
                }
            }
            _ => {}
        }
        if changed.contains(&None) {
            self.request_branches();
        }
    }

    /// The Code area came into view: ask the sidecar to look at git now, then for what the tab shows.
    pub(in crate::view) fn code_screen_opened(&mut self) {
        if self.has_project {
            self.send_git(Command::GitRefresh {}, GitCall::Refresh);
        }
        self.code_tab_opened();
    }

    /// A new snapshot: what was known about the repository may be from another sidecar.
    pub(in crate::view) fn code_snapshot(&mut self) {
        self.memory.code.forget_repository();
        if self.route == Route::Code {
            self.code_tab_opened();
        }
    }

    // ---- places and files ----

    pub(in crate::view) fn select_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.memory.code.place == place {
            return;
        }
        // The commit message is kept for each place until it is committed.
        let old = self.memory.code.place.clone();
        if let Some(inputs) = &self.memory.code.inputs {
            let text = inputs.message.read(cx).value().to_string();
            if text.trim().is_empty() {
                self.memory.code.drafts.remove(&old);
            } else {
                self.memory.code.drafts.insert(old, text);
            }
        }
        let draft = self.memory.code.drafts.get(&place).cloned().unwrap_or_default();
        self.memory.code.set_input(InputId::Message, draft);
        self.memory.code.place = place.clone();
        self.memory.code.selected = None;
        self.memory.code.side_pick = None;
        self.memory.code.diffs.clear();
        self.memory.code.diff_error = None;
        self.request_status(place);
        cx.notify();
    }

    pub(in crate::view) fn select_file(&mut self, path: String, cx: &mut Context<Self>) {
        if self.memory.code.selected.as_deref() == Some(path.as_str()) {
            return;
        }
        self.memory.code.selected = Some(path);
        self.memory.code.side_pick = None;
        self.memory.code.diffs.clear();
        self.memory.code.diff_error = None;
        self.request_diffs();
        cx.notify();
    }

    pub(in crate::view) fn pick_side(&mut self, side: GitDiffSide, cx: &mut Context<Self>) {
        self.memory.code.side_pick = Some(side);
        cx.notify();
    }

    pub(in crate::view) fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.memory.code.mode = mode;
        cx.notify();
    }

    // ---- stage, unstage, commit ----

    fn write_items(&mut self, what: Write, items: Vec<GitItem>, cx: &mut Context<Self>) {
        let place = self.memory.code.place.clone();
        let allowed = self.memory.code.status().is_some_and(|s| s.can_write);
        if items.is_empty() || !allowed || self.write_in_flight(&place).is_some() {
            return;
        }
        let command = match what {
            Write::Stage => Command::GitStage { branch: place.clone(), items },
            Write::Unstage => Command::GitUnstage { branch: place.clone(), items },
            Write::Discard => Command::GitDiscard { branch: place.clone(), items },
            Write::Commit => return,
        };
        self.send_git(command, GitCall::Write { place, what });
        cx.notify();
    }

    /// A click on a file's checkbox: staged files are unstaged, anything else is staged whole.
    pub(in crate::view) fn toggle_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(file) = self.memory.code.status().and_then(|s| s.files.iter().find(|f| f.path == path)) else { return };
        let what = if check_state(file) == CheckState::On { Write::Unstage } else { Write::Stage };
        self.write_items(what, vec![file_item(path)], cx);
    }

    pub(in crate::view) fn stage_all(&mut self, cx: &mut Context<Self>) {
        let items = self.memory.code.status().map(|s| stage_all_items(&s.files)).unwrap_or_default();
        self.write_items(Write::Stage, items, cx);
    }

    pub(in crate::view) fn stage_hunk(&mut self, path: String, hunk: u32, hash: String, cx: &mut Context<Self>) {
        self.write_items(Write::Stage, vec![hunk_item(&path, hunk, &hash)], cx);
    }

    pub(in crate::view) fn unstage_hunk(&mut self, path: String, hunk: u32, hash: String, cx: &mut Context<Self>) {
        self.write_items(Write::Unstage, vec![hunk_item(&path, hunk, &hash)], cx);
    }

    /// Commit (⌘↵ in the message box too): needs a message and something staged.
    pub(in crate::view) fn commit(&mut self, cx: &mut Context<Self>) {
        let place = self.memory.code.place.clone();
        let Some(inputs) = &self.memory.code.inputs else { return };
        let message = inputs.message.read(cx).value().to_string();
        let ready = self.memory.code.status().is_some_and(|s| s.can_write && staged_count(&s.files) > 0);
        if message.trim().is_empty() || !ready || self.write_in_flight(&place).is_some() {
            return;
        }
        self.send_git(Command::GitCommit { branch: place.clone(), message: message.trim_end().to_string() }, GitCall::Write { place, what: Write::Commit });
        cx.notify();
    }

    // ---- discard ----

    pub(in crate::view) fn ask_discard_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let place = self.memory.code.place.clone();
        let Some(status) = self.memory.code.status() else { return };
        if !status.can_write {
            return;
        }
        let files: Vec<&GitFile> = paths.iter().filter_map(|p| status.files.iter().find(|f| f.path == *p)).collect();
        if files.is_empty() {
            return;
        }
        let plan = plan_discard_files(&place, &files);
        self.memory.code.confirm = Some(Confirm::Discard(plan));
        cx.notify();
    }

    pub(in crate::view) fn ask_discard_all(&mut self, cx: &mut Context<Self>) {
        let paths = self.memory.code.status().map(|s| s.files.iter().map(|f| f.path.clone()).collect()).unwrap_or_default();
        self.ask_discard_files(paths, cx);
    }

    pub(in crate::view) fn ask_discard_hunk(&mut self, path: String, hunk: u32, cx: &mut Context<Self>) {
        let place = self.memory.code.place.clone();
        let Some(status) = self.memory.code.status() else { return };
        let Some(file) = status.files.iter().find(|f| f.path == path) else { return };
        let Some(diff) = self.memory.code.diff_of(GitDiffSide::Unstaged) else { return };
        let plan = plan_discard_hunk(&place, file, hunk, &diff.hash, hunk_counts(diff, hunk as usize));
        self.memory.code.confirm = Some(Confirm::Discard(plan));
        cx.notify();
    }

    pub(in crate::view) fn confirm_discard(&mut self, cx: &mut Context<Self>) {
        let Some(Confirm::Discard(plan)) = self.memory.code.confirm.take() else { return };
        if self.memory.code.place == plan.place {
            self.write_items(Write::Discard, plan.items, cx);
        }
        cx.notify();
    }

    pub(in crate::view) fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = None;
        self.memory.code.create_error = None;
        cx.notify();
    }

    // ---- branches and the remote ----

    /// The names of the agents open in the project folder, from its last status.
    fn folder_agents(&self) -> Vec<String> {
        self.memory.code.statuses.get(&None).map(|s| s.working_agents.iter().map(|a| a.name.clone()).collect()).unwrap_or_default()
    }

    fn folder_dirty(&self) -> usize {
        let counted = self.memory.code.statuses.get(&None).map_or(0, |s| s.files.len());
        counted.max(self.git.as_ref().map_or(0, |g| g.dirty as usize))
    }

    pub(in crate::view) fn ask_switch(&mut self, name: String, cx: &mut Context<Self>) {
        if self.remote_busy().is_some() || self.git.as_ref().is_some_and(|g| g.branch.as_deref() == Some(name.as_str())) {
            return;
        }
        if switch_warning(&self.folder_agents(), self.folder_dirty()).is_some() {
            self.memory.code.confirm = Some(Confirm::Switch { name });
            cx.notify();
        } else {
            self.do_switch(name, cx);
        }
    }

    pub(in crate::view) fn do_switch(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.code.confirm = None;
        self.send_git(Command::GitSwitch { name: name.clone() }, GitCall::Switch(name));
        cx.notify();
    }

    pub(in crate::view) fn open_create_branch(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = Some(Confirm::CreateBranch);
        self.memory.code.create_error = None;
        self.memory.code.create_from = None;
        self.memory.code.set_input(InputId::BranchName, "");
        self.memory.code.focus = Some(InputId::BranchName);
        cx.notify();
    }

    pub(in crate::view) fn do_create_branch(&mut self, cx: &mut Context<Self>) {
        let Some(inputs) = &self.memory.code.inputs else { return };
        let name = inputs.branch_name.read(cx).value().trim().to_string();
        if let Some(problem) = branch_name_problem(&name) {
            self.memory.code.create_error = Some(problem);
            cx.notify();
            return;
        }
        let from = self.memory.code.create_from.clone();
        self.memory.code.confirm = None;
        self.memory.code.create_error = None;
        self.send_git(Command::GitBranchCreate { name: name.clone(), from }, GitCall::Create(name));
        cx.notify();
    }

    pub(in crate::view) fn ask_fetch(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = Some(Confirm::Fetch);
        cx.notify();
    }

    pub(in crate::view) fn do_fetch(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = None;
        self.send_git(Command::GitFetch {}, GitCall::Fetch);
        cx.notify();
    }

    pub(in crate::view) fn ask_pull(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = Some(Confirm::Pull);
        cx.notify();
    }

    pub(in crate::view) fn do_pull(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = None;
        self.send_git(Command::GitPull {}, GitCall::Pull);
        cx.notify();
    }

    /// Push asks first; the commits it would send are read for the question.
    pub(in crate::view) fn ask_push(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = Some(Confirm::Push { subjects: None });
        if let Some(summary) = self.git.clone() {
            if let (Some(branch), Some(upstream)) = (summary.branch.clone(), summary.upstream.clone()) {
                self.send_git(Command::GitLog { reference: branch, base: Some(upstream), limit: 3, cursor: None }, GitCall::PushPreview);
            } else {
                self.memory.code.confirm = Some(Confirm::Push { subjects: Some(Vec::new()) });
            }
        }
        cx.notify();
    }

    pub(in crate::view) fn do_push(&mut self, cx: &mut Context<Self>) {
        self.memory.code.confirm = None;
        self.send_git(Command::GitPush { branch: None }, GitCall::Push);
        cx.notify();
    }

    /// "Open pull request" of the branch on show in the history.
    pub(in crate::view) fn open_pull_request(&mut self, branch: String, cx: &mut Context<Self>) {
        let branches = self.memory.code.branches.as_ref().map(|b| b.branches.clone()).unwrap_or_default();
        let base = pr_base(&branch, &branches);
        let title = self
            .memory
            .code
            .logs
            .get(&branch)
            .and_then(|l| l.log.commits.first())
            .map(|c| c.subject.clone())
            .or_else(|| branches.iter().find(|b| b.name == branch).map(|b| b.last_commit.subject.clone()))
            .unwrap_or_else(|| branch.clone());
        self.memory.code.pr_base = base;
        self.memory.code.pr_draft = false;
        self.memory.code.set_input(InputId::PrTitle, title);
        self.memory.code.set_input(InputId::PrBody, "");
        self.memory.code.focus = Some(InputId::PrTitle);
        self.memory.code.confirm = Some(Confirm::PullRequest { branch });
        cx.notify();
    }

    pub(in crate::view) fn submit_pull_request(&mut self, cx: &mut Context<Self>) {
        let Some(Confirm::PullRequest { branch }) = self.memory.code.confirm.clone() else { return };
        let Some(inputs) = &self.memory.code.inputs else { return };
        let title = inputs.pr_title.read(cx).value().trim().to_string();
        let body = inputs.pr_body.read(cx).value().to_string();
        let (Some(base), false) = (self.memory.code.pr_base.clone(), title.is_empty()) else { return };
        let draft = self.memory.code.pr_draft;
        self.memory.code.confirm = None;
        self.send_git(Command::GitPr { branch: branch.clone(), base, title, body, draft }, GitCall::Pr { branch });
        cx.notify();
    }

    pub(in crate::view) fn select_history_ref(&mut self, name: String, cx: &mut Context<Self>) {
        self.memory.code.history_ref = Some(name.clone());
        if !self.memory.code.logs.contains_key(&name) {
            self.request_log(name, false);
        }
        cx.notify();
    }

    pub(in crate::view) fn set_pr_base(&mut self, base: String, cx: &mut Context<Self>) {
        self.memory.code.pr_base = Some(base);
        cx.notify();
    }

    pub(in crate::view) fn set_pr_draft(&mut self, draft: bool, cx: &mut Context<Self>) {
        self.memory.code.pr_draft = draft;
        cx.notify();
    }

    pub(in crate::view) fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        cx.open_url(&url);
    }

    // ---- answers ----

    /// The answer to one of the git requests.
    pub(in crate::view) fn finish_git_call(&mut self, call: GitCall, response: proto::Response) {
        if !response.ok {
            let error = response.error.unwrap_or_else(|| "The request failed.".into());
            self.git_failed(call, error);
            return;
        }
        match call {
            GitCall::Status(place) => {
                if let Some(status) = decode::<GitStatus>(response.result, &mut self.memory.code) {
                    self.take_status(place, status);
                }
            }
            GitCall::Diff { place, path, side } => {
                if let Some(diff) = decode::<GitDiff>(response.result, &mut self.memory.code) {
                    let current = self.memory.code.place == place && self.memory.code.selected_or_first_is(&path);
                    if current {
                        self.memory.code.diff_error = None;
                        self.memory.code.diffs.insert(side, (place, path, diff));
                    }
                }
            }
            GitCall::Write { place, what } => match what {
                Write::Stage | Write::Unstage => {
                    if let Some(status) = decode::<GitStatus>(response.result, &mut self.memory.code) {
                        self.take_status(place, status);
                    }
                }
                Write::Discard => {
                    if let Some(done) = decode::<GitDiscarded>(response.result, &mut self.memory.code) {
                        for failure in &done.failed {
                            self.memory.code.notify(NoticeKind::Error, Some(&format!("{}:", failure.path)), failure.error.clone(), None);
                        }
                        self.take_status(place, done.status);
                    }
                }
                Write::Commit => {
                    if let Some(done) = decode::<GitCommitted>(response.result, &mut self.memory.code) {
                        self.memory.code.drafts.remove(&place);
                        if self.memory.code.place == place {
                            self.memory.code.set_input(InputId::Message, "");
                        }
                        self.memory.code.notify(NoticeKind::Success, Some("Committed"), committed_text(&done.commit), None);
                        self.take_status(place, done.status);
                    }
                }
            },
            GitCall::Log { reference, more } => {
                if let Some(log) = decode::<GitLog>(response.result, &mut self.memory.code) {
                    self.memory.code.log_error = None;
                    match (self.memory.code.logs.get_mut(&reference), more) {
                        (Some(held), true) => {
                            held.log.commits.extend(log.commits);
                            held.log.next_cursor = log.next_cursor;
                            held.log.head = log.head;
                            held.loading_more = false;
                        }
                        _ => {
                            self.memory.code.logs.insert(reference, HeldLog { log, loading_more: false });
                        }
                    }
                }
            }
            GitCall::PushPreview => {
                if let Some(log) = decode::<GitLog>(response.result, &mut self.memory.code) {
                    if let Some(Confirm::Push { subjects }) = self.memory.code.confirm.as_mut() {
                        *subjects = Some(log.commits.into_iter().map(|c| c.subject).collect());
                    }
                }
            }
            GitCall::Branches => {
                if let Some(branches) = decode::<GitBranches>(response.result, &mut self.memory.code) {
                    self.memory.code.branches = Some(branches);
                    // A history that waited for the current branch can start now.
                    if self.memory.code_tab == CodeTab::History && self.route == Route::Code {
                        if let Some(reference) = self.history_ref_now() {
                            if !self.memory.code.logs.contains_key(&reference) {
                                self.request_log(reference, false);
                            }
                        }
                    }
                }
            }
            GitCall::Switch(name) => {
                if let Some(done) = decode::<GitSummaryResult>(response.result, &mut self.memory.code) {
                    self.git = Some(done.summary);
                    self.memory.code.history_ref = None;
                    self.memory.code.notify(NoticeKind::Success, Some("Switched"), format!("The project folder is on {name}."), None);
                    self.repository_moved();
                }
            }
            GitCall::Create(name) => {
                if let Some(done) = decode::<GitSummaryResult>(response.result, &mut self.memory.code) {
                    self.git = Some(done.summary);
                    self.memory.code.history_ref = None;
                    self.memory.code.notify(NoticeKind::Success, Some("Created"), format!("{name} was created and the project folder is on it."), None);
                    self.repository_moved();
                }
            }
            GitCall::Fetch => {
                if let Some(done) = decode::<GitSummaryResult>(response.result, &mut self.memory.code) {
                    let remote = remote_name(&done.summary);
                    self.git = Some(done.summary);
                    self.memory.code.notify(NoticeKind::Success, Some("Fetched"), format!("{remote} is up to date as of now."), None);
                    self.repository_moved();
                }
            }
            GitCall::Pull => {
                if let Some(done) = decode::<GitPulled>(response.result, &mut self.memory.code) {
                    let text = match done.outcome {
                        GitPullOutcome::UpToDate => "Already up to date.".to_string(),
                        GitPullOutcome::FastForward => format!("Brought in {}.", plural(done.commits as usize, "commit", "commits")),
                    };
                    self.git = Some(done.summary);
                    self.memory.code.notify(NoticeKind::Success, Some("Pulled"), text, None);
                    self.repository_moved();
                }
            }
            GitCall::Push => {
                if let Some(done) = decode::<GitPushed>(response.result, &mut self.memory.code) {
                    let mut text = format!("{} to {}.", plural(done.pushed as usize, "commit was sent", "commits were sent"), done.upstream);
                    if done.set_upstream {
                        text.push_str(&format!(" {} now follows it.", done.upstream.rsplit('/').next().unwrap_or("The branch")));
                    }
                    self.git = Some(done.summary);
                    self.memory.code.notify(NoticeKind::Success, Some("Pushed"), text, None);
                    self.repository_moved();
                }
            }
            GitCall::Pr { branch } => {
                if let Some(pr) = decode::<GitPullRequest>(response.result, &mut self.memory.code) {
                    let text = if pr.existed { format!("{branch} already has a pull request: {}", pr.url) } else { format!("{branch}: {}", pr.url) };
                    let lead = if pr.existed { "Pull request exists" } else { "Pull request opened" };
                    self.memory.code.notify(NoticeKind::Success, Some(lead), text, Some(pr.url));
                    if pr.pushed {
                        self.request_branches();
                    }
                }
            }
            GitCall::Refresh => {}
        }
    }

    /// Stores a status; for the place on screen the selection and the diffs follow.
    fn take_status(&mut self, place: Place, status: GitStatus) {
        self.memory.code.statuses.insert(place.clone(), status);
        if self.memory.code.place != place {
            return;
        }
        let Some(status) = self.memory.code.statuses.get(&place) else { return };
        let keep = self.memory.code.selected.as_ref().is_some_and(|p| status.files.iter().any(|f| f.path == *p));
        if !keep {
            self.memory.code.selected = status.files.first().map(|f| f.path.clone());
            self.memory.code.side_pick = None;
            self.memory.code.diffs.clear();
            self.memory.code.diff_error = None;
        }
        self.request_diffs();
    }

    /// The branch or its remote state changed: what was read about it is old.
    fn repository_moved(&mut self) {
        self.memory.code.diffs.clear();
        self.request_branches();
        if self.route == Route::Code {
            self.code_tab_opened();
        }
    }

    fn git_failed(&mut self, call: GitCall, error: String) {
        let kind = error_kind(&error);
        match &call {
            GitCall::Diff { .. } => self.memory.code.diff_error = Some(error),
            GitCall::Log { reference, .. } => {
                if let Some(held) = self.memory.code.logs.get_mut(reference) {
                    held.loading_more = false;
                }
                self.memory.code.log_error = Some(error);
            }
            GitCall::PushPreview => {
                if let Some(Confirm::Push { subjects }) = self.memory.code.confirm.as_mut() {
                    *subjects = Some(Vec::new());
                }
            }
            // Asking git to look again is not worth a notice.
            GitCall::Refresh => {}
            _ => self.memory.code.notify(kind, None, error, None),
        }
        // A refused or failed write leaves the view as it was and asks for the truth again.
        match call {
            GitCall::Write { place, .. } => self.request_status(place),
            GitCall::Switch(_) | GitCall::Create(_) | GitCall::Pull | GitCall::Push | GitCall::Fetch => {
                self.request_status(self.memory.code.place.clone());
            }
            _ => {}
        }
    }
}

impl CodeState {
    /// True when `path` is the file on screen (the selected one, or the first when none is selected).
    fn selected_or_first_is(&self, path: &str) -> bool {
        match (&self.selected, self.status().and_then(|s| s.files.first())) {
            (Some(selected), _) => selected == path,
            (None, Some(first)) => first.path == path,
            (None, None) => false,
        }
    }
}

/// Decodes an answer; an answer that cannot be read becomes a notice.
fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value, code: &mut CodeState) -> Option<T> {
    match serde_json::from_value::<T>(value) {
        Ok(v) => Some(v),
        Err(error) => {
            code.notify(NoticeKind::Error, None, format!("The sidecar answered with something Metal could not read: {error}"), None);
            None
        }
    }
}

/// Why a branch name is refused before it is sent, or `None` when it may be. The sidecar checks it
/// again with git's own rules.
pub fn branch_name_problem(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Give the branch a name.".into());
    }
    if name.starts_with("metal/") {
        return Some("Names starting with metal/ are reserved for the branches of agents.".into());
    }
    if name.starts_with('-') || name.starts_with('/') || name.ends_with('/') || name.ends_with('.') || name.ends_with(".lock") || name.contains("..") || name.contains("//") || name.contains("@{") {
        return Some("That is not a valid branch name.".into());
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')) {
        return Some("A branch name cannot contain spaces or any of ~ ^ : ? * [ \\.".into());
    }
    None
}

/// Keeps the author of a commit for the History table: an agent's name, or `You`.
pub fn author_of(commit: &proto::GitCommit) -> (String, bool) {
    match (commit.author_kind, &commit.agent_name) {
        (GitAuthorKind::Agent, Some(name)) => (name.clone(), true),
        (GitAuthorKind::Agent, None) => (commit.author.clone(), false),
        (GitAuthorKind::User, _) => ("You".to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Confirm, DiffMode, error_kind, write_reason, commit_time, hunk_item, GitCall, LetterTone, SplitKind, Write, agents_warning, author_of, branch_name_problem, branch_row_meta, branch_subtitle, check_state, chip_parts, chip_text, commit_counts,
        discard_line, discard_summary, file_counts, hunk_counts, hunks_actionable, is_agent_branch, letter_tone, names_sentence, plan_discard_files, plan_discard_hunk, pr_base, pr_needs_push,
        pull_button, pull_text, push_button, push_text, run_tag, selected_file, side_for, sides_of, split_rows, stage_all_items, staged_count, staged_footer, status_letter, sum_lines,
        switch_warning, view_hunks, CodeState,
    };
    use crate::ui::forms::CheckState;
    use crate::ui::data::DiffLine;
    use core::prelude::v1::test;
    use metal_protocol::{
        GitAuthorKind, GitBranch, GitCommit, GitDiff, GitDiffLine, GitDiffSide, GitFile, GitHunk, GitLastCommit, GitLineKind, GitLinesCount, GitOperation, GitSummary,
    };

    fn file(path: &str, index: &str, worktree: &str, added: u32, removed: u32) -> GitFile {
        GitFile { path: path.into(), old_path: None, index: index.into(), worktree: worktree.into(), added, removed, binary: false, agents: vec![] }
    }

    fn summary() -> GitSummary {
        GitSummary {
            repo: true,
            reason: None,
            branch: Some("main".into()),
            detached: false,
            head: Some("3b1f6c0".into()),
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 0,
            remote: Some("origin".into()),
            dirty: 3,
            staged: 2,
            operation: None,
            fetched_at: None,
            gh_installed: true,
        }
    }

    fn branch(name: &str) -> GitBranch {
        GitBranch {
            name: name.into(),
            current: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            ahead_of_base: None,
            base: None,
            agent_id: None,
            agent_name: None,
            worktree_path: None,
            in_use: false,
            last_commit: GitLastCommit { short: "a41c9e2".into(), subject: "Add TTL jitter".into(), time: "2026-12-07T22:07:00.000+01:00".into() },
            lines: None::<GitLinesCount>,
        }
    }

    fn agent_branch(name: &str, in_use: bool, ahead: u32) -> GitBranch {
        GitBranch { base: Some("main".into()), ahead_of_base: Some(ahead), agent_id: Some("a7.6".into()), agent_name: Some("Developer #2".into()), in_use, ..branch(name) }
    }

    fn line(kind: GitLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> GitDiffLine {
        GitDiffLine { kind, old, new, text: text.into() }
    }

    #[test]
    fn the_checkbox_and_the_letter_follow_the_index_and_the_working_tree() {
        assert_eq!(check_state(&file("a", "M", "", 1, 0)), CheckState::On);
        assert_eq!(check_state(&file("a", "M", "M", 1, 0)), CheckState::Some);
        assert_eq!(check_state(&file("a", "", "M", 1, 0)), CheckState::Off);
        assert_eq!(check_state(&file("a", "", "?", 1, 0)), CheckState::Off);
        assert_eq!(status_letter(&file("a", "M", "", 1, 0)), 'M');
        assert_eq!(status_letter(&file("a", "A", "M", 1, 0)), 'M');
        assert_eq!(status_letter(&file("a", "", "?", 1, 0)), '?');
        assert_eq!(status_letter(&file("a", "D", "", 0, 3)), 'D');
        assert_eq!(letter_tone('?'), LetterTone::Added);
        assert_eq!(letter_tone('A'), LetterTone::Added);
        assert_eq!(letter_tone('D'), LetterTone::Removed);
        assert_eq!(letter_tone('M'), LetterTone::Changed);
        assert_eq!(letter_tone('U'), LetterTone::Conflict);
    }

    #[test]
    fn the_footer_counts_staged_files_and_the_hunks_of_the_selected_one() {
        let files = [file("Cargo.toml", "M", "", 1, 0), file("docs/api.md", "", "M", 3, 1), file("src/http/mod.rs", "M", "M", 10, 2)];
        assert_eq!(staged_count(&files), 2);
        assert_eq!(staged_footer(2, Some(1)), "2 files, 1 hunk staged \u{b7} as you");
        assert_eq!(staged_footer(2, Some(3)), "2 files, 3 hunks staged \u{b7} as you");
        assert_eq!(staged_footer(1, None), "1 file staged \u{b7} as you");
        assert_eq!(staged_footer(1, Some(0)), "1 file staged \u{b7} as you");
        assert_eq!(staged_footer(0, None), "Nothing staged \u{b7} as you");
        assert_eq!(stage_all_items(&files).iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["docs/api.md", "src/http/mod.rs"]);
        assert_eq!(sum_lines(&files), (14, 3));
    }

    #[test]
    fn file_rows_show_only_the_side_that_has_lines() {
        assert_eq!(file_counts(&file("a", "", "M", 8, 2)), "+8 \u{2212}2");
        assert_eq!(file_counts(&file("a", "M", "", 1, 0)), "+1");
        assert_eq!(file_counts(&file("a", "D", "", 0, 4)), "\u{2212}4");
        assert_eq!(file_counts(&file("a", "", "M", 0, 0)), "");
        let mut binary = file("logo.png", "", "?", 0, 0);
        binary.binary = true;
        assert_eq!(file_counts(&binary), "binary");
    }

    #[test]
    fn the_selection_and_the_side_follow_what_the_file_has() {
        let files = [file("a", "M", "", 1, 0), file("b", "M", "M", 1, 0)];
        assert_eq!(selected_file(&files, Some("b")).map(|f| f.path.as_str()), Some("b"));
        assert_eq!(selected_file(&files, Some("gone")).map(|f| f.path.as_str()), Some("a"));
        assert_eq!(selected_file(&[], Some("b")).map(|f| f.path.as_str()), None);
        assert_eq!(side_for(&files[0], None), GitDiffSide::Staged);
        assert_eq!(side_for(&files[1], None), GitDiffSide::Unstaged);
        assert_eq!(side_for(&files[1], Some(GitDiffSide::Staged)), GitDiffSide::Staged);
        // A side the file does not have falls back.
        assert_eq!(side_for(&files[0], Some(GitDiffSide::Unstaged)), GitDiffSide::Staged);
        assert_eq!(sides_of(&files[1]), [GitDiffSide::Unstaged, GitDiffSide::Staged]);
        assert_eq!(sides_of(&files[0]), [GitDiffSide::Staged]);
    }

    #[test]
    fn the_discard_dialog_lists_every_path_and_says_untracked_files_are_deleted() {
        let tracked = file("docs/api.md", "", "M", 3, 1);
        let new = file("notes.txt", "", "?", 12, 0);
        assert_eq!(discard_line(&tracked, None), "docs/api.md (+3 \u{2212}1)");
        assert_eq!(discard_line(&new, None), "notes.txt (new file, 12 lines, deleted)");
        let mut one_line = new.clone();
        one_line.added = 1;
        assert_eq!(discard_line(&one_line, None), "notes.txt (new file, 1 line, deleted)");
        let mut binary = file("logo.png", "", "?", 0, 0);
        binary.binary = true;
        assert_eq!(discard_line(&binary, None), "logo.png (new file, binary, deleted)");
        let plan = plan_discard_files(&None, &[&tracked, &new]);
        assert_eq!(discard_summary(&plan), "You will lose: docs/api.md (+3 \u{2212}1), notes.txt (new file, 12 lines, deleted)");
        assert!(plan.deletes);
        assert_eq!(plan.title, "Discard the changes to 2 files?");
        assert_eq!(plan.items.len(), 2);
        let single = plan_discard_files(&Some("metal/run-6/developer-3".into()), &[&tracked]);
        assert_eq!(single.title, "Discard the changes to docs/api.md?");
        assert!(!single.deletes);
        assert_eq!(single.place.as_deref(), Some("metal/run-6/developer-3"));
        let hunk = plan_discard_hunk(&None, &tracked, 1, "9c1e5b7a40d2", (2, 0));
        assert_eq!(hunk.lines, ["docs/api.md, hunk 2 of the unstaged changes (+2 \u{2212}0)"]);
        assert_eq!(hunk.items[0].hunk, Some(1));
        assert_eq!(hunk.items[0].diff_hash.as_deref(), Some("9c1e5b7a40d2"));
        assert_eq!(hunk.title, "Discard hunk 2 of docs/api.md?");
        // A file added to the index and not committed goes too.
        assert_eq!(discard_line(&file("new.rs", "A", "", 5, 0), None), "new.rs (new file, 5 lines, deleted)");
    }

    #[test]
    fn switching_asks_when_agents_work_in_the_folder_or_files_are_uncommitted() {
        let agents = vec!["Master".to_string(), "Leader #1".to_string()];
        assert_eq!(names_sentence(&agents), "Master and Leader #1");
        assert_eq!(names_sentence(&["A".into(), "B".into(), "C".into()]), "A, B and C");
        assert_eq!(agents_warning(&agents).as_deref(), Some("Master and Leader #1 work in this folder. Their files change under them when you switch."));
        assert_eq!(agents_warning(&["Master".to_string()]).as_deref(), Some("Master works in this folder. Its files change under it when you switch."));
        assert_eq!(agents_warning(&[]), None);
        assert_eq!(switch_warning(&[], 0), None);
        assert!(switch_warning(&agents, 0).unwrap().starts_with("Master and Leader #1 work in this folder."));
        let dirty = switch_warning(&[], 3).unwrap();
        assert!(dirty.starts_with("3 files are uncommitted.") && dirty.contains("git refuses"));
        assert!(switch_warning(&[], 1).unwrap().starts_with("1 file is uncommitted."));
    }

    #[test]
    fn the_chip_reads_for_every_state_of_the_summary() {
        let mut s = summary();
        assert_eq!(chip_text(&s).as_deref(), Some("main  \u{2191}2 \u{2193}0 origin"));
        s.upstream = None;
        assert_eq!(chip_parts(&s), Some(("main".into(), "\u{2191}\u{2014} \u{2193}\u{2014} origin".into())));
        s.remote = None;
        assert_eq!(chip_text(&s).as_deref(), Some("main"));
        s.detached = true;
        s.branch = None;
        assert_eq!(chip_text(&s).as_deref(), Some("HEAD 3b1f6c0 (detached)"));
        s.repo = false;
        assert_eq!(chip_text(&s), None);
        let mut behind = summary();
        behind.behind = 1;
        behind.ahead = 0;
        assert_eq!(chip_text(&behind).as_deref(), Some("main  \u{2191}0 \u{2193}1 origin"));
    }

    #[test]
    fn push_and_pull_say_when_they_are_off() {
        let mut s = summary();
        assert_eq!(push_button(&s), ("Push 2".to_string(), None));
        assert_eq!(pull_button(&s), ("Pull".to_string(), None));
        s.ahead = 0;
        s.behind = 3;
        assert_eq!(push_button(&s).1.as_deref(), Some("Nothing to push: the branch is level with its upstream."));
        assert_eq!(pull_button(&s), ("Pull 3".to_string(), None));
        s.upstream = None;
        // No upstream: a push creates it, a pull has nothing to pull.
        assert_eq!(push_button(&s), ("Push".to_string(), None));
        assert_eq!(pull_button(&s).1.as_deref(), Some("main has no upstream branch to pull from."));
        s.detached = true;
        assert_eq!(push_button(&s).1.as_deref(), Some("HEAD is detached. Switch to a branch to push."));
        assert_eq!(pull_button(&s).1.as_deref(), Some("HEAD is detached. Switch to a branch to pull."));
        let mut merging = summary();
        merging.operation = Some(GitOperation::Merge);
        assert_eq!(push_button(&merging).1.as_deref(), Some("A merge is in progress. Finish or abort it in a terminal first."));
    }

    #[test]
    fn the_remote_confirmations_say_what_will_happen() {
        let s = summary();
        let (title, lines) = push_text(&s, Some(&["Add TTL jitter".to_string(), "RedisStore: INCR + EXPIRE".to_string()]));
        assert_eq!(title, "Push 2 commits to origin/main?");
        assert_eq!(lines[0], "\u{2022} Add TTL jitter");
        assert_eq!(lines[1], "\u{2022} RedisStore: INCR + EXPIRE");
        assert!(lines[2].starts_with("Sends the commits to origin") && lines[2].contains("never forces a push"));
        let mut many = summary();
        many.ahead = 5;
        let subjects: Vec<String> = (1..=3).map(|n| format!("c{n}")).collect();
        let (_, lines) = push_text(&many, Some(&subjects));
        assert!(lines.contains(&"\u{2022} and 2 more".to_string()));
        let mut first = summary();
        first.upstream = None;
        first.ahead = 0;
        let (title, lines) = push_text(&first, Some(&[]));
        assert_eq!(title, "Push main to origin?");
        assert!(lines[0].contains("creates origin/main") || lines[0].contains("This creates origin/main"));
        let (title, body) = pull_text(&summary(), &["Master".to_string()]);
        assert_eq!(title, "Pull origin/main into main?");
        assert!(body.contains("Fast-forward only") && body.contains("never merges, rebases or forces"));
        assert!(body.ends_with("Master works in this folder. Its files change under it when you pull."));
        let (title, body) = super::fetch_text(&summary());
        assert_eq!(title, "Fetch from origin?");
        assert!(body.contains("does not change your files"));
    }

    #[test]
    fn history_rows_say_who_and_how_far() {
        let live = agent_branch("metal/run-7/developer-2", true, 5);
        assert_eq!(branch_row_meta(&live), "Developer #2 \u{b7} +5 on main");
        assert_eq!(branch_subtitle(&live), "5 commits ahead of main \u{b7} worktree in use by Developer #2");
        let stopped = agent_branch("metal/run-6/developer-3", false, 2);
        assert_eq!(branch_row_meta(&stopped), "Developer #2 \u{b7} +2 \u{b7} not merged");
        assert_eq!(branch_subtitle(&stopped), "2 commits ahead of main");
        let merged = agent_branch("metal/run-5/developer-1", false, 0);
        assert_eq!(branch_row_meta(&merged), "Developer #2 \u{b7} merged");
        let mut main = branch("main");
        main.upstream = Some("origin/main".into());
        main.ahead = 2;
        assert_eq!(branch_row_meta(&main), "You \u{b7} \u{2191}2 \u{2193}0");
        assert_eq!(branch_subtitle(&main), "\u{2191}2 \u{2193}0 against origin/main");
        assert_eq!(branch_row_meta(&branch("fix/x")), "You");
        assert_eq!(branch_subtitle(&branch("fix/x")), "Not on a remote");
        assert!(is_agent_branch(&live) && !is_agent_branch(&main));
        assert_eq!(run_tag("run-7"), "run #7");
        assert_eq!(run_tag("w3"), "w3");
    }

    #[test]
    fn a_pull_request_goes_to_the_base_of_an_agent_branch_or_to_main() {
        let branches = vec![branch("main"), agent_branch("metal/run-7/developer-2", true, 5), branch("release/0.13")];
        assert_eq!(pr_base("metal/run-7/developer-2", &branches).as_deref(), Some("main"));
        assert_eq!(pr_base("release/0.13", &branches).as_deref(), Some("main"));
        assert_eq!(pr_base("main", &branches), None);
        assert_eq!(pr_base("x", &[branch("trunk")]), None);
        assert!(pr_needs_push(&branches[1]));
        let mut pushed = branch("release/0.13");
        pushed.upstream = Some("origin/release/0.13".into());
        assert!(!pr_needs_push(&pushed));
        pushed.ahead = 1;
        assert!(pr_needs_push(&pushed));
    }

    #[test]
    fn a_split_diff_puts_removed_lines_beside_the_added_ones() {
        let lines = vec![
            line(GitLineKind::Context, Some(1), Some(1), "a"),
            line(GitLineKind::Del, Some(2), None, "old1"),
            line(GitLineKind::Del, Some(3), None, "old2"),
            line(GitLineKind::Add, None, Some(2), "new1"),
            line(GitLineKind::Noeol, None, None, "\\ No newline at end of file"),
            line(GitLineKind::Context, Some(4), Some(3), "z"),
            line(GitLineKind::Add, None, Some(4), "tail"),
        ];
        let rows = split_rows(&lines);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].left.as_ref().map(|c| (c.number, c.kind)), Some((1, SplitKind::Context)));
        assert_eq!(rows[1].left.as_ref().map(|c| c.text.as_str()), Some("old1"));
        assert_eq!(rows[1].right.as_ref().map(|c| (c.number, c.text.as_str())), Some((2, "new1")));
        assert_eq!(rows[2].left.as_ref().map(|c| c.text.as_str()), Some("old2"));
        assert!(rows[2].right.is_none());
        assert_eq!(rows[3].right.as_ref().map(|c| c.number), Some(3));
        assert!(rows[4].left.is_none());
        assert_eq!(rows[4].right.as_ref().map(|c| (c.kind, c.text.as_str())), Some((SplitKind::Added, "tail")));
    }

    fn diff(hunks: Vec<GitHunk>) -> GitDiff {
        GitDiff {
            branch: None,
            path: "src/http/mod.rs".into(),
            old_path: None,
            side: GitDiffSide::Unstaged,
            commit: None,
            binary: false,
            added: 2,
            removed: 1,
            truncated: false,
            too_large: false,
            hash: "9c1e5b7a40d2".into(),
            notice: None,
            hunks,
        }
    }

    fn hunk(index: u32, lines: Vec<GitDiffLine>) -> GitHunk {
        GitHunk { index, header: "@@ -1,2 +1,3 @@".into(), old_start: 1, old_lines: 2, new_start: 1, new_lines: 3, section: String::new(), lines }
    }

    #[test]
    fn hunks_keep_their_numbers_in_the_diff_view_and_count_their_lines() {
        let d = diff(vec![
            hunk(0, vec![line(GitLineKind::Context, Some(1), Some(1), "a"), line(GitLineKind::Del, Some(2), None, "b"), line(GitLineKind::Add, None, Some(2), "c"), line(GitLineKind::Noeol, None, None, "\\ No newline")]),
            hunk(1, vec![line(GitLineKind::Add, None, Some(9), "d")]),
        ]);
        let view = view_hunks(&d);
        assert_eq!(view.len(), 2);
        assert_eq!(view[0].lines.len(), 3);
        assert_eq!(view[0].lines[1], DiffLine::Removed { old: 2, text: "b".into() });
        assert_eq!(view[1].lines[0], DiffLine::Added { new: 9, text: "d".into() });
        assert_eq!(hunk_counts(&d, 0), (1, 1));
        assert_eq!(hunk_counts(&d, 1), (1, 0));
        assert_eq!(hunk_counts(&d, 5), (0, 0));
        let tracked = file("src/http/mod.rs", "", "M", 2, 1);
        assert!(hunks_actionable(&d, &tracked));
        let mut cut = d.clone();
        cut.truncated = true;
        assert!(!hunks_actionable(&cut, &tracked));
        assert!(!hunks_actionable(&d, &file("new.rs", "", "?", 2, 0)));
        assert!(!hunks_actionable(&diff(vec![]), &tracked));
    }

    #[test]
    fn commits_say_who_made_them() {
        let commit = |kind, agent: Option<&str>| GitCommit {
            hash: "a41c9e2d8b0f".into(),
            short: "a41c9e2".into(),
            subject: "s".into(),
            author: "Mat".into(),
            author_kind: kind,
            agent_id: agent.map(|_| "a7.6".to_string()),
            agent_name: agent.map(str::to_string),
            run_id: None,
            time: "2026-12-07T22:07:00.000+01:00".into(),
            added: 14,
            removed: 3,
            files: 2,
            merge: false,
        };
        assert_eq!(author_of(&commit(GitAuthorKind::Agent, Some("Developer #2"))), ("Developer #2".to_string(), true));
        assert_eq!(author_of(&commit(GitAuthorKind::User, None)), ("You".to_string(), false));
        assert_eq!(author_of(&commit(GitAuthorKind::Agent, None)), ("Mat".to_string(), false));
        assert_eq!(commit_counts(&commit(GitAuthorKind::User, None)), "+14 \u{2212}3");
    }

    #[test]
    fn branch_names_are_checked_before_they_are_sent() {
        assert_eq!(branch_name_problem("feature/limits-docs"), None);
        assert_eq!(branch_name_problem("  "), Some("Give the branch a name.".into()));
        assert!(branch_name_problem("metal/run-9/x").unwrap().contains("reserved"));
        assert!(branch_name_problem("a b").unwrap().contains("spaces"));
        assert!(branch_name_problem("a..b").is_some());
        assert!(branch_name_problem("-x").is_some());
        assert!(branch_name_problem("x.lock").is_some());
        assert!(branch_name_problem("x/").is_some());
    }

    #[test]
    fn a_success_replaces_the_earlier_successes_and_keeps_the_errors() {
        let mut state = CodeState::default();
        state.notify(crate::ui::components::NoticeKind::Success, Some("Committed"), "a1b2c3d one", None);
        state.notify(crate::ui::components::NoticeKind::Error, None, "push rejected", None);
        state.notify(crate::ui::components::NoticeKind::Success, Some("Pushed"), "1 commit was sent", None);
        assert_eq!(state.notices.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["push rejected", "1 commit was sent"]);
    }

    #[test]
    fn notices_do_not_repeat_and_keep_the_newest_four() {
        let mut state = CodeState::default();
        for n in 0..6 {
            state.notify(metal_protocol_notice(), None, format!("error {n}"), None);
        }
        assert_eq!(state.notices.len(), 4);
        assert_eq!(state.notices[0].text, "error 2");
        state.notify(metal_protocol_notice(), Some("git:"), "error 5", None);
        assert_eq!(state.notices.len(), 4);
        assert_eq!(state.notices.last().map(|n| n.lead.as_deref()), Some(Some("git:")));
        let id = state.notices[0].id;
        state.dismiss(id);
        assert_eq!(state.notices.len(), 3);
        assert_eq!(DiffMode::Unified, CodeState::default().mode);
        assert_eq!(Write::Commit.busy_label(), "Committing\u{2026}");
        assert_eq!(GitCall::Fetch, GitCall::Fetch);
        assert_eq!(Confirm::Fetch, Confirm::Fetch);
    }

    /// The `result` of a fixture of the protocol.
    fn result(text: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(text).expect("a fixture is JSON")["result"].clone()
    }

    #[test]
    fn a_status_that_cannot_be_written_disables_every_button_with_its_reason() {
        let folder: metal_protocol::GitStatus = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_status.json"))).unwrap();
        let worktree: metal_protocol::GitStatus = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_status.worktree.json"))).unwrap();
        let none: metal_protocol::GitStatus = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_status.no_repo.json"))).unwrap();
        assert_eq!(write_reason(&folder), None);
        assert!(write_reason(&worktree).unwrap().starts_with("Developer #2 is working in this folder."));
        assert_eq!(write_reason(&none).as_deref(), Some("This folder is not a git repository."));
        // The checkbox and the letter of the rows of the three files of the folder and of the untracked ones.
        let rows: Vec<(CheckState, char)> = folder.files.iter().map(|f| (check_state(f), status_letter(f))).collect();
        assert_eq!(rows, [(CheckState::On, 'M'), (CheckState::Off, 'M'), (CheckState::Some, 'M')]);
        assert_eq!(worktree.files.iter().map(|f| (check_state(f), status_letter(f))).collect::<Vec<_>>()[2], (CheckState::Off, '?'));
        assert_eq!(staged_count(&folder.files), 2);
        assert_eq!(sum_lines(&folder.files), (14, 3));
        assert_eq!(file_counts(&worktree.files[3]), "binary");
        assert_eq!(error_kind("Demo mode: nothing was sent."), crate::ui::components::NoticeKind::Info);
        assert_eq!(error_kind("push rejected: origin/main has commits you do not have."), crate::ui::components::NoticeKind::Error);
    }

    #[test]
    fn the_diff_of_the_fixture_numbers_its_lines_and_names_its_hunks_for_a_request() {
        let diff: GitDiff = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_diff.json"))).unwrap();
        let unified = view_hunks(&diff);
        assert_eq!(unified.len(), 2);
        assert_eq!(unified[0].lines[3], DiffLine::Removed { old: 17, text: "        .route(\"/v1/orders\", get(orders::list));".into() });
        assert_eq!(unified[0].lines[5], DiffLine::Added { new: 17, text: "        .route(\"/v1/orders\", get(orders::list))".into() });
        assert_eq!(unified[0].lines[13], DiffLine::Context { old: 19, new: 25, text: "}".into() });
        // Split: the two removed lines stand beside the first two added ones, the other six stand alone.
        let split = split_rows(&diff.hunks[0].lines);
        assert_eq!(split.len(), 15);
        assert_eq!(split[3].left.as_ref().map(|c| c.number), Some(17));
        assert_eq!(split[3].right.as_ref().map(|c| c.number), Some(17));
        assert_eq!(split[4].left.as_ref().map(|c| c.number), Some(18));
        assert!(split[5].left.is_none() && split[5].right.as_ref().map(|c| c.number) == Some(19));
        assert_eq!(split[11].left.as_ref().map(|c| (c.number, c.kind)), Some((19, SplitKind::Context)));
        assert_eq!(split[11].right.as_ref().map(|c| c.number), Some(25));
        assert_eq!(hunk_counts(&diff, 0), (8, 2));
        assert_eq!(hunk_counts(&diff, 1), (2, 0));
        // The hunk button sends the hash of the diff on screen: the item of the request fixture.
        let request: serde_json::Value = serde_json::from_str(include_str!("../../../../../fixtures/protocol/request.git_stage.json")).unwrap();
        let expected = &request["params"]["items"][1];
        let item = hunk_item("src/http/mod.rs", 1, &diff.hash);
        assert_eq!(serde_json::to_value(&item).unwrap(), *expected);
    }

    #[test]
    fn the_history_rows_of_the_fixtures_say_who_when_and_how_much() {
        let now = crate::resume_time::parse_iso("2026-12-07T22:30:00.000+01:00").unwrap().epoch;
        let log: metal_protocol::GitLog = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_log.json"))).unwrap();
        let rows: Vec<(String, bool, String, String, String)> =
            log.commits.iter().map(|c| (author_of(c).0, author_of(c).1, c.run_id.as_deref().map(run_tag).unwrap_or_default(), commit_time(&c.time, now), commit_counts(c))).collect();
        assert_eq!(rows[0], ("Developer #2".to_string(), true, "run #7".to_string(), "22:07".to_string(), "+14 \u{2212}3".to_string()));
        assert_eq!(rows[2], ("You".to_string(), false, String::new(), "22:04".to_string(), "+6 \u{2212}6".to_string()));
        let page: metal_protocol::GitLog = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_log.page.json"))).unwrap();
        assert_eq!(commit_time(&page.commits[0].time, now), "4 Dec 17:52");
        assert_eq!(run_tag(page.commits[1].run_id.as_deref().unwrap()), "run #6");
        // The branches of the fixture, as the list says them.
        let branches: metal_protocol::GitBranches = serde_json::from_value(result(include_str!("../../../../../fixtures/protocol/response.git_branches.json"))).unwrap();
        let meta: Vec<String> = branches.branches.iter().map(branch_row_meta).collect();
        assert_eq!(meta, ["You \u{b7} \u{2191}2 \u{2193}0", "Developer #2 \u{b7} +5 on main", "Developer #1 \u{b7} +2 on main", "Developer #3 \u{b7} +2 \u{b7} not merged", "You \u{b7} \u{2191}0 \u{2193}0"]);
        assert_eq!(pr_base("metal/run-7/developer-2", &branches.branches).as_deref(), Some("main"));
    }

    fn metal_protocol_notice() -> crate::ui::components::NoticeKind {
        crate::ui::components::NoticeKind::Error
    }
}
