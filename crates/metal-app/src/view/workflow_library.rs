//! The lists of the Workflows area (screens.md 3.21): the library with its review cards and the
//! runs aside, the Runs tab, and the confirmations of the area's destructive actions.

use super::*;
use crate::ui::components::{mono_font, Btn, BtnKind, BtnSize, ConfirmTone, IconBtn, Notice, NoticeKind, TagKind, confirmation, empty_state, section_label, tag};
use crate::ui::feedback::modal;
use crate::ui::forms::{IconMenu, MenuEntry, MenuOption, TextArea};
use crate::ui::glyph::glyph_tip;
use crate::ui::icons::icon;
use crate::ui::layout::{AreaScreen, HeaderSpec, HeaderTab, declare_header, is_narrow};
use crate::ui::theme::tokens;

/// The icon of a step kind: a bot for an agent, a door for a gate, the workflow icon for a nested one.
pub fn kind_icon(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Agent => "bot",
        StepKind::Gate => "door-open",
        StepKind::Workflow => "workflow",
    }
}

/// The label of a step chip: its title, "\u{d7}n" when it runs once per item.
pub fn chip_label(step: &StepDef) -> String {
    if step.for_each.is_some() { format!("{} \u{d7}n", step.title) } else { step.title.clone() }
}

/// What a workflow in review adds to the project, line by line: "+ step 3 \u{b7} Tester \u{b7} \u{201c}Run
/// cargo deny\u{2026}\u{201d}". The app holds no earlier version, so only a new file has such lines.
pub fn review_lines(def: &WorkflowDef) -> Vec<String> {
    if !def.review.as_ref().is_some_and(|r| r.is_new) {
        return Vec::new();
    }
    def.steps
        .iter()
        .enumerate()
        .map(|(ix, step)| {
            let who = match step.kind {
                StepKind::Agent => step.role.clone().unwrap_or_else(|| "Agent".into()),
                StepKind::Gate => "Gate".into(),
                StepKind::Workflow => format!("Runs {}", step.workflow.as_deref().unwrap_or("(none)")),
            };
            let text = step.prompt.lines().next().unwrap_or("").trim();
            let text: String = if text.chars().count() > 90 { format!("{}\u{2026}", text.chars().take(89).collect::<String>()) } else { text.to_string() };
            if text.is_empty() { format!("+ step {} \u{b7} {who} \u{b7} {}", ix + 1, step.title) } else { format!("+ step {} \u{b7} {who} \u{b7} \u{201c}{text}\u{201d}", ix + 1) }
        })
        .collect()
}

impl AppView {
    /// The whole Workflows screen: the editor, one run, or the lists, and over them the question of a
    /// destructive action.
    pub(in crate::view) fn render_workflows(&self, _window_width: f32, _window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.workflows;
        let body = if state.ed.is_open() {
            self.render_workflow_editor(cx)
        } else if let Some(run) = state.open.as_deref().and_then(|id| state.run(id)) {
            self.render_run_page(run, cx)
        } else {
            self.render_workflow_lists(cx)
        };
        div().relative().flex().flex_col().flex_1().min_w_0().h_full().w_full().child(body).children(self.render_workflow_modal(cx)).into_any_element()
    }

    /// The Library and Runs tabs, with their header and the runs aside.
    fn render_workflow_lists(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let state = &self.workflows;
        let groups = groups(&state.workflows, &state.runs);
        let narrow = is_narrow(self.shell.window_width);
        let live = groups.running.len();
        let tab = state.tab;

        let spec = HeaderSpec::new()
                .tab(
                    HeaderTab::new("wf-tab-library", "Library", tab == WfTab::Library)
                        .count(groups.library.len())
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_workflow_tab(WfTab::Library, cx))),
                )
                .tab({
                    let tab_runs = HeaderTab::new("wf-tab-runs", "Runs", tab == WfTab::Runs).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_workflow_tab(WfTab::Runs, cx)));
                    if live > 0 { tab_runs.count(format!("{live} live")) } else { tab_runs }
                })
                .action(IconBtn::new("wf-refresh", "refresh-cw", "Refresh the library").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_workflows(cx))))
                .action(
                    Btn::new("wf-new", "New workflow")
                        .kind(BtnKind::Primary)
                        .icon("plus")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_workflow(window, cx))),
                );
        declare_header(cx, spec);

        let error = state.ed.error().map(|error| {
            Notice::new("wf-error", NoticeKind::Error, error.to_string())
                .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.workflows.ed.clear_error();
                    cx.notify();
                }))
                .into_any_element()
        });

        let screen = AreaScreen::new("wf-lists").scrolls(&self.scrolls, if tab == WfTab::Library { "wf-lists/library" } else { "wf-lists/runs" }).narrow(narrow);
        let screen = match tab {
            WfTab::Library => screen.detail(self.render_library(&groups, error, now, cx)).aside(320., self.render_runs_aside(&groups, now, cx)),
            WfTab::Runs => screen.detail(self.render_runs_tab(&groups, error, now, cx)),
        };
        div().flex().flex_1().min_h_0().w_full().bg(t.bg).child(screen).into_any_element()
    }

    /// The Library tab: review cards, then one card per file.
    fn render_library(&self, groups: &Groups, error: Option<AnyElement>, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let state = &self.workflows;
        let mut col = div().flex().flex_col().gap(px(8.)).px(px(18.)).py(px(16.)).children(error);
        if groups.library.is_empty() {
            let action = Btn::new("wf-empty-new", "New workflow")
                .kind(BtnKind::Primary)
                .icon("plus")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_workflow(window, cx)))
                .into_any_element();
            return col
                .child(empty_state(
                    "workflow",
                    "No workflows yet",
                    "A workflow is a YAML file in .metal/workflows/ of the project or in ~/.config/metal/workflows/: steps for agents, gates for you, and other workflows. Write one here, or an agent writes one and it waits here for your review before it can run.",
                    Some(action),
                    cx,
                ))
                .into_any_element();
        }
        for def in groups.library.iter().filter(|d| in_review(d) && d.error.is_none()) {
            col = col.child(self.render_review_card(def, now, cx));
        }
        col = col.child(div().pt(px(6.)).child(section_label("Library \u{b7} this project and global", cx)));
        for def in &groups.library {
            col = col.child(if def.error.is_some() { self.render_invalid_card(def, cx) } else { self.render_library_card(def, &state.runs, now, cx) });
        }
        let _ = t;
        col.into_any_element()
    }

    pub(in crate::view) fn scope_tag(source: WorkflowSource, cx: &App) -> Div {
        match source {
            WorkflowSource::Project => tag("This project", TagKind::Neutral, Some("folder-open"), cx),
            WorkflowSource::Global => tag("Global", TagKind::Neutral, Some("globe"), cx),
        }
    }

    /// A workflow an agent wrote or changed, with what to do about it.
    fn render_review_card(&self, def: &WorkflowDef, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let Some(review) = def.review.as_ref() else { return div().into_any_element() };
        let name = def.name.clone();
        let busy = self.workflows.busy(|c| matches!(c, Call::Review { name: n } if *n == name));
        let error = self.workflows.errors.get(&ErrorKey::Review(def.name.clone())).cloned();
        let lines = review_lines(def);
        let (approve_name, run_name, reject_name) = (def.name.clone(), def.name.clone(), def.name.clone());
        div()
            .id(SharedString::from(format!("wf-review-{}", def.name)))
            .flex()
            .flex_col()
            .gap(px(9.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.ac_line)
            .bg(t.s1)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(tag(format!("Needs review \u{b7} {}", def.name), TagKind::Info, Some("eye"), cx))
                    .child(Self::scope_tag(def.source, cx))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.tx2).child(review_notice(review, now))),
            )
            .when(!lines.is_empty(), |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.inp)
                        .bg(t.code_bg)
                        .font_family(mono_font(cx))
                        .text_size(px(11.5))
                        .text_color(t.add)
                        .children(lines.into_iter().map(|line| div().min_w_0().truncate().child(line))),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Btn::new("wf-review-approve", "Approve")
                            .kind(BtnKind::Primary)
                            .icon("check")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.review_workflow(approve_name.clone(), true, cx))),
                    )
                    .child(
                        Btn::new("wf-review-run", "Approve and run")
                            .icon("play")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.workflows.starting = Some(run_name.clone());
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_right().text_size(px(11.5)).text_color(t.mu).child(reject_caption(review)))
                    .child(
                        Btn::new("wf-review-reject", "Reject\u{2026}")
                            .kind(BtnKind::Destructive)
                            .icon("x")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_confirm(Some(Confirm::Reject(reject_name.clone())), cx))),
                    ),
            )
            .when_some(error, |card, error| card.child(div().text_size(px(12.)).text_color(t.red).child(error)))
            .into_any_element()
    }

    /// One library file: name, scope, what it is for and how its last run stands, its actions, and
    /// the steps as chips.
    fn render_library_card(&self, def: &WorkflowDef, runs: &[WorkflowRun], now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let me = cx.entity();
        let name = def.name.clone();
        let status = library_status(&def.name, runs, now);
        let starting = self.workflows.starting.as_deref() == Some(def.name.as_str());
        let selected = self.workflows.selected.as_deref() == Some(def.name.as_str());
        let reviewing = in_review(def);

        let mut chips: Vec<AnyElement> = Vec::new();
        for (ix, step) in def.steps.iter().enumerate() {
            if ix > 0 {
                chips.push(icon("chevron-right", 12., t.fa).into_any_element());
            }
            chips.push(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(20.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.s2)
                    .text_size(px(11.))
                    .text_color(t.tx2)
                    .whitespace_nowrap()
                    .child(icon(kind_icon(step.kind), 12., t.mu))
                    .child(chip_label(step))
                    .into_any_element(),
            );
        }

        let (run_name, edit_name, copy_name, more_name) = (name.clone(), name.clone(), name.clone(), name.clone());
        div()
            .id(SharedString::from(format!("wf-lib-{}", def.name)))
            .flex()
            .flex_col()
            .gap(px(7.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(if selected { t.ac_line } else { t.line })
            .bg(if selected { t.sel } else { t.s1 })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(def.name.clone()))
                    .child(Self::scope_tag(def.source, cx))
                    .when(reviewing, |row| row.child(tag("Needs review", TagKind::Info, Some("eye"), cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(t.mu)
                            .child(if def.description.trim().is_empty() { status.clone() } else { format!("{} \u{b7} {status}", def.description.trim()) }),
                    )
                    .child(
                        Btn::new(SharedString::from(format!("wf-run-{}", def.name)), "Run\u{2026}")
                            .size(BtnSize::Small)
                            .icon("play")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_start_row(run_name.clone(), cx))),
                    )
                    .child(
                        IconBtn::new(SharedString::from(format!("wf-edit-{}", def.name)), "square-pen", "Edit")
                            .small()
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.edit_workflow(edit_name.clone(), window, cx))),
                    )
                    .child(
                        IconBtn::new(SharedString::from(format!("wf-copy-{}", def.name)), "copy", "Duplicate")
                            .small()
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.duplicate_workflow(copy_name.clone(), window, cx))),
                    )
                    .child(IconMenu::new(SharedString::from(format!("wf-more-{}", def.name)), "ellipsis", "More").menu(move || {
                        let (me, name) = (me.clone(), more_name.clone());
                        vec![MenuEntry::item(
                            MenuOption::new("Remove\u{2026}").icon("trash-2").destructive().on_click(move |_, _, cx| {
                                let name = name.clone();
                                me.update(cx, |this, cx| this.ask_remove_workflow(name, cx));
                            }),
                        )]
                    })),
            )
            .child(div().flex().flex_wrap().items_center().gap(px(3.)).children(chips))
            .when(starting, |card| card.child(self.render_start_row(def, cx)))
            .into_any_element()
    }

    /// "What should this run work on?" with Start run and Cancel, under the steps of a card.
    fn render_start_row(&self, def: &WorkflowDef, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let name = def.name.clone();
        let busy = self.workflows.busy(|c| matches!(c, Call::Start { name: n } if *n == name));
        let error = self.workflows.errors.get(&ErrorKey::Start(def.name.clone())).cloned();
        let (start_name, cancel_name) = (def.name.clone(), def.name.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(10.))
            .pb(px(2.))
            .border_t_1()
            .border_dashed()
            .border_color(t.line2)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .id(SharedString::from(format!("wf-input-{}", def.name)))
                            .flex_1()
                            .min_w_0()
                            .children(self.workflows.inputs.get(&def.name).map(|input| TextArea::new(input).rows(2))),
                    )
                    .child(
                        Btn::new(SharedString::from(format!("wf-start-{}", def.name)), if in_review(def) { "Approve and run" } else { "Start run" })
                            .kind(BtnKind::Primary)
                            .icon("play")
                            .key("\u{2318}\u{21b5}")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.start_workflow(start_name.clone(), cx))),
                    )
                    .child(
                        Btn::new(SharedString::from(format!("wf-start-cancel-{}", def.name)), "Cancel")
                            .kind(BtnKind::Ghost)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_start_row(cancel_name.clone(), cx))),
                    ),
            )
            .when_some(error, |col, error| col.child(div().text_size(px(12.)).text_color(t.red).child(error)))
            .into_any_element()
    }

    /// A file that does not parse: what is wrong, and the two things to do about it.
    fn render_invalid_card(&self, def: &WorkflowDef, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (open_path, remove_name) = (def.path.clone(), def.name.clone());
        let file = if def.path.is_empty() { format!("{}.yaml", def.name) } else { def.path.rsplit('/').next().unwrap_or(&def.path).to_string() };
        div()
            .id(SharedString::from(format!("wf-invalid-{}", def.name)))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.red_line)
            .bg(t.s1)
            .child(icon("triangle-alert", 14., t.red))
            .child(div().flex_none().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(file))
            .child(tag("Invalid", TagKind::Invalid, None, cx))
            .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.tx2).child(def.error.clone().unwrap_or_default()))
            .when(!def.path.is_empty(), |row| {
                row.child(
                    Btn::new(SharedString::from(format!("wf-open-file-{}", def.name)), "Open file")
                        .kind(BtnKind::Ghost)
                        .size(BtnSize::Small)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_workflow_file(&open_path, cx))),
                )
            })
            .child(
                Btn::new(SharedString::from(format!("wf-remove-invalid-{}", def.name)), "Remove\u{2026}")
                    .kind(BtnKind::Destructive)
                    .size(BtnSize::Small)
                    .icon("trash-2")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_workflow(remove_name.clone(), cx))),
            )
            .into_any_element()
    }

    // ---- runs ------------------------------------------------------------------

    /// One run in a list: glyph, "name #n" with a "needs you" tag, where it is, who started it.
    fn render_run_row(&self, run: &WorkflowRun, depth: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let id = run.id.clone();
        let needs = waits_at_gate(run);
        let title = if depth > 0 { format!("\u{21b3} {}", run_title(run)) } else { run_title(run) };
        div()
            .id(SharedString::from(format!("wf-run-row-{}", run.id)))
            .flex()
            .gap(px(8.))
            .pl(px(10. + 18. * depth as f32))
            .pr(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(if needs { t.amb_line } else { hsla(0., 0., 0., 0.) })
            .bg(if needs { t.amb_tint } else { hsla(0., 0., 0., 0.) })
            .cursor_pointer()
            .hover(move |s| s.bg(if needs { t.amb_tint } else { t.s2 }))
            .child(div().pt(px(2.)).child(glyph_tip(SharedString::from(format!("wf-run-glyph-{}", run.id)), run_glyph(run), 14., cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(title))
                            .when(needs, |row| row.child(tag("needs you", TagKind::Amber, None, cx))),
                    )
                    .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.tx2).child(aside_line(run)))
                    .child(div().min_w_0().truncate().text_size(px(11.)).text_color(t.fa).child(aside_by_line(run, &self.workflows.runs, now))),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.select_pick(Pick::Run(id.clone()), window, cx)))
            .into_any_element()
    }

    /// The rows of the runs lists: running first, then recent, each with its child runs under it.
    fn run_rows(&self, groups: &Groups, now: i64, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for run in groups.running.iter().chain(&groups.recent) {
            rows.push(self.render_run_row(run, 0, now, cx));
            for (depth, child) in groups.descendants(&run.id) {
                rows.push(self.render_run_row(child, depth, now, cx));
            }
        }
        rows
    }

    /// The aside of the Library tab: "Runs \u{b7} live and recent".
    fn render_runs_aside(&self, groups: &Groups, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let rows = self.run_rows(groups, now, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .px(px(6.))
                    .pb(px(6.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Runs"))
                    .child(div().text_size(px(12.)).text_color(t.mu).child("live and recent")),
            )
            .when(rows.is_empty(), |col| {
                col.child(div().px(px(6.)).text_size(px(12.)).line_height(relative(1.5)).text_color(t.mu).child(
                    "No runs yet. A run starts when you press Run\u{2026} on a workflow, or when an agent starts one. It is listed here while it runs and after it ends.",
                ))
            })
            .children(rows)
            .into_any_element()
    }

    /// The Runs tab: the same rows, at the width of the centre.
    fn render_runs_tab(&self, groups: &Groups, error: Option<AnyElement>, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.run_rows(groups, now, cx);
        let col = div().flex().flex_col().gap(px(4.)).px(px(18.)).py(px(16.)).children(error);
        if rows.is_empty() {
            return col
                .child(empty_state(
                    "workflow",
                    "No runs yet",
                    "A run starts when you press Run\u{2026} on a workflow in the library, or when an agent starts one. It is listed here while it runs and after it ends.",
                    None,
                    cx,
                ))
                .into_any_element();
        }
        col.child(div().flex().flex_col().gap(px(2.)).max_w(px(720.)).children(rows)).into_any_element()
    }

    // ---- confirmations -----------------------------------------------------------

    /// The question of the destructive action that waits for an answer, over the screen.
    fn render_workflow_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = &self.workflows;
        let cancel = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            Btn::new(id, label).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.workflows.confirm = None;
                this.workflows.ed.confirm_remove = None;
                this.workflows.ed.leave_dismiss();
                cx.notify();
            }))
        };
        let dialog = if let Some(confirm) = state.confirm.clone() {
            match confirm {
                Confirm::StopRun(run_id) => {
                    let run = state.run(&run_id)?;
                    let id = run_id.clone();
                    confirmation(
                        ConfirmTone::Destructive,
                        format!("Stop {}?", run_title(run)),
                        "Stops the agents working on its steps and ends the steps that have not finished. Steps that are done and their results stay in the run. A stopped run cannot be resumed.",
                        vec![
                            cancel("wf-stop-cancel", "Cancel", cx).into_any_element(),
                            Btn::new("wf-stop-confirm", "Stop run")
                                .kind(BtnKind::ConfirmDestructive)
                                .icon("circle-stop")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.workflows.confirm = None;
                                    this.stop_workflow(id.clone(), cx);
                                }))
                                .into_any_element(),
                        ],
                        cx,
                    )
                }
                Confirm::RemoveStep { run_id, step_id } => {
                    let run = state.run(&run_id)?;
                    let (ix, step) = run.steps.iter().enumerate().find(|(_, s)| s.id == step_id)?;
                    let (r, s) = (run_id.clone(), step_id.clone());
                    confirmation(
                        ConfirmTone::Destructive,
                        format!("Remove step {}?", step_label(ix, &step.title)),
                        "The step is taken out of this run only; the workflow file stays as it is. Its prompt is lost.",
                        vec![
                            cancel("wf-remove-step-cancel", "Cancel", cx).into_any_element(),
                            Btn::new("wf-remove-step-confirm", "Remove step")
                                .kind(BtnKind::ConfirmDestructive)
                                .icon("trash-2")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.workflows.confirm = None;
                                    this.edit_step(r.clone(), s.clone(), false, cx);
                                }))
                                .into_any_element(),
                        ],
                        cx,
                    )
                }
                Confirm::Reject(name) => {
                    let def = state.workflows.iter().find(|w| w.name == name)?;
                    let review = def.review.as_ref()?;
                    let body = if review.is_new {
                        format!("Deletes {}. The workflow is gone and nothing of it stays.", if def.path.is_empty() { format!("{}.yaml", def.name) } else { def.path.clone() })
                    } else {
                        format!("Puts back the version of {} from before {} changed it. The change is lost.", def.name, review.by)
                    };
                    let n = name.clone();
                    confirmation(
                        ConfirmTone::Destructive,
                        format!("Reject {name}?"),
                        body,
                        vec![
                            cancel("wf-reject-cancel", "Cancel", cx).into_any_element(),
                            Btn::new("wf-reject-confirm", "Reject")
                                .kind(BtnKind::ConfirmDestructive)
                                .icon("x")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.workflows.confirm = None;
                                    this.review_workflow(n.clone(), false, cx);
                                }))
                                .into_any_element(),
                        ],
                        cx,
                    )
                }
            }
        } else if let Some(name) = state.ed.confirm_remove.clone() {
            let def = state.workflows.iter().find(|w| w.name == name)?;
            let busy = state.busy(|c| matches!(c, Call::Delete { name: n } if *n == name));
            let path = if def.path.is_empty() { format!("{}.yaml", def.name) } else { def.path.clone() };
            confirmation(
                ConfirmTone::Destructive,
                format!("Remove {name}?"),
                format!("Deletes {path}. {}", workflow_editor::remove_text(def)),
                vec![
                    cancel("wf-remove-cancel", "Cancel", cx).into_any_element(),
                    Btn::new("wf-remove-confirm", "Remove")
                        .kind(BtnKind::ConfirmDestructive)
                        .icon("trash-2")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_workflow(cx)))
                        .into_any_element(),
                ],
                cx,
            )
        } else {
            return self.render_leave_modal(cx);
        };
        Some(
            modal(
                "wf-scrim",
                dialog,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.workflows.confirm = None;
                    this.workflows.ed.confirm_remove = None;
                    this.workflows.ed.leave_dismiss();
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
    use super::{chip_label, kind_icon, review_lines};
    use core::prelude::v1::test;
    use metal_protocol::{StepDef, StepKind, WorkflowDef, WorkflowReview, WorkflowSource};

    fn step(id: &str, kind: StepKind, role: Option<&str>, prompt: &str, for_each: Option<&str>) -> StepDef {
        StepDef {
            id: id.into(),
            title: id.to_uppercase(),
            kind,
            role: role.map(str::to_string),
            prompt: prompt.into(),
            needs: vec![],
            in_worktree_of: None,
            for_each: for_each.map(str::to_string),
            workflow: None,
        }
    }

    fn def(is_new: Option<bool>, steps: Vec<StepDef>) -> WorkflowDef {
        WorkflowDef {
            name: "dep-bump".into(),
            source: WorkflowSource::Project,
            description: String::new(),
            steps,
            error: None,
            review: is_new.map(|is_new| WorkflowReview { by: "Leader #1".into(), agent_id: "a".into(), time: "2026-12-07T21:40:00.000+01:00".into(), is_new }),
            updated_at: None,
            path: ".metal/workflows/dep-bump.yaml".into(),
            layers: vec![],
        }
    }

    #[test]
    fn a_step_chip_names_the_step_and_marks_a_repeat() {
        assert_eq!(chip_label(&step("review", StepKind::Agent, Some("Reviewer"), "x", Some("collect"))), "REVIEW \u{d7}n");
        assert_eq!(chip_label(&step("tag", StepKind::Agent, Some("Developer"), "x", None)), "TAG");
        assert_eq!(kind_icon(StepKind::Agent), "bot");
        assert_eq!(kind_icon(StepKind::Gate), "door-open");
        assert_eq!(kind_icon(StepKind::Workflow), "workflow");
    }

    #[test]
    fn only_a_new_file_in_review_lists_its_steps_as_additions() {
        let steps = vec![step("a", StepKind::Agent, Some("Tester"), "Run cargo deny check.\nMore.", None), step("b", StepKind::Gate, None, "", None)];
        let lines = review_lines(&def(Some(true), steps.clone()));
        assert_eq!(lines, vec!["+ step 1 \u{b7} Tester \u{b7} \u{201c}Run cargo deny check.\u{201d}".to_string(), "+ step 2 \u{b7} Gate \u{b7} B".to_string()]);
        // A changed file has no earlier version to compare with, a file not in review has no review.
        assert!(review_lines(&def(Some(false), steps.clone())).is_empty());
        assert!(review_lines(&def(None, steps)).is_empty());
    }

    #[test]
    fn a_long_first_line_is_cut() {
        let long = "x".repeat(200);
        let lines = review_lines(&def(Some(true), vec![step("a", StepKind::Agent, Some("Tester"), &long, None)]));
        assert!(lines[0].chars().count() < 120 && lines[0].contains('\u{2026}'));
    }
}
