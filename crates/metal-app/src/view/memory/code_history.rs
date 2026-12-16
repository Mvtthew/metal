//! Code, History (screens.md 3.18, DHistory): the branches on the left, the commits of the selected
//! branch in the middle with who made each, and Open pull request. Branch switching, fetch, pull and
//! push are in the header (`code.rs`); every one of them asks first (`code_dialogs.rs`).

use super::code_git;
use super::*;
use crate::ui::components::{section_label, IconBtn};
use crate::ui::data::{Column, DataTable};
use proto::{GitBranch, GitCommit};

const BRANCHES_WIDTH: f32 = 250.;

impl AppView {
    pub(in crate::view) fn render_history(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let notices = self.render_code_notices(cx);
        let dialog = self.render_code_dialog(cx);
        let no_repo = self.git.as_ref().is_some_and(|g| !g.repo);
        let body: AnyElement = if no_repo {
            centred(empty_state(CodeTab::History.empty_icon(), code_git::NO_REPO_TITLE, code_git::NO_REPO_TEXT, None, cx))
        } else {
            match self.memory.code.branches.as_ref() {
                None => centred(div().text_size(px(12.5)).text_color(t.fa).child("Reading the branches\u{2026}")),
                Some(branches) => {
                    let selected = self.history_ref_now();
                    let mut row = div().flex().flex_1().min_w_0().size_full();
                    row = row.child(self.render_branch_list(&branches.branches, selected.as_deref(), narrow, cx));
                    row = row.child(self.render_commits(&branches.branches, selected, cx));
                    row.into_any_element()
                }
            }
        };
        div()
            .id("history-screen")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .when(!notices.is_empty(), |d| d.child(div().flex().flex_none().flex_col().gap(px(6.)).px(px(18.)).pt(px(12.)).children(notices)))
            .child(div().flex().flex_1().min_h_0().child(body))
            .children(dialog)
            .into_any_element()
    }

    fn render_branch_list(&self, branches: &[GitBranch], selected: Option<&str>, narrow: bool, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let width = if narrow { 210. } else { BRANCHES_WIDTH };
        let (hover, sel) = (t.s2, t.sel);
        let has_remote = self.git.as_ref().is_some_and(|g| g.remote.is_some());
        let busy = self.remote_busy().is_some();
        let mut list = div().flex().flex_col().gap(px(2.)).px(px(8.)).pb(px(10.));
        for (ix, branch) in branches.iter().enumerate() {
            let is_selected = selected == Some(branch.name.as_str());
            let name = branch.name.clone();
            let status = self.agent_status(branch.agent_id.as_deref());
            list = list.child(
                div()
                    .id(("history-branch", ix))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(is_selected, move |d| d.bg(sel))
                    .when(!is_selected, move |d| d.hover(move |s| s.bg(hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(icon("git-branch", 13., t.mu))
                            .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(branch.name.clone()))
                            .when(branch.current, |d| d.child(tag("current", TagKind::Neutral, None, cx))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .pl(px(19.))
                            .when_some(status, |d, s| d.child(glyph(s, 11., cx)))
                            .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.mu).child(code_git::branch_row_meta(branch))),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_history_ref(name.clone(), cx))),
            );
        }
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(18.))
            .pt(px(10.))
            .pb(px(6.))
            .child(div().flex_1().child(section_label("Branches", cx)))
            .when(has_remote, |d| {
                d.child(IconBtn::new("history-fetch", "refresh-cw", "Fetch from the remote").small().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if this.remote_busy().is_none() {
                        this.ask_fetch(cx);
                    }
                })))
            })
            .child(
                Btn::new("history-new-branch", if narrow { "New" } else { "New branch" })
                    .kind(BtnKind::Ghost)
                    .size(BtnSize::Small)
                    .icon("plus")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_create_branch(cx))),
            );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .border_r_1()
            .border_color(t.line)
            .child(head)
            .child(div().id("history-branches-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle("history-branches-scroll")).child(list))
            .child(div().flex_none().px(px(18.)).py(px(10.)).border_t_1().border_color(t.line).text_size(px(11.5)).line_height(relative(1.5)).text_color(t.fa).child("Agent branches are switched in their own worktrees, not here."))
    }

    fn render_commits(&self, branches: &[GitBranch], selected: Option<String>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let now = resume_time::now_epoch();
        let Some(reference) = selected else {
            return div().flex().flex_col().flex_1().min_w_0().child(centred(empty_state(
                "git-branch",
                "No branch is checked out",
                "HEAD is detached. Pick a branch on the left to see its commits.",
                None,
                cx,
            )));
        };
        let branch = branches.iter().find(|b| b.name == reference);
        let subtitle = branch.map(code_git::branch_subtitle).unwrap_or_default();

        // Open pull request: needs a remote and the GitHub CLI, and a branch to compare with.
        let summary = self.git.as_ref();
        let has_remote = summary.is_some_and(|g| g.remote.is_some());
        let base = code_git::pr_base(&reference, branches);
        let (pr_tip, pr_off) = match (summary, &base) {
            (Some(s), _) if !s.gh_installed => (Some("The GitHub CLI (gh) is not installed. Install it from https://cli.github.com, or push the branch and open the pull request on the website.".to_string()), true),
            (_, None) => (Some("There is no other branch to compare this one with.".to_string()), true),
            _ => (None, false),
        };
        let pr_branch = reference.clone();
        let busy = self.remote_busy().is_some();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(18.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().min_w_0().truncate().font_family(mono.clone()).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(reference.clone()))
                    .child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.mu).child(subtitle)),
            )
            .when(has_remote, |d| {
                d.child(with_tip(
                    "history-pr-tip",
                    pr_tip,
                    Btn::new("history-pr", "Open pull request")
                        .kind(BtnKind::Primary)
                        .icon("git-pull-request")
                        .disabled(pr_off || busy)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_pull_request(pr_branch.clone(), cx))),
                ))
            });

        let body: AnyElement = match self.memory.code.logs.get(&reference) {
            None => match &self.memory.code.log_error {
                Some(error) => div().px(px(18.)).child(Notice::new("history-error", NoticeKind::Error, error.clone())).into_any_element(),
                None => div().px(px(18.)).py(px(8.)).text_size(px(12.5)).text_color(t.fa).child("Reading the commits\u{2026}").into_any_element(),
            },
            Some(held) if held.log.commits.is_empty() => div()
                .px(px(18.))
                .child(empty_state(
                    "git-commit-horizontal",
                    "No commits to show",
                    if branch.is_some_and(|b| b.base.is_some()) { "This branch has no commits of its own yet." } else { "This branch has no commits yet. Make a first commit to start its history." },
                    None,
                    cx,
                ))
                .into_any_element(),
            Some(held) => {
                let table = self.commit_table(&held.log.commits, now, cx);
                let more = held.log.next_cursor.is_some();
                let loading = held.loading_more;
                let more_ref = reference.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(18.))
                    .pb(px(16.))
                    .child(table)
                    .when(more, |d| {
                        d.child(div().flex().child(
                            Btn::new("history-more", if loading { "Loading\u{2026}" } else { "Show older commits" })
                                .size(BtnSize::Small)
                                .disabled(loading)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.request_log(more_ref.clone(), true);
                                    cx.notify();
                                })),
                        ))
                    })
                    .into_any_element()
            }
        };
        div().flex().flex_col().flex_1().min_w_0().h_full().child(header).child(div().id("history-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle(format!("history-scroll:{reference}"))).child(body))
    }

    fn commit_table(&self, commits: &[GitCommit], now: i64, cx: &mut Context<Self>) -> DataTable {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let mut table = DataTable::new(
            "history-commits",
            vec![Column::new("", 72.), Column::new("Commit", 240.).grow(), Column::new("Author", 150.), Column::new("Time", 110.), Column::new("", 90.).end()],
        )
        .row_height(44.);
        for (ix, commit) in commits.iter().enumerate() {
            let (who, is_agent) = code_git::author_of(commit);
            let author: AnyElement = if is_agent {
                agent_chip(self, ("history-author", ix), &who, commit.agent_id.as_deref(), cx).into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex().flex_none().items_center().justify_center().size(px(20.)).rounded_full().bg(t.s3).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx2).child(if who == "You" { "Y".to_string() } else { who.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default() }))
                    .child(div().text_size(px(12.)).text_color(t.tx2).child(who))
                    .into_any_element()
            };
            table = table.row(vec![
                div().font_family(mono.clone()).text_size(px(11.5)).text_color(t.mu).child(commit.short.clone()).into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().min_w_0().truncate().text_size(px(12.5)).text_color(t.tx).child(commit.subject.clone()))
                    .when(commit.merge, |d| d.child(tag("merge", TagKind::Neutral, None, cx)))
                    .children(commit.run_id.as_deref().map(|run| tag(code_git::run_tag(run), TagKind::Info, None, cx)))
                    .into_any_element(),
                author,
                div().text_size(px(12.)).text_color(t.tx2).whitespace_nowrap().child(code_git::commit_time(&commit.time, now)).into_any_element(),
                div().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx2).whitespace_nowrap().child(code_git::commit_counts(commit)).into_any_element(),
            ]);
        }
        table
    }
}
