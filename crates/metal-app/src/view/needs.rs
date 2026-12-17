//! Everything that waits for the user: approvals, questions, held spawns and workflow gates. One
//! list ([`collect`]) feeds the sidebar cards, the tray above Master's chat and the Needs you screen,
//! and they all act on the same state. The counting and ordering are pure and unit tested.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{Approval, ApprovalDecision, ApprovalStatus, Hold, HoldStatus, Question, QuestionStatus, Screenshot, ScreenshotStatus, StepRun, WorkflowRun};

use super::shell::{Route, duration_label, time_label};
use super::workflows::waiting_gates;
use super::{AppView, registry, resume_time, workflows};
use crate::ui::components::{Btn, BtnKind, BtnSize, TagKind, empty_state, mono_font, tag};
use crate::ui::layout::{AreaScreen, HeaderSpec, HeaderTab, declare_header, is_narrow};
use crate::ui::glyph::{Status, glyph};
use crate::ui::icons::icon;
use crate::ui::motion::{self, Arrivals, spec};
use crate::ui::theme::tokens;

/// A waiting item that was just resolved: it stays on screen while its card collapses and fades.
#[derive(Clone, Debug)]
pub struct Leaving {
    pub item: NeedItem,
    /// Where it was in the list of the frame before (oldest first), and how long that list was.
    pub index: usize,
    pub prev_len: usize,
    pub start_ms: f64,
}

impl Leaving {
    /// How far it has gone, 0 to 1, on the "item resolved" curve.
    pub fn progress(&self, now_ms: f64) -> f32 {
        spec::RESOLVE.curve.sample(((now_ms - self.start_ms) / f64::from(spec::RESOLVE.ms)).clamp(0., 1.) as f32)
    }

    pub fn over(&self, now_ms: f64) -> bool {
        now_ms - self.start_ms >= f64::from(spec::RESOLVE.ms)
    }
}

/// The items of `prev` that are not in `now`: what was answered, allowed, denied or expired since the
/// last frame, with their place in `prev`.
pub fn resolved_since(prev: &[NeedItem], now: &[NeedItem]) -> Vec<(usize, NeedItem)> {
    prev.iter().enumerate().filter(|(_, p)| !now.iter().any(|n| n.id == p.id && n.kind == p.kind)).map(|(i, p)| (i, p.clone())).collect()
}

/// The four things that can wait.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NeedKind {
    Approval,
    Question,
    Hold,
    Gate,
    Screenshot,
    /// The mockups of a run that wait for a decision.
    Design,
}

/// One waiting item, reduced to what the three places show.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NeedItem {
    pub kind: NeedKind,
    /// The id of the approval, question or hold; "run:step" for a gate.
    pub id: String,
    /// The agent that waits; none for a gate.
    pub agent_id: Option<String>,
    /// The agent's name; the run's name and number for a gate.
    pub name: String,
    /// When it started to wait (ISO).
    pub time: String,
    /// The second line of a sidebar card: the call, the question, the reason, the step.
    pub text: String,
    /// The run and the step of a gate.
    pub gate: Option<(String, String)>,
}

impl NeedItem {
    /// The icon of a sidebar card.
    pub fn icon(&self) -> &'static str {
        match self.kind {
            NeedKind::Approval => "shield-alert",
            NeedKind::Question => "message-circle-question",
            NeedKind::Hold => "unplug",
            NeedKind::Gate => "door-open",
            NeedKind::Screenshot => "image",
            NeedKind::Design => "layout-template",
        }
    }

    /// The word after the name on a sidebar card.
    pub fn word(&self) -> &'static str {
        match self.kind {
            NeedKind::Approval => "approval",
            NeedKind::Question => "question",
            NeedKind::Hold => "held",
            NeedKind::Gate => "gate",
            NeedKind::Screenshot => "screenshot",
            NeedKind::Design => "design",
        }
    }

    /// "Developer #1 · approval".
    pub fn card_title(&self) -> String {
        format!("{} \u{b7} {}", self.name, self.word())
    }
}

/// One item per run that has pending mockups: how many, and the tasks they block.
pub fn design_needs(screenshots: &[Screenshot], tasks: &[proto::Task]) -> Vec<NeedItem> {
    let mut runs: Vec<&str> = Vec::new();
    for s in screenshots.iter().filter(|s| s.kind == proto::ScreenshotKind::Mockup && s.status == ScreenshotStatus::Pending) {
        if !runs.contains(&s.run_id.as_str()) {
            runs.push(&s.run_id);
        }
    }
    runs.into_iter()
        .map(|run| {
            let mut pending: Vec<&Screenshot> = screenshots.iter().filter(|s| s.run_id == run && s.kind == proto::ScreenshotKind::Mockup && s.status == ScreenshotStatus::Pending).collect();
            pending.sort_by_key(|s| epoch_of(&s.created_at));
            let first = pending[0];
            let mut blocked: Vec<u64> = pending.iter().flat_map(|s| s.task_ids.iter().copied()).filter(|id| tasks.iter().any(|t| t.id == *id && t.design == proto::TaskDesign::Required)).collect();
            blocked.sort_unstable();
            blocked.dedup();
            let n = pending.len();
            let mut text = format!("{n} mockup{} to review", if n == 1 { "" } else { "s" });
            if !blocked.is_empty() {
                text.push_str(&format!(" \u{2014} blocks {}", blocked.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", ")));
            }
            NeedItem { kind: NeedKind::Design, id: run.to_string(), agent_id: Some(first.agent_id.clone()), name: first.agent.clone(), time: first.created_at.clone(), text, gate: None }
        })
        .collect()
}

fn epoch_of(time: &str) -> i64 {
    resume_time::parse_iso(time).map_or(0, |t| t.epoch)
}

/// Every waiting item, longest waiting first. Equal times keep the order approvals, questions,
/// held spawns, gates. The list is empty exactly when nothing waits.
pub fn collect(approvals: &[Approval], questions: &[Question], holds: &[Hold], gates: &[(&WorkflowRun, &StepRun)], screenshots: &[Screenshot]) -> Vec<NeedItem> {
    let mut items: Vec<NeedItem> = Vec::new();
    items.extend(approvals.iter().filter(|a| a.status == ApprovalStatus::Pending).map(|a| NeedItem {
        kind: NeedKind::Approval,
        id: a.id.clone(),
        agent_id: Some(a.agent_id.clone()),
        name: a.agent_name.clone(),
        time: a.time.clone(),
        text: a.summary.clone(),
        gate: None,
    }));
    items.extend(questions.iter().filter(|q| q.status == QuestionStatus::Pending).map(|q| NeedItem {
        kind: NeedKind::Question,
        id: q.id.clone(),
        agent_id: Some(q.agent_id.clone()),
        name: q.agent_name.clone(),
        time: q.time.clone(),
        text: q.text.clone(),
        gate: None,
    }));
    items.extend(holds.iter().filter(|h| registry::hold_is_open(h)).map(|h| NeedItem {
        kind: NeedKind::Hold,
        id: h.id.clone(),
        agent_id: Some(h.agent_id.clone()),
        name: h.agent_name.clone(),
        time: h.time.clone(),
        text: h.reason.clone(),
        gate: None,
    }));
    items.extend(gates.iter().map(|(run, step)| NeedItem {
        kind: NeedKind::Gate,
        id: format!("{}:{}", run.id, step.id),
        agent_id: None,
        name: format!("{} #{}", run.name, run.number),
        time: step.started_at.clone().unwrap_or_else(|| run.started_at.clone()),
        text: step.title.clone(),
        gate: Some((run.id.clone(), step.id.clone())),
    }));
    items.extend(screenshots.iter().filter(|s| s.status == ScreenshotStatus::Pending && s.kind == proto::ScreenshotKind::Screenshot).map(|s| NeedItem {
        kind: NeedKind::Screenshot,
        id: s.id.clone(),
        agent_id: Some(s.agent_id.clone()),
        name: s.agent.clone(),
        time: s.created_at.clone(),
        text: if s.note.is_empty() { s.title.clone() } else { format!("{} \u{2014} {}", s.title, s.note) },
        gate: None,
    }));
    items.sort_by_key(|item| epoch_of(&item.time));
    items
}

/// How many items wait.
pub fn waiting_total(items: &[NeedItem]) -> usize {
    items.len()
}

/// What the sidebar shows: the newest three, and how many more there are.
#[derive(Debug, PartialEq, Eq)]
pub struct SidebarCards<'a> {
    pub shown: Vec<&'a NeedItem>,
    pub more: usize,
}

/// The sidebar lists the waiting items newest first and shows three of them.
pub fn sidebar_cards(items: &[NeedItem]) -> SidebarCards<'_> {
    let shown: Vec<&NeedItem> = items.iter().rev().take(3).collect();
    SidebarCards { more: items.len() - shown.len(), shown }
}

/// Whether an agent has an item waiting (the amber dot of the Crew).
pub fn agent_waits(items: &[NeedItem], agent_id: &str) -> bool {
    items.iter().any(|i| i.agent_id.as_deref() == Some(agent_id))
}

/// How a resolved item ended, for the colour of its tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// Allowed, answered, connected.
    Good,
    /// Denied.
    Bad,
    /// Cancelled, expired, started without.
    Neutral,
}

/// One line of the "Last 20 resolved" list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedItem {
    /// The outcome tag: "Allowed", "Denied", "Answered", "Expired", "Connected", "Started without", "Cancelled".
    pub label: &'static str,
    pub outcome: Outcome,
    /// The agent the item was about.
    pub who: String,
    /// When it was asked, or for a hold when it ended (ISO).
    pub time: String,
    /// The call, the answer or the server.
    pub detail: String,
}

/// How many resolved items the list keeps.
pub const RESOLVED_KEEP: usize = 20;

/// The resolved approvals, questions and holds, newest first, at most [`RESOLVED_KEEP`].
pub fn resolved_items(approvals: &[Approval], questions: &[Question], holds: &[Hold]) -> Vec<ResolvedItem> {
    let mut out: Vec<ResolvedItem> = Vec::new();
    for a in approvals.iter().filter(|a| a.status != ApprovalStatus::Pending) {
        let (label, outcome) = match a.status {
            ApprovalStatus::Allowed => ("Allowed", Outcome::Good),
            ApprovalStatus::Cancelled => ("Cancelled", Outcome::Neutral),
            ApprovalStatus::Denied | ApprovalStatus::Pending => ("Denied", Outcome::Bad),
        };
        let detail = if a.status == ApprovalStatus::Cancelled { format!("{} \u{b7} the agent was stopped before you answered", a.summary) } else { a.summary.clone() };
        out.push(ResolvedItem { label, outcome, who: a.agent_name.clone(), time: a.time.clone(), detail });
    }
    for q in questions.iter().filter(|q| q.status != QuestionStatus::Pending) {
        let (label, outcome, detail) = match (&q.status, &q.answer) {
            (QuestionStatus::Answered, Some(answer)) => ("Answered", Outcome::Good, answer.clone()),
            (QuestionStatus::Answered, None) => ("Answered", Outcome::Good, q.text.clone()),
            _ => ("Expired", Outcome::Neutral, format!("Question unanswered: {}", q.text)),
        };
        out.push(ResolvedItem { label, outcome, who: q.agent_name.clone(), time: q.time.clone(), detail });
    }
    for h in holds.iter().filter(|h| h.status != HoldStatus::Open) {
        let (label, outcome) = match h.status {
            HoldStatus::Connected => ("Connected", Outcome::Good),
            HoldStatus::Skipped => ("Started without", Outcome::Neutral),
            HoldStatus::Cancelled | HoldStatus::Open => ("Cancelled", Outcome::Neutral),
        };
        out.push(ResolvedItem {
            label,
            outcome,
            who: h.agent_name.clone(),
            time: h.resolved_at.clone().unwrap_or_else(|| h.time.clone()),
            detail: format!("{} on {}", h.server, h.account),
        });
    }
    out.sort_by_key(|item| std::cmp::Reverse(epoch_of(&item.time)));
    out.truncate(RESOLVED_KEEP);
    out
}

/// The subtitle of the Needs you header.
pub fn needs_subtitle(count: usize) -> String {
    if count == 0 { "Nothing is waiting".into() } else { "The asking agent waits; everything else keeps working".into() }
}

impl AppView {
    /// Works out the motion of the waiting items for this frame: which cards are new (they slide in),
    /// which were resolved since the last frame (they collapse out), and whether the count grew (it
    /// pops). Nothing animates on the first frame or while Reduce motion is on (a new card then
    /// only fades).
    pub(super) fn update_needs_motion(&mut self, needs: &[NeedItem], window: &mut Window, cx: &mut Context<Self>) {
        let now = motion::now_ms(cx);
        let reduced = motion::reduced(cx);
        if self.shell.needs_seen.is_some_and(|seen| needs.len() > seen) {
            self.shell.needs_gen += 1;
        }
        self.shell.needs_seen = Some(needs.len());
        self.shell.pop = motion::entering(window, cx, ("needs-pop", self.shell.needs_gen), self.shell.needs_gen > 0, spec::COUNT_POP);

        let arrivals = Arrivals::begin(window, cx, "needs-cards");
        self.shell.card_phases = needs.iter().map(|i| (format!("{:?}:{}", i.kind, i.id), arrivals.phase(window, cx, &format!("{:?}:{}", i.kind, i.id), spec::CARD_IN))).collect();

        // Items that were there last frame and are gone now collapse out; the list is empty on the first frame.
        if !reduced && !arrivals.is_baseline() {
            let prev_len = self.shell.needs_prev.len();
            for (index, item) in resolved_since(&self.shell.needs_prev, needs) {
                if !self.shell.leaving.iter().any(|l| l.item.id == item.id && l.item.kind == item.kind) {
                    self.shell.leaving.push(Leaving { item, index, prev_len, start_ms: now });
                }
            }
        }
        self.shell.leaving.retain(|l| !l.over(now) && !needs.iter().any(|n| n.id == l.item.id && n.kind == l.item.kind));
        self.shell.needs_prev = needs.to_vec();
        motion::Frames::while_moving(!self.shell.leaving.is_empty(), window);
    }

    /// The items with the leaving ones put back where they were, each with how far it has gone (None
    /// for an item that is still waiting). `reversed` is for the sidebar, which lists newest first.
    pub(super) fn needs_with_leaving(&self, items: &[&NeedItem], reversed: bool, now_ms: f64) -> Vec<(NeedItem, Option<f32>)> {
        let mut list: Vec<(NeedItem, Option<f32>)> = items.iter().map(|i| ((*i).clone(), None)).collect();
        for g in &self.shell.leaving {
            let at = if reversed { g.prev_len.saturating_sub(g.index + 1) } else { g.index };
            list.insert(at.min(list.len()), (g.item.clone(), Some(g.progress(now_ms))));
        }
        list
    }

    /// A card in its list: new ones slide down 8 pt and fade in, a leaving one collapses its height
    /// and fades (the height it had when last drawn), and the height is remembered for next time.
    pub(super) fn card_slot(&self, item: &NeedItem, place: &str, leaving: Option<f32>, card: AnyElement) -> Div {
        let key = format!("{place}:{:?}:{}", item.kind, item.id);
        let heights = self.shell.heights.clone();
        let measure_key = key.clone();
        let measure = canvas(move |bounds, _, _| { heights.borrow_mut().insert(measure_key.clone(), f32::from(bounds.size.height)); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full();
        match leaving {
            Some(p) => {
                let height = self.shell.heights.borrow().get(&key).copied();
                let slot = div().min_w_0().overflow_hidden().opacity(1. - p).child(card);
                match height {
                    Some(h) => slot.h(px((h * (1. - p)).max(0.))),
                    None => slot,
                }
            }
            None => {
                let phase = self.shell.card_phases.get(&format!("{:?}:{}", item.kind, item.id)).copied().unwrap_or(motion::Phase::DONE);
                motion::enter(div().relative().min_w_0().child(card).child(measure), phase, motion::CARD_SLIDE)
            }
        }
    }

    /// Everything that waits, longest waiting first.
    pub(super) fn needs(&self) -> Vec<NeedItem> {
        let gates = waiting_gates(self.workflows.runs());
        let mut items = collect(&self.approvals, &self.questions, &self.holds, &gates, &self.screenshots);
        items.extend(design_needs(&self.screenshots, self.memory_tasks()));
        items.sort_by_key(|item| epoch_of(&item.time));
        items
    }

    /// Creates the answer box of every pending question that has none and drops the boxes of the
    /// others. Needs a window, so it runs at the start of `render` rather than when the event arrives.
    pub(super) fn sync_question_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending: Vec<String> = self.pending_questions().map(|q| q.id.clone()).collect();
        self.question_inputs.retain(|id, _| pending.contains(id));
        self.question_subs.retain(|id, _| pending.contains(id));
        for id in pending {
            if self.question_inputs.contains_key(&id) {
                continue;
            }
            let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Your answer\u{2026} long answers are fine. \u{2318}\u{21b5} sends"));
            let question_id = id.clone();
            let sub = cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, window, cx| {
                // Return adds a line; Cmd-Return answers.
                if matches!(ev, InputEvent::PressEnter { secondary: true, .. }) {
                    this.answer_question(question_id.clone(), window, cx);
                }
            });
            self.question_inputs.insert(id.clone(), input);
            self.question_subs.insert(id, sub);
        }
    }

    /// "Developer #1" as a link: opens the agent in the run panel.
    fn agent_link(&self, id: String, agent_id: String, name: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        div()
            .id(SharedString::from(id))
            .flex_none()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ac)
            .cursor_pointer()
            .child(name)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_agent(agent_id.clone(), cx)))
    }

    /// The amber card around one waiting item.
    fn need_card_frame(&self, cx: &App) -> Div {
        let t = tokens(cx);
        div().flex().flex_col().gap(px(7.)).min_w_0().px(px(12.)).py(px(11.)).rounded(px(12.)).border_1().border_color(t.amb_line).bg(t.amb_card)
    }

    /// The card of one waiting item, with its actions. `place` keeps element ids unique when the same
    /// item is drawn in two places.
    pub(super) fn render_need_card(&self, item: &NeedItem, place: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let waited = resume_time::parse_iso(&item.time).map(|at| format!("waiting {}", duration_label(now - at.epoch)));
        let mono = mono_font(cx);
        let waited_el = |waited: Option<String>| div().flex_none().font_family(mono.clone()).text_size(px(10.5)).text_color(t.fa).children(waited);
        match item.kind {
            NeedKind::Approval => {
                let Some(approval) = self.approvals.iter().find(|a| a.id == item.id).cloned() else { return div().into_any_element() };
                let role = self.agents.iter().find(|a| a.id == approval.agent_id).map(|a| a.role.clone()).unwrap_or_else(|| "role".into());
                let always = format!("Always for {}", capitalize(&role));
                let (allow_id, always_id, deny_id) = (approval.id.clone(), approval.id.clone(), approval.id.clone());
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(glyph(Status::NeedsApproval, 14., cx))
                            .child(self.agent_link(format!("{place}-link-{}", item.id), approval.agent_id.clone(), approval.agent_name.clone(), cx))
                            .child(div().text_size(px(12.)).text_color(t.amb_tx).child("wants approval"))
                            .child(div().flex_1())
                            .child(waited_el(waited)),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(t.inp)
                            .bg(t.code_bg)
                            .font_family(mono_font(cx))
                            .text_size(px(11.5))
                            .text_color(t.tx)
                            .child(approval.summary.clone()),
                    )
                    .child(div().text_size(px(11.5)).line_height(relative(1.4)).text_color(t.mu).child(approval.reason.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Btn::new(SharedString::from(format!("{place}-allow-{}", item.id)), "Allow once")
                                    .kind(BtnKind::NeedsYou)
                                    .key("\u{2318}\u{21b5}")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve(allow_id.clone(), ApprovalDecision::Allow, cx))),
                            )
                            .child(
                                Btn::new(SharedString::from(format!("{place}-always-{}", item.id)), always)
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve(always_id.clone(), ApprovalDecision::AllowAlways, cx))),
                            )
                            .child(div().flex_1())
                            .child(
                                Btn::new(SharedString::from(format!("{place}-deny-{}", item.id)), "Deny")
                                    .kind(BtnKind::Outline)
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resolve(deny_id.clone(), ApprovalDecision::Deny, cx))),
                            ),
                    )
                    .into_any_element()
            }
            NeedKind::Question => {
                let Some(question) = self.questions.iter().find(|q| q.id == item.id).cloned() else { return div().into_any_element() };
                let id = question.id.clone();
                let waited = waited.map(|w| w.trim_start_matches("waiting ").to_string());
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("message-circle-question", 14., t.amb_tx))
                            .child(self.agent_link(format!("{place}-link-{}", item.id), question.agent_id.clone(), question.agent_name.clone(), cx))
                            .child(div().text_size(px(12.)).text_color(t.amb_tx).child("asks you"))
                            .child(div().flex_1())
                            .child(waited_el(waited)),
                    )
                    .child(div().text_size(px(12.5)).line_height(relative(1.45)).text_color(t.tx).child(super::markdown(SharedString::from(format!("{place}-question-md-{}", item.id)), question.text.clone())))
                    .when_some(self.question_inputs.get(&question.id), |card, input| card.child(Textarea::new(input).h(px(64.))))
                    .child(
                        div().flex().items_center().gap(px(6.)).child(div().flex_1()).child(
                            Btn::new(SharedString::from(format!("{place}-answer-{}", item.id)), "Send")
                                .kind(BtnKind::Primary)
                                .icon("arrow-up")
                                .key("\u{2318}\u{21b5}")
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.answer_question(id.clone(), window, cx))),
                        ),
                    )
                    .into_any_element()
            }
            NeedKind::Hold => {
                let Some(hold) = self.holds.iter().find(|h| h.id == item.id).cloned() else { return div().into_any_element() };
                let since = time_label(&hold.time, now).map(|t| format!("since {t}"));
                let server = hold.server.clone();
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("unplug", 14., t.amb_tx))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(format!("Held spawn \u{b7} {} couldn't start", hold.agent_name)))
                            .child(waited_el(since)),
                    )
                    .child(div().text_size(px(12.)).line_height(relative(1.45)).text_color(t.tx2).child(hold.reason.clone()))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child("Checked before start, so the agent has not begun its task."))
                    .child(self.render_hold_actions(&hold, place, cx))
                    .child(
                        div()
                            .id(SharedString::from(format!("{place}-hold-registry-{}", item.id)))
                            .text_size(px(11.5))
                            .text_color(t.ac)
                            .cursor_pointer()
                            .child(format!("{server} in Tool servers"))
                            .on_click({
                                let server = server.clone();
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if this.open_screen(Route::Servers, cx) {
                                        this.mcp_selected = Some(server.clone());
                                    }
                                })
                            }),
                    )
                    .when_some(self.render_hold_error(&hold, cx), |card, error| card.child(error))
                    .into_any_element()
            }
            NeedKind::Screenshot => {
                let Some(shot) = self.screenshots.iter().find(|s| s.id == item.id).cloned() else { return div().into_any_element() };
                let id = shot.id.clone();
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("image", 14., t.amb_tx))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(item.card_title()))
                            .child(waited_el(waited)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .size(px(72.))
                                    .flex_none()
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(t.line2)
                                    .bg(t.s2)
                                    .child(img(std::path::PathBuf::from(&shot.path)).size_full().object_fit(ObjectFit::Cover)),
                            )
                            .child(div().flex_1().min_w_0().text_size(px(12.)).line_height(relative(1.45)).text_color(t.tx2).child(item.text.clone())),
                    )
                    .child(
                        div().flex().items_center().gap(px(6.)).child(
                            Btn::new(SharedString::from(format!("{place}-review-{}", item.id)), "Review")
                                .size(BtnSize::Small)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.screenshot_selected = Some(id.clone());
                                    this.open_screen(Route::Screenshots, cx);
                                })),
                        ),
                    )
                    .into_any_element()
            }
            NeedKind::Design => {
                let run_id = item.id.clone();
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("layout-template", 14., t.amb_tx))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(item.card_title()))
                            .child(waited_el(waited)),
                    )
                    .child(div().min_w_0().text_size(px(12.)).line_height(relative(1.45)).text_color(t.tx2).child(item.text.clone()))
                    .child(
                        div().flex().items_center().gap(px(6.)).child(
                            Btn::new(SharedString::from(format!("{place}-review-{}", item.id)), "Review")
                                .size(BtnSize::Small)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let first = this.screenshots.iter().find(|s| s.run_id == run_id && s.kind == proto::ScreenshotKind::Mockup && s.status == ScreenshotStatus::Pending).map(|s| s.id.clone());
                                    this.screenshot_selected = first;
                                    this.open_screen(Route::Designs, cx);
                                })),
                        ),
                    )
                    .into_any_element()
            }
            NeedKind::Gate => {
                let Some((run, step)) = waiting_gates(self.workflows.runs()).into_iter().find(|(r, s)| item.gate.as_ref() == Some(&(r.id.clone(), s.id.clone()))) else {
                    return div().into_any_element();
                };
                let (run_id, step_id) = (run.id.clone(), step.id.clone());
                let since = time_label(&item.time, now).map(|t| format!("since {t}"));
                let open = Btn::new(SharedString::from(format!("{place}-gate-open-{}", item.id)), "Open run")
                    .kind(BtnKind::Ghost)
                    .size(BtnSize::Small)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_run(run_id.clone(), step_id.clone(), cx)))
                    .into_any_element();
                self.need_card_frame(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("door-open", 14., t.amb_tx))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(format!("Gate \u{b7} {}", workflows::gate_title(run, step))))
                            .child(waited_el(since)),
                    )
                    .child(div().px(px(10.)).py(px(8.)).rounded(px(6.)).bg(t.s2).text_size(px(12.)).line_height(relative(1.45)).text_color(t.tx2).child(step.prompt.clone()))
                    .child(self.render_gate_actions(&run.id, &step.id, place, Some(open), cx))
                    .into_any_element()
            }
        }
    }

    /// The buttons of a hold: connect now when the sign-in is missing, start the agent without the
    /// server, stop the spawn.
    pub(super) fn render_hold_actions(&self, hold: &Hold, place: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let (server, account) = (hold.server.clone(), hold.account.clone());
        let can_connect = registry::hold_can_connect(hold, &self.mcp);
        let (skip_hold, skip_agent) = (hold.id.clone(), hold.agent_id.clone());
        let (cancel_hold, cancel_agent) = (hold.id.clone(), hold.agent_id.clone());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(can_connect, |row| {
                row.child(
                    Btn::new(SharedString::from(format!("{place}-hold-connect-{}", hold.id)), "Connect now")
                        .kind(BtnKind::NeedsYou)
                        .icon("globe")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.connect_mcp(&server, &account, cx))),
                )
            })
            .child(
                Btn::new(SharedString::from(format!("{place}-hold-skip-{}", hold.id)), "Start without it")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.skip_hold(&skip_hold, &skip_agent, cx))),
            )
            .child(
                Btn::new(SharedString::from(format!("{place}-hold-cancel-{}", hold.id)), "Cancel spawn")
                    .kind(BtnKind::Outline)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.cancel_hold(&cancel_hold, &cancel_agent, cx))),
            )
    }

    /// The error of a hold button, under the card.
    pub(super) fn render_hold_error(&self, hold: &Hold, cx: &App) -> Option<Div> {
        self.hold_error(hold).map(|error| div().text_size(px(11.5)).text_color(tokens(cx).red).child(error))
    }

    /// The tray above Master's chat: one card per waiting item in two columns; in a narrow window one
    /// card at a time with "1 of 2 waiting" and previous and next.
    pub(super) fn render_tray(&self, items: &[NeedItem], narrow: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if items.is_empty() {
            return None;
        }
        let t = tokens(cx);
        if narrow {
            let ix = self.shell.tray_ix.min(items.len() - 1);
            let count = items.len();
            return Some(
                div()
                    .id("tray-narrow")
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(6.))
                    .px(px(16.))
                    .py(px(10.))
                    .max_h(relative(0.42))
                    .overflow_y_scroll()
                    .track_scroll(&self.scrolls.handle("needs/tray-narrow"))
                    .border_b_1()
                    .border_color(t.line)
                    .when(count > 1, |col| {
                        col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(11.))
                                .text_color(t.mu)
                                .child(format!("{} of {count} waiting", ix + 1))
                                .child(div().flex_1())
                                .child(
                                    crate::ui::components::IconBtn::new("tray-prev", "chevron-left", "Previous")
                                        .small()
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.shell.tray_ix = (ix + count - 1) % count;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    crate::ui::components::IconBtn::new("tray-next", "chevron-right", "Next (\u{2318}])")
                                        .small()
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.shell.tray_ix = (ix + 1) % count;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .child({
                        let card = self.render_need_card(&items[ix], "tray", cx);
                        self.card_slot(&items[ix], "tray", None, card)
                    })
                    .into_any_element(),
            );
        }
        let now = motion::now_ms(cx);
        let refs: Vec<&NeedItem> = items.iter().collect();
        let cards: Vec<AnyElement> = self
            .needs_with_leaving(&refs, false, now)
            .into_iter()
            .map(|(item, leaving)| {
                let card = self.render_need_card(&item, "tray", cx);
                self.card_slot(&item, "tray", leaving, card).into_any_element()
            })
            .collect();
        Some(
            div()
                .id("tray")
                .grid()
                .grid_cols(2)
                .flex_none()
                .gap(px(12.))
                .px(px(18.))
                .py(px(12.))
                .max_h(relative(0.42))
                .overflow_y_scroll()
                .track_scroll(&self.scrolls.handle("needs/tray"))
                .bg(t.bg)
                .border_b_1()
                .border_color(t.line)
                .children(cards)
                .into_any_element(),
        )
    }

    /// The list of the last resolved items: outcome tag, who and when, then one line.
    fn render_resolved_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let items = resolved_items(&self.approvals, &self.questions, &self.holds);
        if items.is_empty() {
            return div().py(px(6.)).text_size(px(12.)).line_height(relative(1.45)).text_color(t.mu).child("Nothing resolved yet. Approvals, answers and connected servers are listed here, newest first.").into_any_element();
        }
        let rows: Vec<AnyElement> = items
            .into_iter()
            .enumerate()
            .map(|(ix, item)| {
                let kind = match item.outcome {
                    Outcome::Good => TagKind::Success,
                    Outcome::Bad => TagKind::Invalid,
                    Outcome::Neutral => TagKind::Neutral,
                };
                let icon_name = (item.label == "Expired").then_some("clock");
                div()
                    .id(("resolved", ix))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(tag(item.label, kind, icon_name, cx))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(item.who.clone()))
                            .child(div().flex_none().font_family(mono_font(cx)).text_size(px(10.5)).text_color(t.fa).child(time_label(&item.time, now).unwrap_or_default())),
                    )
                    .child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(t.tx2).max_h(px(34.)).overflow_hidden().child(item.detail))
                    .into_any_element()
            })
            .collect();
        div().flex().flex_col().children(rows).into_any_element()
    }

    /// The Needs you screen: the waiting items in the list and the last 20 resolved in the aside. The
    /// Resolved tab shows that list at full width.
    pub(super) fn render_needs_screen(&self, items: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let resolved_tab = super::screen_state::with(cx, |s| s.needs_resolved);
        let narrow = is_narrow(self.shell.window_width);
        let spec = HeaderSpec::new()
                .tab(HeaderTab::new("needs-tab-waiting", "Waiting", !resolved_tab).count(items.len()).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    super::screen_state::with(cx, |s| s.needs_resolved = false);
                    cx.notify();
                })))
                .tab(HeaderTab::new("needs-tab-resolved", "Resolved", resolved_tab).on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    super::screen_state::with(cx, |s| s.needs_resolved = true);
                    cx.notify();
                })))
                .action(Btn::new("needs-notification-settings", "Notification settings").kind(BtnKind::Ghost).icon("bell").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if this.open_screen(Route::Settings, cx) {
                        super::screen_state::with(cx, |s| s.settings_tab = super::settings::SettingsTab::Notifications);
                        cx.notify();
                    }
                })));
        declare_header(cx, spec);

        let history = self.render_resolved_list(cx);
        let aside_head = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .pb(px(4.))
            .child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(format!("Last {RESOLVED_KEEP} resolved")))
            .child(div().flex_1())
            .child(div().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(format!("{} shown", resolved_items(&self.approvals, &self.questions, &self.holds).len())));

        if resolved_tab {
            return AreaScreen::new("needs")
                .scrolls(&self.scrolls, "needs/resolved")
                .narrow(narrow)
                .detail(div().flex().flex_col().px(px(18.)).py(px(16.)).max_w(px(760.)).child(aside_head).child(history))
                .into_any_element();
        }
        let now = motion::now_ms(cx);
        let refs: Vec<&NeedItem> = items.iter().collect();
        let cards: Vec<AnyElement> = self
            .needs_with_leaving(&refs, false, now)
            .into_iter()
            .map(|(item, leaving)| {
                let card = self.render_need_card(&item, "needs", cx);
                self.card_slot(&item, "needs", leaving, card).into_any_element()
            })
            .collect();
        let detail = if cards.is_empty() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(px(18.))
                .py(px(40.))
                .child(empty_state(
                    "inbox",
                    "Nothing needs you",
                    "When an agent wants a tool its role doesn't pre-approve, asks you a question, can't start because a tool server isn't connected, or a workflow reaches a gate, it waits here, and the sidebar shows the count.",
                    None,
                    cx,
                ))
                .into_any_element()
        } else {
            div().flex().flex_col().gap(px(12.)).px(px(18.)).py(px(16.)).children(cards).into_any_element()
        };
        AreaScreen::new("needs")
            .scrolls(&self.scrolls, "needs/active")
            .narrow(narrow)
            .detail(detail)
            .aside(330., div().flex().flex_col().px(px(16.)).py(px(16.)).child(aside_head).child(history))
            .into_any_element()
    }
}

/// "developer" as "Developer".
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{NeedKind, Outcome, agent_waits, capitalize, collect, needs_subtitle, resolved_items, sidebar_cards, waiting_total};
    use metal_protocol::{Approval, ApprovalStatus, Hold, HoldStatus, Question, QuestionStatus};

    fn approval(id: &str, agent: &str, time: &str, status: ApprovalStatus) -> Approval {
        Approval {
            id: id.into(),
            agent_id: format!("id-{agent}"),
            agent_name: agent.into(),
            tool: "Bash".into(),
            summary: format!("Bash: {id}"),
            reason: "Not pre-approved.".into(),
            time: time.into(),
            status,
        }
    }

    fn question(id: &str, agent: &str, time: &str, status: QuestionStatus) -> Question {
        Question { id: id.into(), agent_id: format!("id-{agent}"), agent_name: agent.into(), text: "Which?".into(), time: time.into(), status, answer: None }
    }

    fn hold(id: &str, agent: &str, time: &str, status: HoldStatus) -> Hold {
        Hold {
            id: id.into(),
            agent_id: format!("id-{agent}"),
            agent_name: agent.into(),
            server: "linear".into(),
            account: "work".into(),
            reason: "linear needs sign-in".into(),
            time: time.into(),
            status,
            resolved_at: None,
        }
    }

    #[test]
    fn only_what_waits_is_counted() {
        let approvals = [
            approval("a1", "Developer #1", "2026-12-07T10:00:00.000+01:00", ApprovalStatus::Pending),
            approval("a2", "Developer #2", "2026-12-07T10:01:00.000+01:00", ApprovalStatus::Allowed),
            approval("a3", "Developer #3", "2026-12-07T10:02:00.000+01:00", ApprovalStatus::Cancelled),
        ];
        let questions = [question("q1", "Leader #1", "2026-12-07T10:03:00.000+01:00", QuestionStatus::Pending), question("q2", "Leader #1", "2026-12-07T10:04:00.000+01:00", QuestionStatus::Answered)];
        let holds = [hold("h1", "Explorer #2", "2026-12-07T10:05:00.000+01:00", HoldStatus::Open), hold("h2", "Explorer #3", "2026-12-07T10:06:00.000+01:00", HoldStatus::Connected)];
        let items = collect(&approvals, &questions, &holds, &[], &[]);
        assert_eq!(waiting_total(&items), 3);
        assert_eq!(items.iter().map(|i| i.kind).collect::<Vec<_>>(), [NeedKind::Approval, NeedKind::Question, NeedKind::Hold]);
        assert!(collect(&[], &[], &[], &[], &[]).is_empty());
        assert_eq!(waiting_total(&collect(&[], &[], &[], &[], &[])), 0);
    }

    #[test]
    fn a_pending_screenshot_is_a_need_and_a_decided_one_is_not() {
        let shot = |id: &str, status: metal_protocol::ScreenshotStatus| metal_protocol::Screenshot {
            kind: Default::default(),
            html_path: None,
            task_ids: vec![],
            id: id.into(),
            run_id: "run-1".into(),
            agent_id: "a1".into(),
            agent: "Dev #1".into(),
            screen: "home".into(),
            title: "Home".into(),
            note: "check the header".into(),
            path: "/tmp/x.png".into(),
            reference_path: None,
            width: 0,
            height: 0,
            source: metal_protocol::ScreenshotSource::File,
            status,
            verdict_note: String::new(),
            regions: vec![],
            waiting: false,
            created_at: "2026-12-07T10:00:00.000+01:00".into(),
            decided_at: None,
        };
        let items = collect(&[], &[], &[], &[], &[shot("s1", metal_protocol::ScreenshotStatus::Pending), shot("s2", metal_protocol::ScreenshotStatus::Approved)]);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].kind, items[0].id.as_str(), items[0].word()), (NeedKind::Screenshot, "s1", "screenshot"));
        assert_eq!(items[0].text, "Home \u{2014} check the header");
    }

    #[test]
    fn pending_mockups_make_one_design_need_per_run_and_no_screenshot_need() {
        let mock = |id: &str, run: &str, status: metal_protocol::ScreenshotStatus, tasks: Vec<u64>| metal_protocol::Screenshot {
            kind: metal_protocol::ScreenshotKind::Mockup,
            html_path: None,
            task_ids: tasks,
            id: id.into(),
            run_id: run.into(),
            agent_id: "d1".into(),
            agent: "Designer".into(),
            screen: id.into(),
            title: "Billing".into(),
            note: String::new(),
            path: "/tmp/x.png".into(),
            reference_path: None,
            width: 0,
            height: 0,
            source: metal_protocol::ScreenshotSource::File,
            status,
            verdict_note: String::new(),
            regions: vec![],
            waiting: false,
            created_at: "2026-12-07T10:00:00.000+01:00".into(),
            decided_at: None,
        };
        let task = |id: u64, design: metal_protocol::TaskDesign| metal_protocol::Task { design, needs_design: false, id, title: "T".into(), detail: None, status: metal_protocol::TaskStatus::Todo, owner_id: None, owner: None, created_by: "x".into(), note: None, created_at: "t".into(), updated_at: "t".into(), needs: vec![], files: vec![], tier: None };
        let shots = [
            mock("m1", "r1", metal_protocol::ScreenshotStatus::Pending, vec![12]),
            mock("m2", "r1", metal_protocol::ScreenshotStatus::Pending, vec![12, 13, 14]),
            mock("m3", "r1", metal_protocol::ScreenshotStatus::Approved, vec![15]),
            mock("m4", "r2", metal_protocol::ScreenshotStatus::Pending, vec![]),
        ];
        assert!(collect(&[], &[], &[], &[], &shots).is_empty());
        let tasks = [task(12, metal_protocol::TaskDesign::Required), task(13, metal_protocol::TaskDesign::Required), task(14, metal_protocol::TaskDesign::Approved)];
        let items = super::design_needs(&shots, &tasks);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].kind, items[0].id.as_str(), items[0].word()), (NeedKind::Design, "r1", "design"));
        assert_eq!(items[0].text, "2 mockups to review \u{2014} blocks #12, #13");
        assert_eq!(items[1].text, "1 mockup to review");
    }

    #[test]
    fn the_longest_waiting_comes_first_and_equal_times_keep_the_kind_order() {
        let approvals = [approval("a1", "A", "2026-12-07T10:10:00.000+01:00", ApprovalStatus::Pending)];
        let questions = [question("q1", "B", "2026-12-07T09:00:00.000+01:00", QuestionStatus::Pending), question("q2", "C", "2026-12-07T10:10:00.000+01:00", QuestionStatus::Pending)];
        let holds = [hold("h1", "D", "2026-12-07T10:10:00.000+01:00", HoldStatus::Open)];
        let items = collect(&approvals, &questions, &holds, &[], &[]);
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["q1", "a1", "q2", "h1"]);
        // Times are compared as moments, not as text: 10:00 in +02:00 is before 09:30 in +01:00.
        let approvals = [approval("late", "A", "2026-12-07T09:30:00.000+01:00", ApprovalStatus::Pending), approval("early", "B", "2026-12-07T10:00:00.000+02:00", ApprovalStatus::Pending)];
        let items = collect(&approvals, &[], &[], &[], &[]);
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["early", "late"]);
    }

    #[test]
    fn the_sidebar_shows_the_newest_three() {
        let approvals: Vec<Approval> = (0..5).map(|i| approval(&format!("a{i}"), "A", &format!("2026-12-07T10:0{i}:00.000+01:00"), ApprovalStatus::Pending)).collect();
        let items = collect(&approvals, &[], &[], &[], &[]);
        let cards = sidebar_cards(&items);
        assert_eq!(cards.shown.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a4", "a3", "a2"]);
        assert_eq!(cards.more, 2);
        let few = sidebar_cards(&items[..2]);
        assert_eq!((few.shown.len(), few.more), (2, 0));
        let none = sidebar_cards(&[]);
        assert_eq!((none.shown.len(), none.more), (0, 0));
    }

    #[test]
    fn cards_are_titled_with_the_agent_and_the_kind() {
        let approvals = [approval("a1", "Developer #1", "2026-12-07T10:00:00.000+01:00", ApprovalStatus::Pending)];
        let questions = [question("q1", "Leader #1", "2026-12-07T10:01:00.000+01:00", QuestionStatus::Pending)];
        let holds = [hold("h1", "Explorer #2", "2026-12-07T10:02:00.000+01:00", HoldStatus::Open)];
        let items = collect(&approvals, &questions, &holds, &[], &[]);
        let titles: Vec<String> = items.iter().map(|i| i.card_title()).collect();
        assert_eq!(titles, ["Developer #1 \u{b7} approval", "Leader #1 \u{b7} question", "Explorer #2 \u{b7} held"]);
        let icons: Vec<&str> = items.iter().map(|i| i.icon()).collect();
        assert_eq!(icons, ["shield-alert", "message-circle-question", "unplug"]);
        assert!(agent_waits(&items, "id-Leader #1"));
        assert!(!agent_waits(&items, "id-Tester #1"));
        assert_eq!(items[0].text, "Bash: a1");
    }

    #[test]
    fn the_header_says_nothing_waits() {
        assert_eq!(needs_subtitle(0), "Nothing is waiting");
        assert_eq!(needs_subtitle(2), "The asking agent waits; everything else keeps working");
        assert_eq!(capitalize("developer"), "Developer");
        assert_eq!(capitalize(""), "");
    }

    #[test]
    fn resolved_items_read_by_outcome_newest_first() {
        let mut approvals = vec![
            approval("a1", "Developer #2", "2026-12-07T09:00:00.000+01:00", ApprovalStatus::Allowed),
            approval("a2", "Developer #1", "2026-12-07T09:05:00.000+01:00", ApprovalStatus::Denied),
            approval("a3", "Tester #2", "2026-12-07T09:06:00.000+01:00", ApprovalStatus::Cancelled),
            approval("a4", "Developer #3", "2026-12-07T09:07:00.000+01:00", ApprovalStatus::Pending),
        ];
        approvals[0].summary = "Bash(redis-cli ping)".into();
        let mut answered = question("q1", "Leader #1", "2026-12-07T09:02:00.000+01:00", QuestionStatus::Answered);
        answered.answer = Some("Use the API key.".into());
        let expired = question("q2", "Tester #2", "2026-12-07T09:03:00.000+01:00", QuestionStatus::Expired);
        let mut connected = hold("h1", "Explorer #1", "2026-12-07T08:00:00.000+01:00", HoldStatus::Connected);
        connected.resolved_at = Some("2026-12-07T09:04:00.000+01:00".into());
        let skipped = hold("h2", "Explorer #4", "2026-12-07T07:00:00.000+01:00", HoldStatus::Skipped);
        let open = hold("h3", "Explorer #5", "2026-12-07T10:00:00.000+01:00", HoldStatus::Open);
        let items = resolved_items(&approvals, &[answered, expired], &[connected, skipped, open]);
        let labels: Vec<&str> = items.iter().map(|i| i.label).collect();
        assert_eq!(labels, ["Cancelled", "Denied", "Connected", "Expired", "Answered", "Allowed", "Started without"]);
        assert_eq!(items[1].outcome, Outcome::Bad);
        assert_eq!(items[2].detail, "linear on work");
        assert_eq!(items[4].detail, "Use the API key.");
        assert_eq!(items[5].detail, "Bash(redis-cli ping)");
        assert!(items[0].detail.ends_with("the agent was stopped before you answered"));
        assert_eq!(items[3].outcome, Outcome::Neutral);
        assert!(items.iter().all(|i| i.who != "Developer #3" && i.who != "Explorer #5"));
    }

    #[test]
    fn only_the_last_twenty_are_kept() {
        let approvals: Vec<Approval> = (0..30).map(|i| approval(&format!("a{i}"), "A", &format!("2026-12-07T10:{i:02}:00.000+01:00"), ApprovalStatus::Allowed)).collect();
        let items = resolved_items(&approvals, &[], &[]);
        assert_eq!(items.len(), 20);
        assert_eq!(items[0].detail, "Bash: a29");
    }
}
