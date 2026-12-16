//! Code, Changes (screens.md 3.17, DChanges): whose changes are whose, the files of the place with
//! their checkboxes, the commit box, and the diff with its hunk buttons. Every button that changes
//! something is off, with the reason as its tooltip, where `GitStatus.can_write` is false.

use super::code_git::{self, DiffMode, LetterTone, Place, SplitKind, Write};
use super::*;
use crate::ui::components::section_label;
use crate::ui::data::DiffView;
use crate::ui::forms::{CheckState, Checkbox};
use proto::{GitDiff, GitDiffSide, GitFile, GitStatus};

/// Width of the "Where" column and of the file column of the design.
const WHERE_WIDTH: f32 = 240.;
const FILES_WIDTH: f32 = 300.;

fn pill_tone(tone: LetterTone, cx: &App) -> Hsla {
    let t = tokens(cx);
    match tone {
        LetterTone::Added => t.add,
        LetterTone::Removed => t.dele,
        LetterTone::Changed => t.amb_tx,
        LetterTone::Conflict => t.red,
    }
}

impl AppView {
    /// The agent with this name, for the links of a file row.
    fn agent_id_by_name(&self, name: &str) -> Option<String> {
        self.agents.iter().rev().find(|a| a.name == name).map(|a| a.id.clone())
    }

    /// What a place is called: the project folder, or the agent of the worktree.
    pub(in crate::view) fn place_title(&self, place: &Place) -> String {
        match place {
            None => "Project folder".to_string(),
            Some(branch) => self.worktree(branch).map_or_else(|| branch.clone(), |w| w.agent.clone()),
        }
    }

    /// The `+14 −3` of a place: from its status when known, otherwise from the lines figures.
    fn place_figure(&self, place: &Place) -> Option<(u32, u32)> {
        match place {
            None => self
                .memory
                .code
                .statuses
                .get(place)
                .map(|s| code_git::sum_lines(&s.files))
                .or_else(|| self.lines.as_ref().map(|l| (l.project_folder.figure.added as u32, l.project_folder.figure.removed as u32))),
            Some(branch) => self.worktree(branch).map(|w| (w.added, w.removed)),
        }
    }

    pub(in crate::view) fn render_changes(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let notices = self.render_code_notices(cx);
        let dialog = self.render_code_dialog(cx);
        let no_repo = self.git.as_ref().is_some_and(|g| !g.repo) || self.memory.code.status().is_some_and(|s| !s.repo);
        let body = if no_repo {
            centred(empty_state(CodeTab::Changes.empty_icon(), code_git::NO_REPO_TITLE, code_git::NO_REPO_TEXT, None, cx), )
        } else if let Some(status) = self.memory.code.status() {
            self.render_change_panes(status, narrow, cx)
        } else {
            let t = tokens(cx);
            centred(div().text_size(px(12.5)).text_color(t.fa).child("Reading the changes\u{2026}"))
        };
        div()
            .id("changes-screen")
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

    fn render_change_panes(&self, status: &GitStatus, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let files_width = if narrow { 270. } else { FILES_WIDTH };
        let mut row = div().flex().flex_1().min_w_0().size_full();
        if !narrow {
            row = row.child(self.render_where(cx));
        }
        row = row.child(self.render_files(status, narrow, files_width, cx));
        row = row.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .border_l_1()
                .border_color(t.line)
                .child(self.render_diff_pane(status, cx)),
        );
        row.into_any_element()
    }

    // ---- Where ----

    fn place_row(&self, id: impl Into<ElementId>, place: Place, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        let selected = self.memory.code.place == place;
        let (hover, sel) = (t.s2, t.sel);
        let figure = self.place_figure(&place);
        let mono = mono_font(cx);
        let (icon_name, title, sub): (&str, String, AnyElement) = match &place {
            None => {
                let branch = self.git.as_ref().and_then(|g| g.branch.clone()).unwrap_or_else(|| "no branch".into());
                let agents = self.memory.code.statuses.get(&None).map(|s| s.working_agents.len()).unwrap_or(0);
                let sub = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex().flex_none().items_center().justify_center().size(px(18.)).rounded_full().bg(t.s3).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx2).child("Y"))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child(format!("You \u{b7} {branch}")))
                    .when(agents > 0, |d| d.child(div().text_size(px(11.)).text_color(t.fa).child(format!("+ {agents} agent{}", if agents == 1 { "" } else { "s" }))));
                ("folder-open", "Project folder".to_string(), sub.into_any_element())
            }
            Some(branch) => {
                let worktree = self.worktree(branch);
                let name = worktree.map_or_else(|| "Agent".to_string(), |w| w.agent.clone());
                let status = self.agent_status(worktree.and_then(|w| w.agent_id.as_deref()));
                let interrupted = worktree.is_some_and(|w| w.state != WorktreeState::Active) && status.is_none_or(|s| s == Status::Interrupted);
                let sub = div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when_some(status, |d, s| d.child(glyph(s, 12., cx)))
                    .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.mu).child(if interrupted { format!("{name} \u{b7} interrupted") } else { name }));
                ("git-branch", branch.clone(), sub.into_any_element())
            }
        };
        let target = place.clone();
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(10.))
            .py(px(9.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(selected, move |d| d.bg(sel))
            .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
            .child(div().flex_none().pt(px(1.)).child(icon(icon_name, 15., t.mu)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(div().min_w_0().truncate().when(place.is_some(), |d| d.font_family(mono.clone())).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(title))
                    .child(sub),
            )
            .children(figure.map(|(a, r)| {
                div().flex_none().font_family(mono.clone()).text_size(px(11.)).text_color(t.tx2).child(figures::lines_label(a as u64, r as u64))
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_place(target.clone(), cx)))
    }

    fn render_where(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mut list = div().flex().flex_col().gap(px(2.)).px(px(8.)).pb(px(10.)).child(self.place_row("where-folder", None, cx));
        for (ix, w) in self.memory.worktrees.iter().enumerate().filter(|(_, w)| has_folder(w)) {
            list = list.child(self.place_row(("where-worktree", ix), Some(w.branch.clone()), cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(WHERE_WIDTH))
            .h_full()
            .child(div().flex_none().px(px(18.)).pt(px(14.)).pb(px(8.)).child(section_label("Where", cx)))
            .child(div().id("where-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle("where-scroll")).child(list))
            .child(
                div()
                    .flex_none()
                    .px(px(18.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(11.5))
                    .line_height(relative(1.5))
                    .text_color(t.fa)
                    .child("Yours are in the project folder; each agent works in its own worktree."),
            )
    }

    /// The narrow form of "Where": a 32 high select at the top of the file column.
    fn place_picker(&self, cx: &mut Context<Self>) -> Select {
        let view = cx.entity();
        let branch = self.git.as_ref().and_then(|g| g.branch.clone());
        let label = match &self.memory.code.place {
            None => format!("Project folder \u{b7} You{}", branch.map(|b| format!(" \u{b7} {b}")).unwrap_or_default()),
            Some(b) => format!("{} \u{b7} {b}", self.place_title(&Some(b.clone()))),
        };
        let places: Vec<(Place, String)> = std::iter::once((None, "Project folder".to_string()))
            .chain(self.memory.worktrees.iter().filter(|w| has_folder(w)).map(|w| (Some(w.branch.clone()), format!("{} \u{b7} {}", w.agent, w.branch))))
            .collect();
        let current = self.memory.code.place.clone();
        Select::new("where-picker", label).menu(move || {
            places
                .iter()
                .map(|(place, text)| {
                    let (view, target) = (view.clone(), place.clone());
                    MenuEntry::item(MenuOption::new(text.clone()).checked(*place == current).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.select_place(target.clone(), cx));
                    }))
                })
                .collect()
        })
    }

    // ---- files and commit ----

    fn render_files(&self, status: &GitStatus, narrow: bool, width: f32, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let place = self.memory.code.place.clone();
        let busy = self.write_in_flight(&place);
        let enabled = status.can_write && busy.is_none();
        let reason = code_git::write_reason(status);
        let view = cx.entity();
        let selected = code_git::selected_file(&status.files, self.memory.code.selected.as_deref()).map(|f| f.path.clone());

        let title = match &place {
            None => format!("Your changes \u{b7} {}", status.current.clone().unwrap_or_else(|| "detached HEAD".into())),
            Some(_) => format!("{}\u{2019}s changes", self.place_title(&place)),
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .h(px(40.))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(title))
            .child(with_tip(
                "stage-all-tip",
                reason.clone(),
                Btn::new("stage-all", "Stage all")
                    .kind(BtnKind::Ghost)
                    .size(BtnSize::Small)
                    .disabled(!enabled || code_git::unstaged_count(&status.files) == 0)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stage_all(cx))),
            ));

        let mut list = div().flex().flex_col().gap(px(1.)).px(px(8.));
        for (ix, file) in status.files.iter().enumerate() {
            let is_selected = selected.as_deref() == Some(file.path.as_str());
            list = list.child(self.file_row(ix, file, is_selected, enabled, reason.clone(), &view, &mono, cx));
        }
        if status.truncated {
            list = list.child(div().px(px(8.)).py(px(6.)).text_size(px(11.5)).text_color(t.fa).child(format!("{} of {} files", status.files.len(), status.total_files)));
        }
        let files: AnyElement = if status.files.is_empty() {
            let (title, text) = match &place {
                None => ("No changes", "The project folder matches its last commit. Changes you or the agents working here make appear as they happen.".to_string()),
                Some(_) => ("No changes", "This worktree matches its last commit.".to_string()),
            };
            div().px(px(14.)).py(px(16.)).flex().flex_col().gap(px(4.)).child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx2).child(title)).child(div().text_size(px(12.)).line_height(relative(1.5)).text_color(t.fa).child(text)).into_any_element()
        } else {
            list.into_any_element()
        };

        let staged = code_git::staged_count(&status.files);
        let hunks = self.memory.code.diff_of(GitDiffSide::Staged).map(|d| d.hunks.len());
        let message_empty = self.memory.code.inputs.as_ref().is_none_or(|i| i.message.read(cx).value().trim().is_empty());
        let commit_off = !enabled || staged == 0 || message_empty;
        let commit_tip = reason.clone().or_else(|| {
            if staged == 0 {
                Some("Stage at least one file first.".to_string())
            } else if message_empty {
                Some("Write a commit message first.".to_string())
            } else {
                None
            }
        });
        let commit_label = if busy == Some(Write::Commit) { Write::Commit.busy_label().to_string() } else { "Commit".to_string() };
        let commit_box = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .px(px(14.))
            .pt(px(12.))
            .pb(px(12.))
            .border_t_1()
            .border_color(t.line)
            .children(self.memory.code.inputs.as_ref().map(|inputs| TextArea::new(&inputs.message).rows(3).disabled(!enabled)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().text_size(px(11.5)).text_color(t.mu).child(code_git::staged_footer(staged, hunks)))
                    .child(with_tip(
                        "commit-tip",
                        commit_tip,
                        Btn::new("commit", commit_label)
                            .kind(BtnKind::Primary)
                            .icon("git-commit-horizontal")
                            .key("\u{2318}\u{21b5}")
                            .disabled(commit_off)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.commit(cx))),
                    )),
            )
            .child(div().flex().child(with_tip(
                "discard-all-tip",
                reason.clone(),
                Btn::new("discard-all", "Discard changes\u{2026}")
                    .kind(BtnKind::Destructive)
                    .icon("undo-2")
                    .disabled(!enabled || status.files.is_empty())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_discard_all(cx))),
            )));

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .when(!narrow, |d| d.border_l_1().border_color(t.line))
            .when(narrow, |d| d.child(div().flex_none().px(px(14.)).pt(px(10.)).child(self.place_picker(cx))))
            .child(head)
            .when_some(reason.clone(), |d, reason| {
                d.child(div().flex_none().mx(px(14.)).mb(px(6.)).text_size(px(11.5)).line_height(relative(1.5)).text_color(t.amb_tx).child(reason))
            })
            .child(div().id("files-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle(format!("files-scroll:{place:?}"))).child(files))
            .child(commit_box)
    }

    #[allow(clippy::too_many_arguments)]
    fn file_row(&self, ix: usize, file: &GitFile, selected: bool, enabled: bool, reason: Option<String>, view: &Entity<AppView>, mono: &SharedString, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        let (hover, sel) = (t.s2, t.sel);
        let letter = code_git::status_letter(file);
        let tone = pill_tone(code_git::letter_tone(letter), cx);
        let state = code_git::check_state(file);
        let path = file.path.clone();
        let (check_path, row_path) = (path.clone(), path.clone());
        let check_view = view.clone();
        let (dir, name) = match file.path.rsplit_once('/') {
            Some((dir, name)) => (Some(format!("{dir}/")), name.to_string()),
            None => (None, file.path.clone()),
        };
        let counts = code_git::file_counts(file);
        let agents: Vec<AnyElement> = file
            .agents
            .iter()
            .enumerate()
            .map(|(n, agent)| {
                let id = self.agent_id_by_name(agent);
                match id {
                    Some(id) => agent_link(("file-agent", ix * 8 + n), agent.clone(), cx)
                        .text_size(px(11.))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_agent(id.clone(), cx)))
                        .into_any_element(),
                    None => div().text_size(px(11.)).text_color(t.mu).child(agent.clone()).into_any_element(),
                }
            })
            .collect();
        div()
            .id(("change-file", ix))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(7.))
            .cursor_pointer()
            .when(selected, move |d| d.bg(sel))
            .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
            .child(with_tip(
                ("change-check-tip", ix),
                reason,
                Checkbox::new(("change-check", ix), state).disabled(!enabled).on_click(move |_: CheckState, _, cx| {
                    check_view.update(cx, |this, cx| this.toggle_file(&check_path, cx));
                }),
            ))
            .child(div().flex_none().w(px(12.)).text_center().font_family(mono.clone()).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(tone).child(letter.to_string()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .child(div().flex_none().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(name))
                            .children(dir.map(|d| div().min_w_0().truncate().pl(px(6.)).text_size(px(11.)).text_color(t.fa).child(d))),
                    )
                    .when(!agents.is_empty(), |d| d.child(div().flex().items_center().gap(px(4.)).child(div().text_size(px(11.)).text_color(t.fa).child("by")).children(agents))),
            )
            .child(div().flex_none().font_family(mono.clone()).text_size(px(11.)).text_color(t.tx2).child(counts))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_file(row_path.clone(), cx)))
    }

    // ---- the diff ----

    fn render_diff_pane(&self, status: &GitStatus, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let Some(file) = code_git::selected_file(&status.files, self.memory.code.selected.as_deref()) else {
            return centred(div().text_size(px(12.5)).text_color(t.fa).child("Nothing to compare: there are no changes here.")).into_any_element();
        };
        let side = code_git::side_for(file, self.memory.code.side_pick);
        let diff = self.memory.code.diff_of(side);
        let place = self.memory.code.place.clone();
        let busy = self.write_in_flight(&place).is_some();
        let enabled = status.can_write && !busy;
        let reason = code_git::write_reason(status);
        let mono = mono_font(cx);
        let view = cx.entity();

        let counts = diff.map_or_else(|| (file.added, file.removed), |d| (d.added, d.removed));
        let mut head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .h(px(40.))
            .border_b_1()
            .border_color(t.line)
            .child(div().min_w_0().truncate().font_family(mono.clone()).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(file.path.clone()))
            .child(div().flex_none().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx2).child(figures::lines_label(counts.0 as u64, counts.1 as u64)))
            .child(div().flex_1());
        // Unstaged and staged changes of one file are two diffs: say which is on show.
        let side_row = if !file.worktree.is_empty() && !file.index.is_empty() {
            let items = [(GitDiffSide::Unstaged, "Unstaged"), (GitDiffSide::Staged, "Staged")]
                .into_iter()
                .map(|(s, label)| {
                    seg_item(("diff-side", s as usize), label.to_string(), side == s, false, cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_side(s, cx))).into_any_element()
                })
                .collect();
            Some(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(seg_group(items, cx))
                    .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.fa).child("Part of this file is staged.")),
            )
        } else {
            None
        };
        let mode = self.memory.code.mode;
        let modes = [(DiffMode::Unified, "Unified"), (DiffMode::Split, "Split")]
            .into_iter()
            .map(|(m, label)| seg_item(("diff-mode", m as usize), label.to_string(), mode == m, false, cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_diff_mode(m, cx))).into_any_element())
            .collect();
        head = head.child(seg_group(modes, cx));
        if !file.worktree.is_empty() {
            let path = file.path.clone();
            head = head.child(with_tip(
                "discard-file-tip",
                reason.clone(),
                Btn::new("discard-file", "Discard file\u{2026}")
                    .kind(BtnKind::Destructive)
                    .size(BtnSize::Small)
                    .icon("undo-2")
                    .disabled(!enabled)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_discard_files(vec![path.clone()], cx))),
            ));
        }

        let body: AnyElement = match diff {
            None => match &self.memory.code.diff_error {
                Some(error) => div().p(px(18.)).child(Notice::new("diff-error", NoticeKind::Error, error.clone())).into_any_element(),
                None => div().p(px(18.)).text_size(px(12.5)).text_color(t.fa).child("Loading the diff\u{2026}").into_any_element(),
            },
            Some(diff) => self.render_diff_body(diff, file, side, enabled, reason, &view, cx),
        };
        div().flex().flex_col().flex_1().min_h_0().child(head).children(side_row).child(div().id("diff-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle(format!("diff-scroll:{place:?}:{}", file.path))).child(body)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_diff_body(&self, diff: &GitDiff, file: &GitFile, side: GitDiffSide, enabled: bool, reason: Option<String>, view: &Entity<AppView>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mut out = div().flex().flex_col().gap(px(10.)).p(px(14.));
        if let Some(notice) = &diff.notice {
            let kind = if diff.truncated { NoticeKind::Warning } else { NoticeKind::Info };
            out = out.child(Notice::new("diff-notice", kind, notice.clone()));
        }
        if diff.hunks.is_empty() {
            if diff.notice.is_none() {
                out = out.child(div().text_size(px(12.5)).text_color(t.fa).child(if diff.binary { "Binary file: not shown." } else { "No lines changed: the file is empty or only its mode changed." }));
            }
            return out.into_any_element();
        }
        let actionable = code_git::hunks_actionable(diff, file);
        let actions = {
            let (view, path, hash) = (view.clone(), file.path.clone(), diff.hash.clone());
            move |ix: usize| -> Vec<AnyElement> {
                if !actionable {
                    return Vec::new();
                }
                let hunk = ix as u32;
                let (a_view, a_path, a_hash) = (view.clone(), path.clone(), hash.clone());
                let first = match side {
                    GitDiffSide::Staged => Btn::new(("hunk-unstage", ix), "Unstage hunk").size(BtnSize::Small).icon("minus").disabled(!enabled).on_click(move |_, _, cx| {
                        a_view.update(cx, |this, cx| this.unstage_hunk(a_path.clone(), hunk, a_hash.clone(), cx));
                    }),
                    _ => Btn::new(("hunk-stage", ix), "Stage hunk").size(BtnSize::Small).icon("plus").disabled(!enabled).on_click(move |_, _, cx| {
                        a_view.update(cx, |this, cx| this.stage_hunk(a_path.clone(), hunk, a_hash.clone(), cx));
                    }),
                };
                let mut buttons = vec![with_tip(("hunk-first-tip", ix), reason.clone(), first).into_any_element()];
                if side == GitDiffSide::Unstaged {
                    let (d_view, d_path) = (view.clone(), path.clone());
                    buttons.push(
                        with_tip(
                            ("hunk-discard-tip", ix),
                            reason.clone(),
                            Btn::new(("hunk-discard", ix), "Discard hunk\u{2026}").kind(BtnKind::Ghost).size(BtnSize::Small).disabled(!enabled).on_click(move |_, _, cx| {
                                d_view.update(cx, |this, cx| this.ask_discard_hunk(d_path.clone(), hunk, cx));
                            }),
                        )
                        .into_any_element(),
                    );
                }
                buttons
            }
        };
        match self.memory.code.mode {
            DiffMode::Unified => out.child(DiffView::new("changes-diff", code_git::view_hunks(diff)).hunk_actions(actions)).into_any_element(),
            DiffMode::Split => out.child(split_view(diff, actions, cx)).into_any_element(),
        }
    }
}

/// The diff as two columns: what was there, what is there now.
fn split_view(diff: &GitDiff, actions: impl Fn(usize) -> Vec<AnyElement>, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    let mono = mono_font(cx);
    let half = |cell: Option<&code_git::SplitCell>, right: bool| {
        let (fill, sign, color) = match cell.map(|c| c.kind) {
            Some(SplitKind::Added) => (Some(t.add_tint), "+", t.add),
            Some(SplitKind::Removed) => (Some(t.dele_tint), "-", t.dele),
            _ => (None, " ", t.tx2),
        };
        div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(21.))
            .overflow_hidden()
            .when(right, |d| d.border_l_1().border_color(t.line))
            .when_some(fill, |d, f| d.bg(f))
            .child(div().flex_none().w(px(36.)).pr(px(6.)).text_right().text_color(t.fa).children(cell.map(|c| c.number.to_string())))
            .child(div().flex_none().w(px(14.)).text_center().text_color(color).child(sign))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().pl(px(4.)).text_color(color).children(cell.map(|c| c.text.clone())))
    };
    let mut hunks = div().flex().flex_col();
    for (h, hunk) in diff.hunks.iter().enumerate() {
        let mut rows = div().flex().flex_col();
        for row in code_git::split_rows(&hunk.lines) {
            rows = rows.child(div().flex().font_family(mono.clone()).text_size(px(12.)).line_height(px(21.)).child(half(row.left.as_ref(), false)).child(half(row.right.as_ref(), true)));
        }
        hunks = hunks.child(
            div()
                .flex()
                .flex_col()
                .when(h > 0, |d| d.border_t_1().border_color(t.line))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_h(px(30.))
                        .pl(px(12.))
                        .pr(px(8.))
                        .py(px(4.))
                        .bg(t.s2)
                        .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(t.mu).child(hunk.header.clone()))
                        .children(actions(h)),
                )
                .child(rows),
        );
    }
    div().id("changes-split").rounded(px(10.)).border_1().border_color(t.line).overflow_hidden().bg(t.s1).child(hunks)
}
