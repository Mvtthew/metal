//! One run of a workflow (screens.md 3.22, 3.23): the graph of its steps, the overview under it
//! (figures, gates, changes), and the page of one step.

use super::figures;
use super::workflow_graph;
use super::workflow_library::kind_icon;
use super::*;
use crate::ui::components::{mono_font, Btn, BtnKind, BtnSize, Notice, NoticeKind, TagKind, live_figure, section_label, tag};
use crate::ui::data::{KvList, agent_link};
use crate::ui::forms::{IconMenu, MenuEntry, MenuOption, TextArea};
use crate::ui::glyph::{Status as GlyphStatus, agent_word, glyph, glyph_tip};
use crate::ui::icons::icon;
use crate::ui::layout::{HeaderSpec, declare_header};
use crate::ui::theme::{Tokens, tokens};

/// The colour of a step card's state line.
fn tone_color(tone: Tone, t: &Tokens) -> Hsla {
    match tone {
        Tone::Warning => t.amb_tx,
        Tone::Danger => t.red,
        Tone::Muted => t.mu,
        Tone::Accent | Tone::Plain => t.tx2,
    }
}

/// The third line of a step card: who works on it (or the role it will have), what it repeats over
/// and where it works. `None` when there is nothing to say.
pub fn step_detail_line(run: &WorkflowRun, step: &StepRun, agents: &[AgentInfo], runs: &[WorkflowRun]) -> Option<String> {
    let who = match step_who(step, agents) {
        Some(who) if who == "No agent yet" => step.role.clone(),
        other => other,
    };
    let own = |id: &str| run.steps.iter().position(|s| s.id == id).map(|ix| ix + 1);
    let tree = step.in_worktree_of.as_deref().and_then(own).map(|n| format!("works in the worktree of {n}"));
    let parts: Vec<String> = [who, step_progress_line(run, step, runs), step_for_each_line(run, step), tree].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// The segments of the progress bar under a step with items: one per item, done or not.
pub fn item_segments(step: &StepRun) -> Vec<WorkflowItemStatus> {
    step.items.as_ref().map(|items| items.iter().map(|i| i.status).collect()).unwrap_or_default()
}

/// "1 \u{b7} Collect changes" for each step the step needs, or "Nothing".
pub fn needs_labels(run: &WorkflowRun, step: &StepRun) -> String {
    if step.needs.is_empty() {
        return "Nothing".into();
    }
    step.needs
        .iter()
        .map(|id| match run.steps.iter().enumerate().find(|(_, s)| s.id == *id) {
            Some((ix, s)) => step_label(ix, &s.title),
            None => id.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl AppView {
    /// The ids of the agents with an open question for the user.
    pub(in crate::view) fn asking_ids(&self) -> Vec<&str> {
        self.pending_questions().map(|q| q.agent_id.as_str()).collect()
    }

    /// The tag with a run's status; a paused run says so in place of "Running".
    fn run_status_tag(run: &WorkflowRun, cx: &App) -> Div {
        if shows_paused(run) {
            return tag("Paused", TagKind::Paused, None, cx);
        }
        let kind = match run.status {
            RunStatus::Running => TagKind::Info,
            RunStatus::Interrupted => TagKind::Amber,
            RunStatus::Done => TagKind::Success,
            RunStatus::Failed => TagKind::Invalid,
            RunStatus::Stopped => TagKind::Neutral,
        };
        tag(run_status_label(run.status), kind, None, cx)
    }

    /// The page of one run: title, notices, the graph and what is under it.
    pub(in crate::view) fn render_run_page(&self, run: &WorkflowRun, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let state = &self.workflows;
        let run_id = run.id.clone();
        let pausing = state.busy(|c| matches!(c, Call::Pause { run_id: r, step_id: None } if *r == run_id));
        let stopping = state.busy(|c| matches!(c, Call::Stop { run_id: r } if *r == run_id));

        // What the header offers: Pause, Stop and Add step, as the run allows.
        let mut spec = HeaderSpec::new()
            .back("Back", cx.listener(|this, _: &ClickEvent, _, cx| this.close_run_page(cx)))
            .title(run_title(run))
            .subtitle(run_subtitle(run, now))
            .title_badge(Self::run_status_tag(run, cx));
        if can_resume_run(run) {
            let id = run.id.clone();
            spec = spec.action(
                Btn::new("wf-resume-run", "Resume run")
                    .kind(BtnKind::Primary)
                    .icon("play")
                    .disabled(pausing)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pause_workflow(id.clone(), None, true, cx))),
            );
        }
        if pause_run_label(run).is_some() {
            let (id, resume) = (run.id.clone(), run.paused);
            spec = spec.action(
                Btn::new("wf-pause-run", if resume { "Resume" } else { "Pause" })
                    .kind(if resume { BtnKind::Primary } else { BtnKind::Ghost })
                    .icon(if resume { "play" } else { "pause" })
                    .disabled(pausing)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pause_workflow(id.clone(), None, resume, cx))),
            );
        }
        if can_stop_run(run) {
            let id = run.id.clone();
            spec = spec.action(
                Btn::new("wf-stop-run", "Stop\u{2026}")
                    .kind(BtnKind::Destructive)
                    .icon("circle-stop")
                    .disabled(stopping)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_confirm(Some(Confirm::StopRun(id.clone())), cx))),
            );
        }
        if can_add_step(run) {
            let id = run.id.clone();
            spec = spec.action(
                Btn::new("wf-add-step", "Add step")
                    .icon("plus")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.request_form(id.clone(), FormMode::Add, Vec::new(), cx))),
            );
        }
        declare_header(cx, spec);

        // Notices: where the run belongs, what happened to it, what went wrong with a button.
        let mut notices: Vec<AnyElement> = Vec::new();
        if let Some((line, parent_id)) = part_of_line(run, &state.runs).zip(run.parent_run_id.clone()) {
            let step_id = run.parent_step_id.clone();
            notices.push(
                Notice::new("wf-part-of", NoticeKind::Info, line)
                    .action(Btn::new("wf-open-parent", "Open parent run").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| match &step_id {
                            Some(step_id) => this.open_run(parent_id.clone(), step_id.clone(), cx),
                            None => this.select_pick(Pick::Run(parent_id.clone()), window, cx),
                        },
                    )))
                    .into_any_element(),
            );
        }
        if let Some(note) = run.note.clone().filter(|n| !n.trim().is_empty()) {
            notices.push(Notice::new("wf-run-note", NoticeKind::Info, note).into_any_element());
        }
        for (ix, error) in [state.errors.get(&ErrorKey::Stop(run.id.clone())), state.errors.get(&ErrorKey::Pause(run.id.clone(), None))].into_iter().flatten().enumerate() {
            notices.push(Notice::new(("wf-run-error", ix), NoticeKind::Error, error.clone()).into_any_element());
        }

        let asking = self.asking_ids();
        let ids: Vec<(&str, &[String])> = run.steps.iter().map(|s| (s.id.as_str(), s.needs.as_slice())).collect();
        let graph = workflow_graph::layout(&ids);
        let chosen = state.step.as_ref().filter(|(r, _)| *r == run.id).map(|(_, s)| s.as_str());
        let picked = picked_step(run, chosen);
        let cards: Vec<AnyElement> = run.steps.iter().enumerate().map(|(ix, step)| self.render_step_card(run, step, ix, picked.is_some_and(|p| p.id == step.id), &asking, cx)).collect();
        let canvas = div()
            .id("wf-graph")
            .flex_none()
            .w_full()
            .h(px(270.))
            .overflow_scroll()
            .track_scroll(&self.scrolls.handle(format!("wf-graph:{}", run.id)))
            .border_b_1()
            .border_color(t.line)
            .child(workflow_graph::graph_canvas(&graph, t.line2, cards));

        let lower = match (state.form.as_ref().filter(|f| f.run_id == run.id), picked) {
            (Some(form), _) => self.render_run_step_form(run, form, cx),
            (None, Some(step)) => self.render_step_page(run, step, now, cx),
            (None, None) => self.render_run_overview(run, now, cx),
        };

        div()
            .id("wf-run-page")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .when(!notices.is_empty(), |page| page.child(div().flex().flex_col().flex_none().gap(px(8.)).px(px(18.)).pt(px(12.)).children(notices)))
            .child(canvas)
            .child(div().id("wf-run-lower").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scrolls.handle(format!("wf-run-lower:{}", run.id))).child(lower))
            .into_any_element()
    }

    /// One step as a card of the graph: number and title, its state, a line of detail.
    fn render_step_card(&self, run: &WorkflowRun, step: &StepRun, ix: usize, selected: bool, asking: &[&str], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let shown = shown_step(step, &self.workflows.runs);
        let look = step_look(&shown, &self.agents, asking);
        let status = step_glyph(&shown, &self.agents, asking);
        let border = if selected {
            t.ac
        } else {
            match look.border {
                Tone::Warning => t.amb_line,
                Tone::Danger => t.red_line,
                _ => t.line2,
            }
        };
        let segments = item_segments(step);
        let (run_id, step_id) = (run.id.clone(), step.id.clone());
        div()
            .id(("wf-step", ix))
            .flex()
            .flex_col()
            .gap(px(4.))
            .size_full()
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(t.s1)
            .overflow_hidden()
            .cursor_pointer()
            .hover(move |s| s.bg(t.s2))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_none().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child((ix + 1).to_string()))
                    .child(icon(kind_icon(step.kind), 13., t.mu))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if look.dim { t.mu } else { t.tx })
                            .child(step.title.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(glyph(status, 14., cx))
                    .child(div().min_w_0().truncate().text_size(px(11.5)).text_color(tone_color(look.text, &t)).child(step_state_line(&shown, &self.agents, asking))),
            )
            .when_some(step_detail_line(run, step, &self.agents, &self.workflows.runs), |card, line| {
                card.child(div().min_w_0().truncate().text_size(px(11.)).text_color(t.mu).child(line))
            })
            .when(!segments.is_empty(), |card| {
                let done = t.status(GlyphStatus::Done);
                card.child(div().flex().gap(px(3.)).children(segments.into_iter().map(move |status| {
                    div().flex_1().h(px(4.)).rounded(px(2.)).bg(match status {
                        WorkflowItemStatus::Done => done,
                        WorkflowItemStatus::Running => t.ac,
                        WorkflowItemStatus::Failed => t.red,
                        _ => t.s3,
                    })
                })))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_step(run_id.clone(), step_id.clone(), cx)))
            .into_any_element()
    }

    // ---- under the graph -----------------------------------------------------------

    /// With no step picked: figures, the gates that wait, and the changes made to the run.
    fn render_run_overview(&self, run: &WorkflowRun, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (label, value, since) = running_for(run, now);
        let figure = |fig: Div| div().flex().flex_col().flex_1().min_w(px(150.)).child(fig);
        let gates: Vec<(usize, &StepRun)> = run.steps.iter().enumerate().filter(|(_, s)| s.kind == StepKind::Gate && s.status == StepStatus::Gate && run.status == RunStatus::Running).collect();
        let changes = changes_newest_first(run);
        // A run with no entry in the sidecar's figures (or an older sidecar) shows dashes.
        let usage = figures::workflow_usage(self.usage.as_ref(), &run.id);
        let tokens_card = match usage {
            Some(u) => {
                let tip: SharedString = figures::cost_tip(&u.totals).into();
                live_figure("Tokens", super::figure_views::count_tokens(SharedString::from(format!("wf-fig-tokens-{}", run.id)), figures::tokens_all(&u.totals)), Some(format!("{} est.", figures::cost_short(&u.totals)).into()), cx)
                    .id("run-tokens")
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
            }
            None => live_figure("Tokens", "\u{2014}", None, cx).id("run-tokens"),
        };
        let lines_card = match usage.and_then(|u| u.lines.as_ref()) {
            Some(l) => live_figure("Lines", super::figure_views::lines_span_counting(&format!("wf-fig-lines-{}", run.id), l.added, l.removed, cx), Some(figures::files_label(l.files).into()), cx),
            None => live_figure("Lines", "\u{2014}", None, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(18.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(figure(live_figure("Progress", format!("{} / {}", done_steps(run), run.steps.len()), Some("steps done".into()), cx)))
                    .child(figure(live_figure(label, value, Some(since.into()), cx)))
                    .child(figure(div().size_full().child(tokens_card)))
                    .child(figure(lines_card)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(14.))
                    .when(!gates.is_empty(), |row| {
                        row.child(div().flex().flex_col().flex_1().min_w(px(320.)).gap(px(10.)).children(gates.into_iter().map(|(ix, step)| self.render_gate_card(run, step, ix, cx))))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(320.))
                            .gap(px(2.))
                            .px(px(14.))
                            .py(px(12.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(t.line)
                            .bg(t.s1)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .pb(px(4.))
                                    .child(section_label("Changes to this run", cx))
                                    .child(div().flex_1())
                                    .child(div().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(changes.len().to_string())),
                            )
                            .when(changes.is_empty(), |card| card.child(div().py(px(5.)).text_size(px(12.5)).text_color(t.mu).child("Nothing has changed yet. Starting, pausing and editing the run are listed here.")))
                            .children(changes.into_iter().enumerate().map(|(i, change)| {
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(10.))
                                    .py(px(5.))
                                    .when(i > 0, |row| row.border_t_1().border_color(t.line))
                                    .child(div().flex_none().w(px(40.)).font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(resume_time::clock(&change.time)))
                                    .child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(relative(1.4)).text_color(t.tx).child(change.text.clone()))
                            })),
                    ),
            )
            .into_any_element()
    }

    /// A gate that waits: the amber card, as on the Needs-you screen, with note, Approve and Reject.
    fn render_gate_card(&self, run: &WorkflowRun, step: &StepRun, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let since = step.started_at.as_deref().and_then(|time| shell::time_label(time, resume_time::now_epoch()));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.amb_line)
            .bg(t.amb_card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(icon("door-open", 14., t.amb_tx))
                    .child(div().min_w_0().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(format!("Step {} \u{b7} {}", ix + 1, step.title)))
                    .child(tag("Waiting at gate", TagKind::Amber, None, cx))
                    .child(div().flex_1())
                    .when_some(since, |row, since| row.child(div().text_size(px(11.)).text_color(t.mu).child(format!("since {since}")))),
            )
            .when(!step.prompt.trim().is_empty(), |card| card.child(div().text_size(px(12.5)).line_height(relative(1.5)).text_color(t.tx2).child(step.prompt.clone())))
            .child(self.render_gate_actions(&run.id, &step.id, "run", None, cx))
            .into_any_element()
    }

    /// The note box with Approve and Reject of a waiting gate, and the last error. `extra` is put
    /// after the buttons.
    pub(in crate::view) fn render_gate_actions(&self, run_id: &str, step_id: &str, prefix: &str, extra: Option<AnyElement>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let key = (run_id.to_string(), step_id.to_string());
        let busy = self.workflows.busy(|c| matches!(c, Call::Gate { run_id: r, step_id: s } if *r == key.0 && *s == key.1));
        let error = self.workflows.errors.get(&ErrorKey::Gate(key.0.clone(), key.1.clone())).cloned();
        let (approve_run, approve_step) = (run_id.to_string(), step_id.to_string());
        let (reject_run, reject_step) = (run_id.to_string(), step_id.to_string());
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when_some(self.workflows.gate_notes.get(&key), |col, input| col.child(TextArea::new(input).rows(2)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Btn::new(SharedString::from(format!("{prefix}-gate-approve-{run_id}-{step_id}")), "Approve")
                            .kind(BtnKind::NeedsYou)
                            .icon("check")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve_gate(approve_run.clone(), approve_step.clone(), true, cx))),
                    )
                    .child(
                        Btn::new(SharedString::from(format!("{prefix}-gate-reject-{run_id}-{step_id}")), "Reject")
                            .kind(BtnKind::Outline)
                            .icon("x")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve_gate(reject_run.clone(), reject_step.clone(), false, cx))),
                    )
                    .when_some(extra, |row, extra| row.child(div().flex_1()).child(extra)),
            )
            .when_some(error, |col, error| col.child(div().text_size(px(12.)).text_color(t.red).child(error)))
    }

    // ---- one step --------------------------------------------------------------------

    /// The page of one step: what it is and how it stands on the left, its prompt, notes and result
    /// on the right.
    fn render_step_page(&self, run: &WorkflowRun, step: &StepRun, _now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let asking = self.asking_ids();
        let shown = shown_step(step, &self.workflows.runs);
        let status = step_glyph(&shown, &self.agents, &asking);
        let look = step_look(&shown, &self.agents, &asking);
        let ix = run.steps.iter().position(|s| s.id == step.id).unwrap_or(0);
        let max_height = 220.;
        let gate_waiting = step.status == StepStatus::Gate && run.status == RunStatus::Running;

        let (kind_label, kind_value) = kind_field(step);
        let kind_text = match step.kind {
            StepKind::Agent => format!("Agent \u{b7} {kind_value} role"),
            StepKind::Gate => "Gate \u{b7} you".to_string(),
            StepKind::Workflow => format!("Workflow \u{b7} {kind_value}"),
        };
        let _ = kind_label;
        let mut kv = KvList::new().label_width(120.).row("Kind", kind_text).row("Depends on", needs_labels(run, step));
        if let Some(source) = step.for_each.as_deref() {
            let (source_ix, source_step) = run.steps.iter().enumerate().find(|(_, s)| s.id == source).map(|(i, s)| (i, Some(s))).unwrap_or((0, None));
            let label = match source_step {
                Some(s) => step_label(source_ix, &s.title),
                None => source.to_string(),
            };
            let count = step.items.as_ref().map(|items| format!(" ({} items)", items.len())).unwrap_or_default();
            kv = kv.row("For each item from", format!("{label} \u{b7} result field{count}"));
        }
        if let Some(tree) = step.in_worktree_of.as_deref() {
            let label = run.steps.iter().enumerate().find(|(_, s)| s.id == tree).map_or(tree.to_string(), |(i, s)| step_label(i, &s.title));
            kv = kv.row("Runs in", format!("the worktree of step {label}"));
        }
        if step.kind == StepKind::Agent && step.items.is_none() {
            let agents: Vec<AnyElement> = step
                .agent_ids
                .iter()
                .enumerate()
                .filter_map(|(i, id)| self.agents.iter().find(|a| a.id == *id).map(|a| (i, a)))
                .map(|(i, agent)| {
                    let id = agent.id.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(glyph(GlyphStatus::from(agent.status), 12., cx))
                        .child(agent_link(("wf-agent", i), agent.name.clone(), cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_agent(id.clone(), cx))))
                        .child(div().text_size(px(11.5)).text_color(t.mu).child(agent_word(agent).to_lowercase()))
                        .into_any_element()
                })
                .collect();
            kv = kv.row(
                "Agents",
                if agents.is_empty() { div().text_color(t.mu).child(no_agents_text(step)).into_any_element() } else { div().flex().flex_col().gap(px(3.)).children(agents).into_any_element() },
            );
        }
        if step.kind == StepKind::Workflow {
            let children: Vec<AnyElement> = child_runs(step, &self.workflows.runs)
                .into_iter()
                .enumerate()
                .map(|(i, child)| {
                    let id = child.id.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().min_w_0().text_size(px(12.5)).child(child_run_line(child)))
                        .child(
                            Btn::new(("wf-child-run", i), "Open run")
                                .kind(BtnKind::Ghost)
                                .size(BtnSize::Small)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.select_pick(Pick::Run(id.clone()), window, cx))),
                        )
                        .into_any_element()
                })
                .collect();
            kv = kv.row("Runs", if children.is_empty() { div().text_color(t.mu).child("None yet").into_any_element() } else { div().flex().flex_col().gap(px(3.)).children(children).into_any_element() });
        }

        // Items of a for-each step, one row each.
        let items = step.items.as_ref().filter(|items| !items.is_empty()).map(|items| {
            let rows: Vec<AnyElement> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let worker = item_worker_text(item, &self.agents, &self.workflows.runs);
                    let worker_id = item.agent_id.clone().filter(|id| self.agents.iter().any(|a| a.id == *id));
                    let outcome = item_outcome_text(item).map(str::to_string).unwrap_or_else(|| item_status_label(item.status).to_string());
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_h(px(32.))
                        .when(i > 0, |row| row.border_t_1().border_color(t.line))
                        .child(div().flex_none().w(px(120.)).truncate().text_size(px(12.5)).text_color(t.tx).child(item.text.clone()))
                        .child(glyph_tip(("wf-item-glyph", i), step_status_glyph(item_step_status(item.status)), 14., cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(if item.status == WorkflowItemStatus::Failed { t.red } else { t.tx2 })
                                .child(outcome),
                        )
                        .child(match (worker, worker_id) {
                            (Some(name), Some(id)) => div()
                                .flex_none()
                                .w(px(110.))
                                .child(agent_link(("wf-item-agent", i), name, cx).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_agent(id.clone(), cx))))
                                .into_any_element(),
                            (Some(name), None) => div().flex_none().w(px(110.)).text_size(px(12.)).text_color(t.mu).child(name).into_any_element(),
                            (None, _) => div().flex_none().w(px(110.)).into_any_element(),
                        })
                        .into_any_element()
                })
                .collect();
            div().flex().flex_col().pt(px(4.)).child(section_label("Items", cx)).children(rows)
        });

        let pause = pause_step_label(run, step).map(|label| {
            let (run_id, step_id, resume) = (run.id.clone(), step.id.clone(), step.paused);
            let busy = self.workflows.busy(|c| matches!(c, Call::Pause { run_id: r, step_id: Some(s) } if *r == run_id && *s == step_id));
            Btn::new("wf-step-pause", label)
                .size(BtnSize::Small)
                .icon(if resume { "play" } else { "pause" })
                .disabled(busy)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pause_workflow(run_id.clone(), Some(step_id.clone()), resume, cx)))
        });
        let pause_error = self.workflows.errors.get(&ErrorKey::Pause(run.id.clone(), Some(step.id.clone()))).cloned();
        let step_error = self.workflows.errors.get(&ErrorKey::StepEdit(run.id.clone(), step.id.clone())).cloned();
        let edit_busy = self.workflows.busy(|c| matches!(c, Call::EditStep { run_id, step_id, .. } if *run_id == run.id && *step_id == step.id));

        let left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.))
            .gap(px(10.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.line)
            .bg(t.s1)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(step_label(ix, &step.title)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(glyph(status, 14., cx))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(tone_color(look.text, &t)).child(step_state_line(&shown, &self.agents, &asking))),
                    )
                    .child(div().flex_1())
                    .children(pause),
            )
            .when_some(pause_error, |card, error| card.child(Notice::new("wf-step-pause-error", NoticeKind::Error, error)))
            .child(kv)
            .children(items)
            .when(can_change_step(run, step), |card| {
                let me = cx.entity();
                let (run_id, step_id) = (run.id.clone(), step.id.clone());
                let (edit_run, edit_step) = (run_id.clone(), step_id.clone());
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pt(px(4.))
                        .child(
                            Btn::new("wf-step-edit", "Edit step\u{2026}")
                                .size(BtnSize::Small)
                                .icon("square-pen")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.request_form(edit_run.clone(), FormMode::Edit(edit_step.clone()), Vec::new(), cx))),
                        )
                        .child(IconMenu::new("wf-step-more", "ellipsis", "More").menu({
                            let can_gate = can_gate_before(run, step);
                            move || {
                                let (a, b, c) = (me.clone(), me.clone(), me.clone());
                                let ids = [(run_id.clone(), step_id.clone()), (run_id.clone(), step_id.clone()), (run_id.clone(), step_id.clone())];
                                let mut entries = Vec::new();
                                if can_gate {
                                    let (r, s) = ids[0].clone();
                                    entries.push(MenuEntry::item(MenuOption::new("Add a gate before").icon("door-open").on_click(move |_, _, cx| {
                                        let (r, s) = (r.clone(), s.clone());
                                        a.update(cx, |this, cx| this.edit_step(r, s, true, cx));
                                    })));
                                }
                                let (r, s) = ids[1].clone();
                                entries.push(MenuEntry::item(MenuOption::new("Add step after").icon("plus").on_click(move |_, _, cx| {
                                    let (r, s) = (r.clone(), s.clone());
                                    b.update(cx, |this, cx| this.request_form(r, FormMode::Add, vec![s], cx));
                                })));
                                let (r, s) = ids[2].clone();
                                entries.push(MenuEntry::item(MenuOption::new("Remove step\u{2026}").icon("trash-2").destructive().on_click(move |_, _, cx| {
                                    let (r, s) = (r.clone(), s.clone());
                                    c.update(cx, |this, cx| this.set_confirm(Some(Confirm::RemoveStep { run_id: r, step_id: s }), cx));
                                })));
                                entries
                            }
                        }))
                        .child(div().text_size(px(11.5)).text_color(t.mu).child("Only steps that haven\u{2019}t started can change."))
                        .when(edit_busy, |row| row.child(div().text_size(px(11.5)).text_color(t.mu).child("Working\u{2026}"))),
                )
            })
            .when_some(step_error, |card, error| card.child(Notice::new("wf-step-edit-error", NoticeKind::Error, error)));

        let prompt_box = |text: String| {
            div()
                .id(("wf-text", ix))
                .w_full()
                .max_h(px(max_height))
                .overflow_y_scroll()
                .track_scroll(&self.scrolls.handle(format!("wf-text:{}:{ix}", run.id)))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(t.s2)
                .text_size(px(12.5))
                .line_height(relative(1.5))
                .text_color(t.tx2)
                .child(text)
        };
        let result = result_text(step).map(str::to_string);
        let result_waits = match (step.status, step.items.as_ref()) {
            (StepStatus::Done | StepStatus::Failed | StepStatus::Skipped | StepStatus::Stopped, _) => None,
            (_, Some(items)) if !items.is_empty() => Some(format!("Appears when all {} items finish.", items.len())),
            _ => Some("Appears when the step finishes.".to_string()),
        };
        let right = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(300.))
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.s1)
                    .when(!step.prompt.trim().is_empty(), |card| card.child(section_label(if step.kind == StepKind::Gate { "Text shown at the gate" } else { "Prompt" }, cx)).child(prompt_box(step.prompt.clone())))
                    .when_some(step.note.clone().filter(|n| !n.trim().is_empty()), |card, note| {
                        card.child(section_label("Note from the agents", cx)).child(div().text_size(px(12.5)).line_height(relative(1.5)).text_color(t.tx2).child(note))
                    })
                    .when(step.kind != StepKind::Gate, |card| {
                        card.child(section_label("Result", cx)).child(match (result, result_waits) {
                            (Some(result), _) => div()
                                .id(("wf-result", ix))
                                .w_full()
                                .max_h(px(max_height))
                                .overflow_y_scroll()
                                .track_scroll(&self.scrolls.handle(format!("wf-result:{}:{ix}", run.id)))
                                .px(px(10.))
                                .py(px(8.))
                                .rounded(px(6.))
                                .bg(t.s2)
                                .text_size(px(12.5))
                                .child(markdown(SharedString::from(format!("wf-result-md-{}-{}", run.id, step.id)), result))
                                .into_any_element(),
                            (None, Some(waits)) => div().text_size(px(12.5)).text_color(t.mu).child(waits).into_any_element(),
                            (None, None) => div().text_size(px(12.5)).text_color(t.mu).child("This step left no result.").into_any_element(),
                        })
                    }),
            )
            .when(gate_waiting, |col| col.child(self.render_gate_card(run, step, ix, cx)))
            .when(!gate_waiting && self.workflows.errors.contains_key(&ErrorKey::Gate(run.id.clone(), step.id.clone())), |col| {
                col.child(Notice::new("wf-gate-error", NoticeKind::Error, self.workflows.errors[&ErrorKey::Gate(run.id.clone(), step.id.clone())].clone()))
            });

        div().flex().flex_wrap().items_start().gap(px(14.)).px(px(18.)).py(px(14.)).child(left).child(right).into_any_element()
    }
}

/// The glyph of a step status (an item has the status of a step in that state).
pub fn step_status_glyph(status: StepStatus) -> GlyphStatus {
    match status {
        StepStatus::Pending => GlyphStatus::NotStarted,
        StepStatus::Running => GlyphStatus::Running,
        StepStatus::Gate => GlyphStatus::NeedsApproval,
        StepStatus::Done => GlyphStatus::Done,
        StepStatus::Failed => GlyphStatus::Error,
        StepStatus::Skipped => GlyphStatus::Skipped,
        StepStatus::Stopped => GlyphStatus::Stopped,
    }
}

#[cfg(test)]
mod tests {
    use super::{item_segments, needs_labels, step_detail_line, step_status_glyph};
    use crate::ui::glyph::Status;
    use core::prelude::v1::test;
    use metal_protocol::{RunStatus, StartedBy, StepKind, StepRun, StepStatus, WorkflowItem, WorkflowItemStatus, WorkflowRun};

    fn step(id: &str, title: &str, status: StepStatus) -> StepRun {
        StepRun {
            id: id.into(),
            title: title.into(),
            kind: StepKind::Agent,
            role: Some("Reviewer".into()),
            prompt: String::new(),
            needs: vec![],
            in_worktree_of: None,
            for_each: None,
            items: None,
            workflow: None,
            child_run_ids: vec![],
            status,
            agent_ids: vec![],
            started_at: None,
            ended_at: None,
            result: None,
            note: None,
            paused: false,
        }
    }

    fn run(steps: Vec<StepRun>) -> WorkflowRun {
        WorkflowRun {
            id: "r1".into(),
            number: 15,
            name: "release-check".into(),
            status: RunStatus::Running,
            input: String::new(),
            started_by: StartedBy { agent_id: None, name: "You".into() },
            parent_agent_id: None,
            parent_run_id: None,
            parent_step_id: None,
            parent_item: None,
            started_at: "2026-12-07T21:30:00.000+01:00".into(),
            ended_at: None,
            note: None,
            steps,
            changes: vec![],
            paused: false,
        }
    }

    #[test]
    fn needs_are_named_with_the_number_of_the_step() {
        let mut review = step("review", "Review per crate", StepStatus::Pending);
        review.needs = vec!["collect".into(), "changelog".into()];
        let r = run(vec![step("collect", "Collect changes", StepStatus::Done), step("changelog", "Write changelog", StepStatus::Done), review.clone()]);
        assert_eq!(needs_labels(&r, &review), "1 \u{b7} Collect changes, 2 \u{b7} Write changelog");
        assert_eq!(needs_labels(&r, &r.steps[0]), "Nothing");
    }

    #[test]
    fn a_pending_step_names_its_role_and_worktree_in_its_detail_line() {
        let mut tag = step("tag", "Tag and push", StepStatus::Pending);
        tag.role = Some("Developer".into());
        tag.in_worktree_of = Some("collect".into());
        let r = run(vec![step("collect", "Collect changes", StepStatus::Done), tag.clone()]);
        assert_eq!(step_detail_line(&r, &tag, &[], &[]).as_deref(), Some("Developer \u{b7} works in the worktree of 1"));
    }

    #[test]
    fn a_step_with_items_draws_one_segment_per_item() {
        let mut review = step("review", "Review", StepStatus::Running);
        let item = |index, status| WorkflowItem { index, text: format!("c{index}"), status, agent_id: None, run_id: None, result: None, note: None };
        review.items = Some(vec![item(1, WorkflowItemStatus::Done), item(2, WorkflowItemStatus::Running)]);
        assert_eq!(item_segments(&review), vec![WorkflowItemStatus::Done, WorkflowItemStatus::Running]);
        assert!(item_segments(&step("a", "A", StepStatus::Done)).is_empty());
    }

    #[test]
    fn step_statuses_have_their_glyphs() {
        assert_eq!(step_status_glyph(StepStatus::Pending), Status::NotStarted);
        assert_eq!(step_status_glyph(StepStatus::Gate), Status::NeedsApproval);
        assert_eq!(step_status_glyph(StepStatus::Failed), Status::Error);
    }
}
