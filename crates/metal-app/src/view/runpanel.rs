//! The run panel of the Master screen (screens.md 1.6, 3.4) and the run strip of the other screens
//! (1.8). A figure the sidecar does not send (an older one) shows "—".

use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;
use proto::{AccountState, AgentInfo, AgentStatus};

use super::chat_ui::{ChatKind, composer_events, paste_hook};
use super::needs::{NeedItem, NeedKind};
use super::shell::{HEADER_HEIGHT, PastGroup, Route, RunTab, STRIP_HEIGHT, agents_breakdown, crew_split, duration_label, guard, names_list, reset_short, time_label, window_label, Guard};
use super::figure_views::{count_cost, count_number, count_tokens, lines_span, lines_span_counting, lines_span_stale, with_tip};
use super::figures;
use super::{AppView, markdown, resume_time, settings, workflows};
use crate::ui::layout::{AreaScreen, HeaderSpec, HeaderTab, declare_header, is_narrow};
use crate::ui::{HBarRow, HBars, KvList};
use crate::ui::components::{Btn, BtnKind, BtnSize, IconBtn, Notice, NoticeKind, bar_id, card, empty_state, live_figure_lines, mono_font, progress_id, seg_group, seg_item, section_label, tab, tab_row};
use crate::ui::glyph::{Status, agent_word, agent_word_color, ended_unreported, glyph, glyph_for};
use crate::ui::icons::icon;
use crate::ui::theme::tokens;

/// The narrowest a figure tile of the Agent tab gets: 11 pt of padding and border each side and five mono digits of 19 pt.
/// Four of them and the gaps need 378 pt of content, which the default 430 pt panel (402 inside) has.
const FIGURE_TILE_MIN_W: f32 = 90.;

/// A stat tile of the run panel: its sub-line gets two lines, because the tiles are narrow and the
/// texts ("3 running \u{b7} 2 queued \u{b7} 1 held") must stay readable. All tiles of a row use this.
fn run_figure(label: impl Into<SharedString>, value: impl IntoElement, sub: Option<SharedString>, cx: &App) -> Div {
    live_figure_lines(label, value, sub, 2, cx)
}

/// "62% · 01:10": the percent used and when it resets.
pub fn usage_value(percent: f64, resets_at: Option<&str>, now: i64) -> String {
    let used = format!("{:.0}%", percent.clamp(0., 100.));
    match resets_at.and_then(|t| reset_short(t, now)) {
        Some(reset) => format!("{used} \u{b7} {reset}"),
        None => used,
    }
}

/// The account's share of its 5-hour window, for the run strip.
pub fn session_percent(account: &AccountState) -> Option<f64> {
    account.usage.iter().find(|u| u.kind == "session").map(|u| u.percent)
}

/// `1.71M in · 118k out` and the tooltip of the strip's token figure; narrow: `1.71M in` only.
pub fn strip_tokens_text(totals: Option<&proto::UsageTotals>, narrow: bool) -> (String, String) {
    match totals {
        Some(t) if narrow => (format!("{} in", figures::tokens_short(figures::tokens_in(t))), format!("{} out; {} of the tokens in were read from the cache", figures::tokens_short(t.output), figures::tokens_short(t.cache_read))),
        Some(t) => (
            format!("{} in \u{b7} {} out", figures::tokens_short(figures::tokens_in(t)), figures::tokens_short(t.output)),
            format!("Tokens of this run; {} of the tokens in were read from the cache", figures::tokens_short(t.cache_read)),
        ),
        None => (if narrow { "\u{2014} in".into() } else { "\u{2014} in \u{b7} \u{2014} out".into() }, "The sidecar sends no token figures yet".into()),
    }
}

/// What "Tokens by agent" says when no agent other than Master has tokens: Master's own turns count in the run's figures even
/// though the list leaves Master out, so a run in which only Master has worked must not read as "no turn yet".
pub fn by_agent_empty_text(master_tokens: u64) -> &'static str {
    if master_tokens > 0 { "Only Master has finished turns so far." } else { "No agent has finished a turn yet." }
}

/// How many tools the Agent tab names before "+N".
const TOOLS_SHOWN: usize = 10;

/// "Read, Edit, Write +3": the first `shown` tools, then how many more.
pub fn tools_line(tools: &[String], shown: usize) -> String {
    if tools.len() <= shown {
        return tools.join(", ");
    }
    format!("{} +{}", tools[..shown].join(", "), tools.len() - shown)
}

impl AppView {
    /// The run panel: tabs and the body of the open tab. `sheet` is the narrow form (header 46).
    pub(super) fn render_run_panel(&self, width: f32, sheet: bool, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let tabs = seg_group(
            RunTab::ALL
                .iter()
                .map(|&tab| {
                    seg_item(("run-tab", tab as usize), tab.label().to_string(), self.shell.run_tab == tab, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_run_tab(tab, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );
        let tip = if self.shell.run_tab == RunTab::Agent { "Hide panel (\u{2325}\u{2318}0)" } else { "Hide run panel (\u{2325}\u{2318}0)" };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(if sheet { 46. } else { HEADER_HEIGHT }))
            .pl(px(14.))
            .pr(px(12.))
            .border_b_1()
            .border_color(t.line)
            .child(tabs)
            .child(div().flex_1())
            .when(self.shell.run_tab == RunTab::Agent && self.selected_agent().is_some(), |row| {
                row.child(IconBtn::new("agent-full-view", "maximize-2", "Open as full view").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_agent_full(cx))))
            })
            .child(IconBtn::new("hide-run-panel", "panel-right", tip).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_run_panel(cx))));
        let body = match self.shell.run_tab {
            RunTab::Run => self.render_run_tab(cx),
            RunTab::Agent => self.render_agent_tab(needs, cx),
            RunTab::Graph => self.render_panel_view(Route::Graph, cx),
            RunTab::Timeline => self.render_panel_view(Route::Timeline, cx),
        };
        div()
            .id("run-panel")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .min_h_0()
            .bg(t.side)
            .border_l_1()
            .border_color(t.line)
            .overflow_hidden()
            .child(header)
            .child(body)
            .into_any_element()
    }

    /// The graph or the timeline inside the panel, with a link to the full-width view.
    fn render_panel_view(&self, route: Route, cx: &mut Context<Self>) -> AnyElement {
        let content = if route == Route::Graph { self.render_graph_in(true, cx) } else { self.render_timeline_in(true, cx) };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    // The graph's scope, in the compact form of the control the full view has.
                    .px(px(14.))
                    .py(px(8.))
                    .when(route == Route::Graph, |row| row.child(self.render_graph_scope(true, cx)))
                    .child(
                        Btn::new(("open-wide", route as usize), format!("Open full width"))
                            .kind(BtnKind::Ghost)
                            .size(BtnSize::Small)
                            .icon("maximize-2")
                            .key(route.key_hint())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.open_screen(route, cx);
                            })),
                    ),
            )
            // The graph pans and scrolls itself; the timeline list scrolls in the panel.
            .child(div().id(("panel-scroll", route as usize)).track_scroll(&self.scrolls.handle(format!("panel-scroll:{route:?}"))).flex().flex_1().min_h_0().when(route != Route::Graph, |d| d.overflow_scroll()).child(content))
            .into_any_element()
    }

    // ---- the Run tab ------------------------------------------------------------------------

    fn render_run_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let mono = mono_font(cx);
        let run = self.run_info();
        let crew = crew_split(&self.agents);
        let members: Vec<AgentInfo> = crew.live.iter().filter(|a| a.parent_id.is_some()).map(|a| (*a).clone()).collect();
        let live_agents: Vec<AgentInfo> = crew.live.iter().map(|a| (*a).clone()).collect();
        let active = self.agents.iter().any(|a| a.status.is_open() && a.status != AgentStatus::Interrupted);
        let started = run.as_ref().and_then(|r| r.started.as_deref());
        let elapsed = started.and_then(resume_time::parse_iso).filter(|_| active).map(|at| duration_label(now - at.epoch));

        let top = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(11.))
            .text_color(t.fa)
            .child(match &run {
                Some(run) => format!("{}{}", run.label, started.and_then(|s| time_label(s, now)).map(|s| format!(" \u{b7} started {s}")).unwrap_or_default()),
                None => "No run yet".to_string(),
            })
            .child(div().flex_1())
            .child(div().font_family(mono.clone()).text_color(t.mu).child(elapsed.unwrap_or_else(|| "\u{2014}".into())));

        let dash = || "\u{2014}".to_string();
        let run_totals = self.usage.as_ref().map(|u| u.run.totals);
        let tokens_figure = match &run_totals {
            Some(t) => run_figure("Tokens in", count_tokens("run-fig-tokens-in", figures::tokens_in(t)), Some(figures::out_and_cached(t).into()), cx),
            None => run_figure("Tokens in", dash(), None, cx),
        };
        let cost_figure = match &run_totals {
            Some(t) => run_figure("Cost estimate", count_cost("run-fig-cost", *t), Some("API prices \u{b7} you pay flat".into()), cx).id("run-cost").tooltip({
                let tip: SharedString = figures::cost_tip(t).into();
                move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            }),
            None => run_figure("Cost estimate", dash(), None, cx).id("run-cost"),
        };
        let lines_figure = match self.lines.as_ref().map(|l| &l.run) {
            Some(run) => run_figure("Lines changed", lines_span_counting("run-fig-lines", run.added, run.removed, cx), Some(figures::stale_sub(figures::run_lines_sub(run.added, run.removed, run.files, run.branches), run.stale).into()), cx),
            None => run_figure("Lines changed", dash(), None, cx),
        };
        // The user's own commits are a figure of their own: never part of the run's lines, the agents' or the badge.
        let you_figure = self.lines.as_ref().map(|l| &l.user).filter(|u| u.added + u.removed > 0).map(|u| run_figure("You", lines_span_counting("run-fig-lines-you", u.added, u.removed, cx), Some(figures::user_lines_sub(u).into()), cx));
        let grid = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(tokens_figure)).child(div().flex_1().min_w_0().child(cost_figure)))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(lines_figure))
                    .child(div().flex_1().min_w_0().child(run_figure("Agents", count_number("run-fig-agents", members.len() as u64), Some(agents_breakdown(&live_agents).into()), cx))),
            )
            .children(you_figure.map(|f| div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(f)).child(div().flex_1().min_w_0())));
        let per_minute = self.usage.as_ref().map(|u| self.render_tokens_per_minute(&u.per_minute, now, cx));
        let by_agent = self.usage.as_ref().map(|_| self.render_tokens_by_agent(cx));

        let accounts: Vec<AnyElement> = self.accounts.iter().map(|a| self.render_run_account(a, now, cx)).collect();
        let billing = match guard(&self.accounts) {
            Guard::Passed(names) if run.is_none() => Some(
                Notice::new("guard-ok", NoticeKind::Success, format!("Billing guard passed on {}: subscription login, no API key.", names_list(&names))).into_any_element(),
            ),
            _ => None,
        };
        div()
            .id("run-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle(format!("run-tab/{:?}", self.shell.run_tab)))
            .p(px(14.))
            .gap(px(14.))
            .child(top)
            .child(grid)
            .children(per_minute)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label("Accounts", cx))
                    .children(accounts)
                    .when(self.accounts.is_empty(), |col| col.child(div().text_size(px(12.)).text_color(t.mu).child("No accounts yet."))),
            )
            .children(by_agent)
            .children(billing)
            .into_any_element()
    }

    /// "Tokens per minute": the last 16 minutes of the run as bars, the last busy minute at the right.
    fn render_tokens_per_minute(&self, per_minute: &[proto::MinuteTokens], now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let bars = figures::minute_bars(per_minute, now, 16);
        let max = bars.iter().map(|b| b.tokens).max().unwrap_or(0);
        let columns: Vec<AnyElement> = if bars.is_empty() {
            (0..16usize).map(|i| div().id(("minute", i)).flex_1().h_full().into_any_element()).collect()
        } else {
            bars.iter()
                .enumerate()
                .map(|(i, b)| {
                    let tip: SharedString = format!("{} \u{b7} {} tokens", b.clock, figures::tokens_short(b.tokens)).into();
                    div()
                        .id(("minute", i))
                        .flex()
                        .flex_col()
                        .justify_end()
                        .flex_1()
                        .h_full()
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                        .child(div().w_full().h(relative(figures::bar_height(b.tokens, max))).rounded_t(px(3.)).bg(t.chart[0]))
                        .into_any_element()
                })
                .collect()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.mu).child("Tokens per minute"))
                    .child(div().flex_1())
                    .child(div().font_family(mono.clone()).text_size(px(11.5)).text_color(t.tx).child(figures::minute_now(&bars).unwrap_or_else(|| "idle".into()))),
            )
            .child(div().flex().items_end().gap(px(2.)).h(px(46.)).pb(px(1.)).border_b_1().border_color(t.line2).children(columns))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .font_family(mono)
                    .text_size(px(10.))
                    .text_color(t.fa)
                    .child(bars.first().map(|b| b.clock.clone()).unwrap_or_default())
                    .child(bars.last().map(|b| b.clock.clone()).unwrap_or_default()),
            )
            .into_any_element()
    }

    /// "Tokens by agent": the five agents of the run with the most tokens, Master left out.
    fn render_tokens_by_agent(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let run_id = self.usage.as_ref().map(|u| u.run.id.as_str()).unwrap_or_default();
        let mut ranked: Vec<(&AgentInfo, u64)> = self
            .agents
            .iter()
            .filter(|a| a.parent_id.is_some() && a.run.as_deref() == Some(run_id))
            .filter_map(|a| figures::agent_usage(self.usage.as_ref(), &a.id).map(|u| (a, figures::tokens_all(&u.totals))))
            .filter(|(_, tokens)| *tokens > 0)
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1));
        ranked.truncate(5);
        let rows: Vec<HBarRow> = ranked
            .iter()
            .map(|(agent, tokens)| HBarRow::new(agent.name.clone(), *tokens as f32, figures::tokens_short(*tokens)).lead(glyph(Status::from(agent.status), 12., cx)))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(section_label("Tokens by agent", cx))
            .child(if rows.is_empty() {
                let master_tokens = self.master().and_then(|m| figures::agent_usage(self.usage.as_ref(), &m.id)).map_or(0, |u| figures::tokens_all(&u.totals));
                div().text_size(px(12.)).text_color(t.mu).child(by_agent_empty_text(master_tokens)).into_any_element()
            } else {
                HBars::new(rows).label_width(80.).id("run-by-agent").into_any_element()
            })
            .into_any_element()
    }

    /// One account of the Run tab: plan, how many run, the usage bars; a paused one with its countdown and Resume now.
    fn render_run_account(&self, account: &AccountState, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let bars: Vec<AnyElement> = account
            .usage
            .iter()
            .map(|u| progress_id(SharedString::from(format!("meter-{}-{}", account.name, u.kind)), window_label(&u.kind), (u.percent / 100.) as f32, usage_value(u.percent, u.resets_at.as_deref(), now), if account.paused { t.vio } else { t.ac }, cx).into_any_element())
            .collect();
        let name = account.name.clone();
        let countdown = account.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now));
        let paused_tip: SharedString = match (&account.pause_reason, &countdown) {
            (Some(reason), Some((left, _))) => format!("Paused: {reason} \u{b7} {left}"),
            (Some(reason), None) => format!("Paused: {reason}"),
            (None, Some((left, _))) => format!("Paused \u{b7} {left}"),
            (None, None) => "Paused".to_string(),
        }
        .into();
        card(cx)
            .px(px(11.))
            .py(px(9.))
            .rounded(px(12.))
            .when(account.paused, |c| c.border_color(t.vio_line))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(if account.paused { t.vio } else { t.tx }).child(account.name.clone()))
                    .children(settings::plan_text(account).map(|plan| div().text_size(px(11.)).text_color(t.fa).child(plan)))
                    .child(div().flex_1())
                    .child(div().text_size(px(11.)).text_color(t.mu).child(format!("{} running \u{b7} {} queued", account.active, account.queued))),
            )
            .children(bars)
            .when(!account.ok && account.checked, |c| {
                c.child(div().text_size(px(11.5)).text_color(t.red).child(account.problem.clone().unwrap_or_else(|| "The billing check failed.".into())))
            })
            .when(account.paused, |c| {
                c.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(glyph(Status::Paused, 12., cx))
                        .child(
                            div()
                                .id(SharedString::from(format!("paused-text-{}", account.name)))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(t.vio)
                                .tooltip({
                                    let tip = paused_tip.clone();
                                    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                                })
                                .child(paused_tip),
                        )
                        .child(
                            Btn::new(SharedString::from(format!("resume-{}", account.name)), "Resume now")
                                .size(BtnSize::Small)
                                .icon("play")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resume_account(name.clone(), cx))),
                        ),
                )
                .child(div().font_family(mono).text_size(px(10.5)).text_color(t.fa).child("Metal never switches accounts"))
            })
            .into_any_element()
    }

    // ---- the Agent tab ----------------------------------------------------------------------

    /// The waiting items of the agent, answerable where the agent is shown. A question is answered
    /// in the tray, so only a pointer to it appears here.
    fn render_agent_waiting(&self, agent: &AgentInfo, needs: &[NeedItem], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx);
        let narrow = !super::shell::run_panel_docked(self.shell.window_width);
        needs
            .iter()
            .enumerate()
            .filter(|(_, item)| item.agent_id.as_deref() == Some(agent.id.as_str()))
            .map(|(ix, item)| match item.kind {
                NeedKind::Question => div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.amb_line)
                    .bg(t.amb_card)
                    .child(icon("message-circle-question", 14., t.amb_tx))
                    .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.tx2).child("Asks you a question. Answer it above the conversation."))
                    .when(narrow, |row| {
                        row.child(Btn::new(("show-in-tray", ix), "Show").size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.shell.tray_ix = ix;
                            this.shell.sheet_open = false;
                            cx.notify();
                        })))
                    })
                    .into_any_element(),
                _ => self.render_need_card(item, "agent", cx),
            })
            .collect()
    }

    /// The Agent tab as a full-width view of the centre (Route::Agent): a Back button in the header and the
    /// same content, in a column at most 900 wide.
    pub(super) fn render_agent_full(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let mut spec = HeaderSpec::new().back("Back", cx.listener(|this, _: &ClickEvent, _, cx| this.go_back_or_master(cx)));
        if let Some(agent) = self.selected_agent() {
            let status = Status::from(agent.status);
            spec = spec.title_badge(div().flex().items_center().gap(px(6.)).child(glyph(status, 14., cx)).child(status_label_word(agent, cx)));
        }
        declare_header(cx, spec);
        div().flex().flex_1().min_w_0().h_full().justify_center().child(div().flex().flex_col().w_full().max_w(px(900.)).h_full().child(self.render_agent_tab(needs, cx))).into_any_element()
    }

    /// The four figures of the Agent tab: tokens, cost, lines and the share of the account's limit.
    fn render_agent_figures(&self, agent: &AgentInfo, cx: &mut Context<Self>) -> Div {
        let dash = || "\u{2014}".to_string();
        let usage = figures::agent_usage(self.usage.as_ref(), &agent.id);
        // A recorded turn gives figures; none yet is a true zero, and a missing `usage` key is a dash.
        let totals = match (&self.usage, usage) {
            (_, Some(u)) => Some(u.totals),
            (Some(_), None) => Some(proto::UsageTotals::default()),
            (None, None) => None,
        };
        let tokens_card = match &totals {
            Some(t) => run_figure("Tokens", count_tokens(SharedString::from(format!("agent-fig-tokens-{}", agent.id)), figures::tokens_all(t)), Some(figures::in_and_out(t).into()), cx),
            None => run_figure("Tokens", dash(), None, cx),
        };
        let cost_card = match &totals {
            Some(t) => {
                let tip: SharedString = figures::cost_tip(t).into();
                run_figure("Cost est.", count_cost(SharedString::from(format!("agent-fig-cost-{}", agent.id)), *t), Some("API prices".into()), cx).id("agent-cost").tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
            }
            None => run_figure("Cost est.", dash(), None, cx).id("agent-cost"),
        };
        // The lines of an agent in someone else's worktree belong to that agent.
        let owner = agent.branch.as_deref().and_then(|b| self.lines.as_ref()?.branches.iter().find(|w| w.branch == b)).filter(|w| w.agent_id.as_deref() != Some(agent.id.as_str()));
        let own = figures::agent_lines(self.lines.as_ref(), &agent.id);
        let lines_card = match (owner, own, &self.lines) {
            (Some(w), _, _) => run_figure("Lines", dash(), Some(format!("in {}'s worktree", w.agent_name).into()), cx),
            (None, Some(f), _) => run_figure("Lines", lines_span_counting(&format!("agent-fig-lines-{}", agent.id), f.added, f.removed, cx).text_size(px(15.)), Some(figures::stale_sub(figures::files_label(f.files), f.stale).into()), cx),
            (None, None, Some(_)) if agent.status != AgentStatus::Running => run_figure("Lines", lines_span(0, 0, cx).text_size(px(15.)), Some("no changes".into()), cx),
            (None, None, _) => run_figure("Lines", dash(), None, cx),
        };
        let (share, share_sub) = figures::limit_share_text(usage);
        let share_tip: SharedString = match &share_sub {
            Some(sub) => format!("Estimated share of {sub} limit, in proportion to token cost").into(),
            None => "The sidecar has no estimate for this agent yet".into(),
        };
        let share_card = run_figure("Limit share", share, share_sub.map(SharedString::from), cx).id("agent-share").tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(share_tip.clone()).build(window, cx));
        // A tile is at least FIGURE_TILE_MIN_W wide (room for a 19 pt value such as "1.71M"). The tiles go in two pairs, and
        // the pairs wrap: when four no longer fit in a row they make two rows of two, never three and one. At the default
        // panel width (430) the four stay in one row.
        let tile = |card: AnyElement| div().flex_1().min_w(px(FIGURE_TILE_MIN_W)).child(card);
        let pair = |a: AnyElement, b: AnyElement| div().flex().flex_1().gap(px(6.)).min_w(px(2. * FIGURE_TILE_MIN_W + 6.)).child(tile(a)).child(tile(b));
        div().flex().flex_wrap().gap(px(6.)).child(pair(tokens_card.into_any_element(), cost_card.into_any_element())).child(pair(lines_card.into_any_element(), share_card.into_any_element()))
    }

    fn render_agent_tab(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let now = resume_time::now_epoch();
        let Some(agent) = self.selected_agent() else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .px(px(24.))
                .text_size(px(12.5))
                .text_color(t.mu)
                .text_center()
                .child("Select an agent in the Crew to see what it is doing.")
                .into_any_element();
        };
        let status = Status::from(agent.status);
        let open = agent.status.is_open();
        let interrupted = agent.status == AgentStatus::Interrupted;
        let (pause_label, pause_enabled) = super::pause_button(agent.status);
        let (resume_id, pause_id, interrupt_id, stop_id) = (agent.id.clone(), agent.id.clone(), agent.id.clone(), agent.id.clone());
        let parent = agent.parent_id.as_ref().and_then(|id| self.agents.iter().find(|a| &a.id == id));
        let role = agent.role.clone();
        let model = match &agent.effort {
            Some(effort) => format!("{} \u{b7} {effort}", agent.model),
            None => agent.model.clone(),
        };
        let started = agent.created_at.as_deref().and_then(|c| time_label(c, now));
        let link = |id: String, text: String, cx: &mut Context<Self>, on: Box<dyn Fn(&mut AppView, &mut Context<AppView>)>| {
            div().id(SharedString::from(id)).text_color(t.ac).font_weight(FontWeight::MEDIUM).cursor_pointer().child(text).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on(this, cx)))
        };
        let role_link = {
            let role = role.clone();
            link(
                "agent-role-link".into(),
                role.clone(),
                cx,
                Box::new(move |this, cx| {
                    if this.open_screen(Route::Roles, cx) {
                        this.select_role(role.clone(), cx);
                    }
                }),
            )
        };
        let parent_link = parent.map(|p| {
            let id = p.id.clone();
            link("agent-parent-link".into(), p.name.clone(), cx, Box::new(move |this, cx| this.show_agent(id.clone(), cx)))
        });

        let restart = self.restart_button("restart", agent, "Restart with current role settings".into(), true, cx);
        let has_buttons = interrupted || open || restart.is_some();
        // Wraps to a second row when the panel is narrow (a fixed height with a crop cut "Stop…" off).
        let buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(interrupted, |row| {
                row.child(
                    Btn::new("resume", "Resume").kind(BtnKind::Primary).size(BtnSize::Small).icon("play").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.request(proto::Command::AgentResume { agent_id: resume_id.clone() });
                        cx.notify();
                    })),
                )
            })
            .when(!interrupted && open, |row| {
                row.child(
                    Btn::new("pause", pause_label)
                        .size(BtnSize::Small)
                        .icon(if pause_label == "Resume" { "play" } else { "pause" })
                        .disabled(!pause_enabled)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.request(super::pause_command(pause_id.clone(), pause_label));
                            cx.notify();
                        })),
                )
            })
            .when(agent.status == AgentStatus::Running, |row| {
                row.child(IconBtn::new("interrupt", "circle-slash", "Interrupt current turn (\u{2318}.)").small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.request(proto::Command::AgentInterrupt { agent_id: interrupt_id.clone() });
                    cx.notify();
                })))
            })
            .children(restart)
            .when(open, |row| {
                row.child(
                    Btn::new("stop", "Stop\u{2026}").kind(BtnKind::Destructive).size(BtnSize::Small).icon("circle-stop").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.shell.stop_confirm = Some(stop_id.clone());
                        cx.notify();
                    })),
                )
            });

        // The name on a row of a fixed height: the name is what shrinks (and truncates); the glyph, status word and tags
        // never do. The buttons have a row of their own under it: beside the name they left it no room.
        let title_row = div()
            .flex()
            .items_center()
            .h(px(22.))
            .gap(px(8.))
            .child(div().flex_none().child(glyph_for(SharedString::from(format!("head-g-{}", agent.id)), status, 14.)))
            .child(div().flex_none().child(icon(self.role_icon_of(agent), 16., t.mu)))
            .child(div().flex_shrink(1.).min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(agent.name.clone()))
            .child(div().flex_none().child(status_label_word(agent, cx)))
            .when(agent.reopened > 0, |row| row.child(div().flex_none().text_size(px(11.5)).text_color(t.mu).child(reopened_text(agent.reopened))))
            .when(agent.role_stale && open, |row| row.child(div().flex_none().child(super::background::role_changed_tag(SharedString::from(format!("agent-role-changed-{}", agent.id)), cx))));

        let title = div().flex().flex_col().gap(px(8.)).child(title_row).when(has_buttons, |col| col.child(buttons));

        // Exactly two lines, none of them wraps: the links never shrink, the plain text truncates.
        let sep = || div().flex_none().child("\u{b7}");
        let part = |text: String| div().min_w_0().truncate().child(text);
        let who_line = || div().flex().items_center().gap(px(4.)).min_w_0().overflow_hidden();
        let who = div()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .text_color(t.mu)
            .child(
                who_line()
                    .child(div().flex_none().child(role_link))
                    .child(div().flex_none().child("role"))
                    .child(part(format!("\u{b7} {model} \u{b7} {}", agent.account))),
            )
            .child({
                let mut line = who_line();
                let mut first = true;
                if let Some(link) = parent_link {
                    line = line.child(div().flex_none().child("started by")).child(div().flex_none().child(link));
                    first = false;
                }
                if let Some(s) = started {
                    if !first {
                        line = line.child(sep());
                    }
                    line = line.child(part(format!("at {s}")));
                    first = false;
                }
                if !first {
                    line = line.child(sep());
                }
                line.child(part(format!("depth {}", agent.depth)))
            });

        // An agent that called `wait` says what it waits for (from `waiting`, not from the free text of `now`).
        // One line of fixed height, so the tiles below do not move when the text arrives, changes or wraps.
        let now_row = |icon_name: &'static str, text: Option<String>| {
            let row = div().flex().items_center().gap(px(6.)).h(px(18.)).text_size(px(12.5)).child(div().flex_none().child(icon(icon_name, 13., t.mu)));
            match text {
                Some(full) => {
                    let tip: SharedString = full.clone().into();
                    row.text_color(t.tx2).child(
                        div()
                            .id(SharedString::from(format!("agent-now-{}", agent.id)))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                            .child(super::sidebar::one_line(&full)),
                    )
                }
                None => row.text_color(t.mu).child(div().flex_1().min_w_0().truncate().child("No action yet")),
            }
        };
        let now_line = match (&agent.waiting, agent.now.trim().is_empty()) {
            (Some(waiting), _) => now_row("clock", Some(waiting_text(waiting))),
            (None, false) => now_row("square-pen", Some(agent.now.clone())),
            (None, true) => now_row("square-pen", None),
        };

        let figures = self.render_agent_figures(agent, cx);

        let home = std::env::var("HOME").ok();
        let row = |label: &'static str, value: AnyElement| {
            div().flex().items_start().gap(px(8.)).text_size(px(12.)).child(div().flex_none().w(px(70.)).text_color(t.fa).child(label)).child(div().flex_1().min_w_0().text_color(t.tx2).child(value))
        };
        let mono_text = |what: &'static str, text: String| {
            let tip: SharedString = text.clone().into();
            div()
                .id(SharedString::from(format!("agent-{what}-{}", agent.id)))
                .font_family(mono.clone())
                .text_size(px(11.5))
                .truncate()
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(text)
                .into_any_element()
        };
        // A single line with the full text in a tooltip.
        let tip_text = |what: &'static str, text: String, high: bool| {
            let tip: SharedString = text.clone().into();
            div()
                .id(SharedString::from(format!("agent-{what}-{}", agent.id)))
                .min_w_0()
                .truncate()
                .when(high, |d| d.text_color(t.amb_tx))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(super::sidebar::one_line(&text))
                .into_any_element()
        };
        let details = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .children(agent.branch.clone().map(|b| row("Branch", mono_text("branch", b))))
            .child(row("Folder", mono_text("folder", settings::shorten_home(&agent.cwd, home.as_deref()))))
            .children(agent.task_id.map(|id| row("Task", tip_text("task", task_text(id, self.board_tasks()), false))))
            .children(workflows::agent_workflow_line(agent, self.workflows.runs()).map(|line| row("Workflow", tip_text("workflow", line, false))))
            .children(agent.context_tokens.map(|n| row("Context", tip_text("context", context_text(n), context_is_high(n)))))
            .child(row("Tools", tip_text("tools", tools_line(&agent.tools, TOOLS_SHOWN), false)));

        let waiting = self.render_agent_waiting(agent, needs, cx);
        let top = div()
            .id("agent-top")
            .track_scroll(&self.scrolls.handle(format!("agent-top:{}", agent.id)))
            .flex()
            .flex_col()
            .flex_none()
            .max_h(relative(0.55))
            .overflow_y_scroll()
            .gap(px(12.))
            .child(title)
            .when(interrupted, |col| {
                col.child(Notice::new(
                    "agent-interrupted",
                    NoticeKind::Info,
                    "Metal quit while this agent was mid-turn. Its worktree and branch are untouched. Resume continues its turn; Stop\u{2026} ends it.",
                ))
            })
            .child(who)
            .child(now_line)
            .children(waiting)
            .child(figures)
            .child(details);

        let task_tab = self.shell.agent_task_tab;
        let tabs = tab_row(
            vec![
                tab("agent-tab-activity", "Activity", !task_tab, cx).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.shell.agent_task_tab = false;
                    if let Some(id) = this.selected.clone() {
                        this.agent_scroll_for(&id).scroll_to_bottom();
                    }
                    cx.notify();
                })).into_any_element(),
                tab("agent-tab-task", "Task", task_tab, cx).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.shell.agent_task_tab = true;
                    cx.notify();
                })).into_any_element(),
            ],
            cx,
        );
        let events: Vec<AnyElement> = self.events.get(&agent.id).map(|list| self.render_chat_rows(ChatKind::Agent, Some(agent), list, cx)).unwrap_or_default();
        // A line found by the palette: scroll to it once the list holds it.
        let focus = self.agent_focus_seq.borrow().clone().filter(|(id, _)| *id == agent.id);
        if let Some((_, seq)) = focus {
            if let Some(ix) = self.events.get(&agent.id).and_then(|list| list.iter().position(|e| e.seq == seq)) {
                self.agent_scroll_for(&agent.id).scroll_to_top_of_item(ix);
                self.agent_focus_seq.borrow_mut().take();
            }
        }
        let log = if task_tab {
            div()
                .id("agent-task")
                .track_scroll(&self.scrolls.handle(format!("agent-task:{}", agent.id)))
                .flex_1()
                .min_h(px(80.))
                .overflow_y_scroll()
                .text_size(px(12.5))
                .text_color(t.tx2)
                .child(markdown("task-md", agent.task.clone()))
                .into_any_element()
        } else {
            self.chat_scroller(ChatKind::Agent, "activity", vec![div().flex().flex_col().gap(px(4.)).text_size(px(12.5)).children(events).into_any_element()], cx).min_h(px(80.)).into_any_element()
        };
        let name = agent.name.clone();
        let reopens = agent.can_reopen();
        let takes = agent.takes_messages();
        let send = IconBtn::new("send-agent", "arrow-up", if reopens { "Reopen and send".to_string() } else { format!("Send to {name}") }).secondary();
        let send = if takes { send.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_to_selected(window, cx))) } else { send };
        let editing = self.chat.composer(ChatKind::Agent).editing.is_some();
        let busy = open && self.composer_busy(ChatKind::Agent);
        let message_box = div()
            .flex()
            .flex_none()
            .items_end()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(self.render_edit_banner(ChatKind::Agent, cx))
                    .children(self.render_attachments(ChatKind::Agent, cx))
                    .child(Textarea::new(&self.agent_input).disabled(!takes).on_paste(paste_hook(ChatKind::Agent, cx))),
            )
            .when(takes && !editing, |row| row.child(self.render_attach_button(ChatKind::Agent, cx)))
            .when(busy && !editing, |row| {
                row.child(
                    IconBtn::new("interrupt-send-agent", "zap", format!("Interrupt {name} and send (\u{2325}\u{21b5})"))
                        .secondary()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_composer(ChatKind::Agent, true, window, cx))),
                )
            })
            .when(!editing, |row| row.child(send));
        let message_box = composer_events(message_box, ChatKind::Agent, "agent-composer".into(), cx);
        let queue = self.render_queue_tray(ChatKind::Agent, cx);
        div()
            .id("agent-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(14.))
            .gap(px(12.))
            .child(top)
            .child(tabs)
            .child(log)
            .children(queue)
            .child(message_box)
            .into_any_element()
    }

    // ---- the run strip ----------------------------------------------------------------------

    /// The 32 pt strip at the bottom of every screen, under the centre and the run panel. `panel_shown`: the docked
    /// run panel is open, which has its own button to hide it.
    pub(super) fn render_run_strip(&self, panel_shown: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let narrow = !super::shell::run_panel_docked(self.shell.window_width);
        let master = self.master();
        let master_status = master.map(|m| Status::from(m.status)).unwrap_or(Status::Idle);
        let now_text = master.map(|m| m.now.clone()).filter(|n| !n.trim().is_empty());
        let dim = |text: &'static str, tip: &'static str, id: &'static str| {
            div().id(id).text_color(t.mu).tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)).child(text)
        };
        let run_totals = self.usage.as_ref().map(|u| u.run.totals);
        let (tokens_text, tokens_tip) = strip_tokens_text(run_totals.as_ref(), narrow);
        let strip_tokens = with_tip("strip-tokens", tokens_tip, div().text_color(t.tx).child(tokens_text));
        let strip_cost = match &run_totals {
            Some(totals) => with_tip("strip-cost", figures::cost_tip(totals), div().text_color(t.tx).child(format!("{} est.", figures::cost_short(totals)))),
            None => with_tip("strip-cost", "Estimate at per-token API prices; the sidecar sends none yet", div().text_color(t.mu).child("\u{2248}$\u{2014} est.")),
        };
        let strip_lines = match self.lines.as_ref().map(|l| &l.run) {
            Some(run) => with_tip("strip-lines", if run.stale { "Lines the agents of this run added and removed (stale: the last figure that could be measured)" } else { "Lines the agents of this run added and removed" }, lines_span_stale(run.added, run.removed, run.stale, cx)),
            None => dim("+\u{2014} \u{2212}\u{2014}", "Lines changed are not reported by this sidecar", "strip-lines"),
        };
        let accounts: Vec<AnyElement> = self
            .accounts
            .iter()
            .filter(|a| a.checked)
            .map(|a| {
                let now = resume_time::now_epoch();
                if a.paused {
                    let countdown = a.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now));
                    div()
                        .id(SharedString::from(format!("strip-account-{}", a.name)))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(t.vio)
                        .child(a.name.clone())
                        .child(glyph(Status::Paused, 12., cx))
                        .children(countdown.as_ref().map(|(left, _)| left.trim_start_matches("resumes ").to_string()))
                        .when_some(countdown, |d, (_, exact)| d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(exact.clone()).build(window, cx)))
                        .into_any_element()
                } else {
                    let percent = session_percent(a);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(a.name.clone())
                        .child(div().w(px(44.)).flex().child(bar_id(SharedString::from(format!("acct-bar-{}", a.name)), percent.unwrap_or(0.) as f32 / 100., t.ac, 4., cx)))
                        .child(div().font_family(mono.clone()).text_color(t.tx).child(percent.map(|p| format!("{p:.0}%")).unwrap_or_else(|| "\u{2014}".into())))
                        .into_any_element()
                }
            })
            .collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .h(px(STRIP_HEIGHT))
            .pl(px(16.))
            .pr(px(10.))
            .bg(t.side)
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .text_color(t.mu)
            .child(
                div()
                    .id("strip-master")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(glyph(master_status, 12., cx))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Master"))
                    .when(!narrow, |d| d.children(now_text.map(|n| div().max_w(px(330.)).truncate().child(n))))
                    .child(crate::ui::components::key_hint("\u{2318}1", cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_screen(Route::Master, cx);
                    })),
            )
            .child(div().flex_1())
            .child(div().font_family(mono.clone()).child(strip_tokens))
            .child(div().font_family(mono.clone()).child(strip_cost))
            .child(div().font_family(mono.clone()).child(strip_lines))
            .children(accounts)
            .when(!panel_shown, |d| {
                d.child(IconBtn::new("show-run-panel", "panel-right", "Show run panel (\u{2325}\u{2318}0)").small().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if this.open_screen(Route::Master, cx) {
                        this.show_run_panel(cx);
                    }
                })))
            })
            .into_any_element()
    }
}

/// The word of an agent's status in its colour, for the Agent tab and the Past aside.
fn status_label_word(agent: &AgentInfo, cx: &App) -> Div {
    div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(agent_word_color(agent, cx)).child(agent_word(agent))
}

/// "reopened ×2": how often the agent was reopened after it had ended.
pub fn reopened_text(times: u32) -> String {
    format!("reopened \u{d7}{times}")
}

/// "waiting for the CI run", then "checks again at 09:30" when the wait has a timer (local time as the sidecar writes it).
pub fn waiting_text(waiting: &proto::Waiting) -> String {
    let until = waiting.until.as_deref().and_then(resume_time::parse_iso).map(|t| format!("{:02}:{:02}", t.hour, t.minute));
    match until {
        Some(clock) => format!("waiting for {} \u{b7} checks again at {clock}", waiting.reason),
        None => format!("waiting for {}", waiting.reason),
    }
}

/// The context size of an agent's last turn for the detail row: "84k" (thousands, rounded), "1.2M" from a million, the plain number below 1,000.
pub fn context_text(tokens: u64) -> String {
    match tokens {
        0..=999 => tokens.to_string(),
        1_000..=999_499 => format!("{}k", (tokens + 500) / 1000),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

/// The context is large enough to cost a lot on every turn: the row is amber above 150k tokens.
pub fn context_is_high(tokens: u64) -> bool {
    tokens > 150_000
}

/// "#7 Redis counter store"; just "#7" when the task is not on the board (any more).
pub fn task_text(id: u64, tasks: &[proto::Task]) -> String {
    match tasks.iter().find(|t| t.id == id) {
        Some(task) => format!("#{id} {}", task.title),
        None => format!("#{id}"),
    }
}

// ---- the Past view ------------------------------------------------------------------------------

// The Crew screen in its Past form (screens.md 3.5): the agents that are no longer running, grouped by
// how they ended, with the selected agent in an aside. Route::Past, reached from the sidebar's Past toggle.

/// What the "last note" column says about an agent: what it was doing when it ended, else its task.
pub fn last_note(agent: &AgentInfo) -> String {
    let now = agent.now.trim();
    if !now.is_empty() {
        return now.to_string();
    }
    agent.task.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// The glyph of a Past group, from its title.
pub fn group_status(title: &str) -> Status {
    match title {
        "Interrupted" => Status::Interrupted,
        "Stopped" => Status::Stopped,
        "Failed" => Status::Error,
        _ => Status::Done,
    }
}

/// The agent the aside shows: the selected one when it is in the list, else the first of the list.
pub fn aside_agent<'a>(groups: &[PastGroup<'a>], selected: Option<&str>) -> Option<&'a AgentInfo> {
    let all = || groups.iter().flat_map(|g| g.agents.iter().copied());
    selected.and_then(|id| all().find(|a| a.id == id)).or_else(|| all().next())
}

impl AppView {
    /// The tokens of one agent as the Crew list and the Past list write them: `412k`, `0` for an agent
    /// with no turn yet, `\u{2014}` when the sidecar sends no figures at all.
    pub(super) fn agent_tokens_text(&self, agent_id: &str) -> String {
        match (&self.usage, figures::agent_usage(self.usage.as_ref(), agent_id)) {
            (_, Some(u)) => figures::tokens_short(figures::tokens_all(&u.totals)),
            (Some(_), None) => "0".into(),
            (None, None) => "\u{2014}".into(),
        }
    }

    /// The Past list at full width, with the selected agent beside it.
    pub(super) fn render_past_screen(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let crew = crew_split(&self.agents);
        let (live_count, past_count) = (crew.live.iter().filter(|a| a.parent_id.is_some()).count(), crew.past_count());
        let spec = HeaderSpec::new()
                .tab(HeaderTab::new("crew-tab-live", "Live", false).count(live_count).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.shell.crew_past = false;
                    this.open_screen(super::shell::Route::Master, cx);
                })))
                .tab(HeaderTab::new("crew-tab-past", "Past", true).count(past_count));
        declare_header(cx, spec);
        let shown = aside_agent(&crew.past, self.selected.as_deref());
        let narrow = is_narrow(self.shell.window_width);
        // With the 400 pt detail pane open the rows leave the note only a few characters: the role, tokens and lines columns
        // are left out, since the pane shows them for the selected agent.
        let pane_open = shown.is_some();
        let (show_role, show_tokens, show_lines) = (!pane_open, !pane_open, !pane_open);

        let groups: Vec<AnyElement> = crew
            .past
            .iter()
            .map(|group| {
                let rows: Vec<AnyElement> = group
                    .agents
                    .iter()
                    .map(|agent| {
                        let id = agent.id.clone();
                        let selected = shown.is_some_and(|s| s.id == agent.id);
                        div()
                            .id(SharedString::from(format!("past-{}", agent.id)))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .h(px(36.))
                            .px(px(12.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if selected { t.ac_line } else { t.line })
                            .bg(if selected { t.sel } else { t.s1 })
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_none()
                                    .w(px(150.))
                                    .child(glyph_for(SharedString::from(format!("row-g-{}", agent.id)), Status::from(agent.status), 14.))
                                    .child(div().flex_none().child(icon(self.role_icon_of(agent), 14., t.mu)))
                                    .child(div().truncate().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(agent.name.clone())),
                            )
                            .when(show_role, |row| row.child(div().flex_none().w(px(90.)).truncate().text_size(px(12.)).text_color(t.mu).child(agent.role.clone())))
                            // The last note takes all the width the other columns leave; it is cut only at the row's edge.
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(px(12.))
                                    .when(ended_unreported(agent.status, agent.ending.as_deref()), |col| col.child(div().flex_none().text_color(t.amb_tx).child("No report")))
                                    .child(div().min_w_0().truncate().text_color(t.tx2).child(last_note(agent))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(80.))
                                    .text_size(px(11.5))
                                    .text_color(t.mu)
                                    .child(agent.created_at.as_deref().and_then(|c| time_label(c, now)).unwrap_or_else(|| "\u{2014}".into())),
                            )
                            .when(show_tokens, |row| row.child(div().flex_none().w(px(60.)).text_right().font_family(mono_font(cx)).text_size(px(11.5)).text_color(t.mu).child(self.agent_tokens_text(&agent.id))))
                            .when(show_lines, |row| {
                                row.child(div().flex_none().w(px(76.)).text_right().font_family(mono_font(cx)).text_size(px(11.5)).child(match figures::agent_lines(self.lines.as_ref(), &agent.id) {
                                    Some(f) => lines_span(f.added, f.removed, cx).justify_end().into_any_element(),
                                    None => div().text_color(t.fa).child(if self.lines.is_some() { "" } else { "\u{2014}" }).into_any_element(),
                                }))
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.selected = Some(id.clone());
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(glyph(group_status(group.title), 14., cx))
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(group.title))
                            .child(div().text_size(px(11.5)).text_color(t.fa).child(group.agents.len().to_string())),
                    )
                    .children(rows)
                    .into_any_element()
            })
            .collect();

        let list = if groups.is_empty() {
            div()
                .flex()
                .items_center()
                .justify_center()
                .py(px(40.))
                .child(empty_state(
                    "users",
                    "No past agents",
                    "Agents of this project that are no longer running appear here, grouped by how they ended: interrupted when Metal quit, finished, stopped by you, or failed.",
                    None,
                    cx,
                ))
                .into_any_element()
        } else {
            div().flex().flex_col().w_full().gap(px(16.)).px(px(18.)).py(px(14.)).children(groups).into_any_element()
        };

        let mut screen = AreaScreen::new("crew-past").scrolls(&self.scrolls, "crew-past").narrow(narrow).detail(list);
        if let Some(agent) = shown {
            screen = screen.aside(400., self.render_past_aside(agent, cx));
        }
        screen.into_any_element()
    }

    /// The selected past agent: what it is, how it ended, and what can still be done with it.
    fn render_past_aside(&self, agent: &AgentInfo, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let status = Status::from(agent.status);
        let parent = agent.parent_id.as_ref().and_then(|id| self.agents.iter().find(|a| &a.id == id)).map(|p| p.name.clone());
        let started = agent.created_at.as_deref().and_then(|c| time_label(c, now));
        let model = match &agent.effort {
            Some(effort) => format!("{} \u{b7} {effort}", agent.model),
            None => agent.model.clone(),
        };
        let interrupted = agent.status == AgentStatus::Interrupted;
        let (resume_id, stop_id) = (agent.id.clone(), agent.id.clone());
        let mut facts = KvList::new().label_width(90.);
        if let Some(branch) = agent.branch.clone() {
            facts = facts.row("Branch", div().font_family(mono_font(cx)).text_size(px(12.)).child(branch));
        }
        let tokens_text = match figures::agent_usage(self.usage.as_ref(), &agent.id) {
            Some(u) => figures::tokens_and_cost(&u.totals),
            None if self.usage.is_some() => "0".to_string(),
            None => "\u{2014}".to_string(),
        };
        let mut facts = facts.row("Last turn", last_note(agent)).row("Tokens", tokens_text);
        if let Some(f) = figures::agent_lines(self.lines.as_ref(), &agent.id) {
            facts = facts.row("Lines", div().child(lines_span(f.added, f.removed, cx)).child(figures::stale_sub(format!("{} \u{b7} {}", figures::files_label(f.files), if f.source == proto::LinesSource::Edits { "counted from its edits" } else { "from git" }), f.stale)));
        }
        let waiting: Vec<AnyElement> = self.needs().iter().filter(|n| n.agent_id.as_deref() == Some(agent.id.as_str())).map(|n| self.render_need_card(n, "past", cx)).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(glyph_for(SharedString::from(format!("title-g-{}", agent.id)), status, 14.))
                    .child(div().flex_none().child(icon(self.role_icon_of(agent), 14., t.mu)))
                    .child(div().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(agent.name.clone()))
                    .child(div().flex_none().child(status_label_word(agent, cx)))
                    .when(agent.reopened > 0, |row| row.child(div().flex_none().text_size(px(11.5)).text_color(t.mu).child(reopened_text(agent.reopened)))),
            )
            .child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(t.mu).child(format!(
                "{} \u{b7} {model} \u{b7} {}{}{}",
                agent.role,
                agent.account,
                parent.map(|p| format!(" \u{b7} started by {p}")).unwrap_or_default(),
                started.map(|s| format!(" \u{b7} {s}")).unwrap_or_default()
            )))
            .when(interrupted, |d| {
                d.child(Notice::new("past-interrupted", NoticeKind::Info, "Metal quit while this agent was mid-turn. Its worktree and branch are untouched."))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .when(interrupted, |d| {
                        d.child(Btn::new("past-resume", "Resume").kind(BtnKind::Primary).icon("play").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.request(proto::Command::AgentResume { agent_id: resume_id.clone() });
                            cx.notify();
                        })))
                    })
                    .when(agent.status.is_open(), |d| {
                        d.child(Btn::new("past-stop", "Stop\u{2026}").kind(BtnKind::Destructive).icon("circle-stop").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.shell.stop_confirm = Some(stop_id.clone());
                            cx.notify();
                        })))
                    })
                    .child(Btn::new("past-open", "Open in Agent tab").on_click({
                        let id = agent.id.clone();
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.show_agent(id.clone(), cx))
                    })),
            )
            .child(facts)
            .children((!waiting.is_empty()).then(|| section_label("Waiting for you", cx)))
            .children(waiting)
            .into_any_element()
    }
}


#[cfg(test)]
mod tests {
    use super::{by_agent_empty_text, session_percent, tools_line, usage_value};
    use metal_protocol::{AccountState, UsageWindow};

    // 2026-12-07T15:20:00Z
    const NOW: i64 = 1_796_656_800;

    #[test]
    fn tokens_by_agent_does_not_deny_the_turns_of_a_run_with_only_a_master() {
        assert_eq!(by_agent_empty_text(0), "No agent has finished a turn yet.");
        assert_eq!(by_agent_empty_text(70_899), "Only Master has finished turns so far.");
    }

    #[test]
    fn usage_reads_percent_and_reset() {
        assert_eq!(usage_value(62.4, Some("2026-12-07T17:10:00.000+01:00"), NOW), "62% \u{b7} 17:10");
        assert_eq!(usage_value(41., Some("2026-12-14T09:00:00.000+01:00"), NOW), "41% \u{b7} Mon 09:00");
        assert_eq!(usage_value(120., None, NOW), "100%");
        assert_eq!(usage_value(5., Some("soon"), NOW), "5%");
    }

    #[test]
    fn the_tool_list_is_cut_after_ten() {
        let tools: Vec<String> = (1..=13).map(|i| format!("t{i}")).collect();
        assert_eq!(tools_line(&tools, 10), "t1, t2, t3, t4, t5, t6, t7, t8, t9, t10 +3");
        assert_eq!(tools_line(&tools[..2], 10), "t1, t2");
        assert_eq!(tools_line(&[], 10), "");
    }

    #[test]
    fn the_strip_reads_the_session_window() {
        let mut a = AccountState {
            name: "work".into(),
            config_dir: "/".into(),
            plan: None,
            ok: true,
            checked: true,
            problem: None,
            usage: vec![UsageWindow { kind: "weekly_all".into(), percent: 77., resets_at: None }],
            paused: false,
            pause_reason: None,
            resumes_at: None,
            active: 0,
            queued: 0,
        };
        assert_eq!(session_percent(&a), None);
        a.usage.push(UsageWindow { kind: "session".into(), percent: 62., resets_at: None });
        assert_eq!(session_percent(&a), Some(62.));
    }
}

#[cfg(test)]
mod past_tests {
    use super::{aside_agent, context_is_high, context_text, group_status, last_note, reopened_text, task_text, waiting_text};
    use crate::ui::glyph::Status;
    use super::super::shell::PastGroup;
    use metal_protocol::{AgentInfo, AgentStatus};

    fn agent(id: &str, now: &str, task: &str) -> AgentInfo {
        AgentInfo {
            seq: None,
            id: id.into(),
            parent_id: None,
            role: "developer".into(),
            name: id.into(),
            status: AgentStatus::Done,
            account: "work".into(),
            model: "sonnet".into(),
            effort: None,
            cwd: "/".into(),
            depth: 0,
            task: task.into(),
            now: now.into(),
            session_id: None,
            tools: vec![],
            branch: None,
            workflow_run: None,
            workflow_step: None,
            workflow_item: None,
            run: None,
            created_at: None,
            ending: None,
            waiting: None,
            reopened: 0,
            context_tokens: None,
            task_id: None,
            tier: None,
            now_since: None,
            role_stale: false,
        }
    }

    #[test]
    fn the_last_note_is_what_it_did_else_its_task() {
        assert_eq!(last_note(&agent("a", "Editing docs/api.md", "Write docs")), "Editing docs/api.md");
        assert_eq!(last_note(&agent("a", "  ", "\n Write docs\nmore")), "Write docs");
        assert_eq!(last_note(&agent("a", "", "")), "");
    }

    #[test]
    fn waiting_names_the_reason_once_and_the_time_when_there_is_one() {
        use metal_protocol::Waiting;
        let w = |reason: &str, until: Option<&str>| Waiting { reason: reason.into(), until: until.map(String::from) };
        assert_eq!(waiting_text(&w("the CI run", None)), "waiting for the CI run");
        assert_eq!(waiting_text(&w("the CI run", Some("2026-12-07T09:30:00.000+01:00"))), "waiting for the CI run \u{b7} checks again at 09:30");
        assert_eq!(waiting_text(&w("the CI run", Some("soon"))), "waiting for the CI run");
    }

    #[test]
    fn the_task_row_has_the_title_or_just_the_number() {
        use metal_protocol::{Task, TaskStatus};
        let task = Task { design: Default::default(), needs_design: false, id: 7, title: "Redis counter store".into(), detail: None, status: TaskStatus::Doing, owner_id: None, owner: None, created_by: "x".into(), note: None, created_at: "t".into(), updated_at: "t".into(), needs: vec![], files: vec![], tier: None };
        assert_eq!(task_text(7, std::slice::from_ref(&task)), "#7 Redis counter store");
        assert_eq!(task_text(8, &[task]), "#8");
        assert_eq!(reopened_text(2), "reopened \u{d7}2");
    }

    #[test]
    fn the_context_row_reads_in_thousands_and_turns_amber_above_150k() {
        assert_eq!(context_text(84_212), "84k");
        assert_eq!(context_text(999), "999");
        assert_eq!(context_text(1_000), "1k");
        assert_eq!(context_text(150_000), "150k");
        assert_eq!(context_text(1_200_000), "1.2M");
        assert!(!context_is_high(150_000) && context_is_high(150_001));
    }

    #[test]
    fn groups_have_their_glyphs() {
        assert_eq!(group_status("Interrupted"), Status::Interrupted);
        assert_eq!(group_status("Finished"), Status::Done);
        assert_eq!(group_status("Stopped"), Status::Stopped);
        assert_eq!(group_status("Failed"), Status::Error);
    }

    #[test]
    fn the_aside_shows_the_selection_or_the_first() {
        let (a, b, c) = (agent("a", "", ""), agent("b", "", ""), agent("c", "", ""));
        let groups = vec![PastGroup { title: "Finished", agents: vec![&a, &b] }, PastGroup { title: "Failed", agents: vec![&c] }];
        assert_eq!(aside_agent(&groups, Some("c")).map(|x| x.id.as_str()), Some("c"));
        assert_eq!(aside_agent(&groups, Some("gone")).map(|x| x.id.as_str()), Some("a"));
        assert_eq!(aside_agent(&groups, None).map(|x| x.id.as_str()), Some("a"));
        assert!(aside_agent(&[], Some("a")).is_none());
    }
}
