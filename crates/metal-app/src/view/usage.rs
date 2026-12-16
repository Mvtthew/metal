//! The Usage screen (screens.md 3.25, round3.md part 1): five stat cards, tokens per day by account,
//! limit use over time with the pauses, the largest runs and agents, the breakdown, the pauses of
//! the range, the prices card and Export CSV, then the accounts with their plan, their 5-hour and
//! weekly bars and the pause state with its countdown and "Resume now". Every money figure is an
//! estimate and says so; the numbers come from `usage.report` (see `reports.rs`).

use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::{AccountState, BreakdownRow, LimitKind, ReportBucket, ReportScope, UsageBreakdown, UsageReport};

use super::figure_views::with_tip;
use super::figures;
use super::settings::{account_status, agents_line, paused_agents, paused_band_text, plan_text, usage_rows};
use super::shell::time_label;
use super::{AppView, resume_time};
use crate::ui::charts::{BarChart, ChartSeries, LineChart};
use crate::ui::components::{Btn, BtnKind, TagKind, bar_id, card, empty_state, live_figure, mono_font, section_label, seg_group, seg_item, tag};
use crate::ui::forms::{MenuEntry, MenuOption, Select};
use crate::ui::glyph::{Status, glyph};
use crate::ui::icons::icon;
use crate::ui::layout::is_narrow;
use crate::ui::theme::tokens;

/// The accounts that are paused now, with the text of the "Paused now" card: the count, and who.
pub fn paused_now(accounts: &[AccountState]) -> (usize, String) {
    let paused: Vec<&AccountState> = accounts.iter().filter(|a| a.paused).collect();
    let names = paused.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
    (paused.len(), if paused.is_empty() { "no account at a limit".to_string() } else { names })
}

/// The ranges the Usage select offers, in days.
const RANGES: [u32; 4] = [7, 14, 30, 90];

/// The breakdown dimensions in the order of the select, with their names.
pub const DIMENSIONS: [(UsageBreakdown, &str); 5] = [
    (UsageBreakdown::Role, "By role"),
    (UsageBreakdown::Account, "By account"),
    (UsageBreakdown::Model, "By model"),
    (UsageBreakdown::Workflow, "By workflow"),
    (UsageBreakdown::Project, "By project"),
];

/// `14 days`: the range as the sub-line of the stat cards says it.
pub fn range_words(days: u32) -> String {
    if days == 365 { "1 year".into() } else { format!("{days} days") }
}

/// A line under the chart title: `38.2M tokens · ≈$412 est.`
pub fn total_line(report: &UsageReport) -> String {
    format!("{} tokens \u{b7} {} est.", figures::tokens_short(figures::tokens_all(&report.totals)), figures::cost_short(&report.totals))
}

/// The right-hand text of a breakdown row: `21.4M ≈$171`.
pub fn breakdown_value(row: &BreakdownRow) -> String {
    format!("{} {}", figures::tokens_short(figures::tokens_all(&row.totals)), figures::cost_short(&row.totals))
}

/// The name of a run in a list: its title, or `Run #7`.
pub fn run_name(title: Option<&str>, number: u32) -> String {
    title.filter(|t| !t.trim().is_empty()).map(str::to_string).unwrap_or_else(|| format!("Run #{number}"))
}

/// Where a pause started and ended, `Mon 3 Dec 21:10 to 22:10`, or `since 21:10` for an open one.
pub fn pause_span(started: &str, ended: Option<&str>, now: i64) -> String {
    let start = time_label(started, now).unwrap_or_else(|| started.to_string());
    match ended {
        Some(end) => format!("{start} to {}", resume_time::clock(end)),
        None => format!("since {start}"),
    }
}

impl AppView {
    /// One account of the Usage screen: plan, bars and pause state.
    fn render_usage_account(&self, account: &AccountState, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let paused = paused_agents(&self.agents, &account.name);
        let (status, word) = account_status(account);
        let name = account.name.clone();
        let countdown = account.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now));
        card(cx)
            .px(px(18.))
            .py(px(14.))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(320.))
            .gap(px(10.))
            .when(account.paused, |c| c.border_color(t.vio_line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(if account.paused { t.vio } else { t.tx }).child(account.name.clone()))
                    .children(account.plan.is_some().then(|| plan_text(account)).flatten().map(|plan| tag(plan, TagKind::Neutral, None, cx)))
                    .child(div().flex_1())
                    .child(glyph(status, 14., cx))
                    .child(div().flex_none().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.status(status)).child(word)),
            )
            .children(usage_rows(account, now, cx))
            .when(account.usage.is_empty(), |c| c.child(div().text_size(px(12.)).text_color(t.mu).child("No usage read yet. Metal reads it after each turn.")))
            .child(div().text_size(px(12.)).text_color(t.mu).child(agents_line(account, paused)))
            .when(account.paused, |c| {
                c.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.vio_line)
                        .bg(t.vio_tint)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .children(countdown.map(|(count, tip)| div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.vio).child(format!("{count} \u{b7} {tip}"))))
                                .child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(t.tx2).child(paused_band_text(account, paused))),
                        )
                        .child(
                            Btn::new(SharedString::from(format!("usage-resume-{}", account.name)), "Resume now")
                                .icon("play")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resume_account(name.clone(), cx))),
                        ),
                )
            })
            .into_any_element()
    }

    /// The select of a control row: a width, the shown value and what each entry does.
    fn usage_select<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        width: f32,
        current: T,
        options: Vec<(T, String)>,
        set: impl Fn(&mut AppView, T, &mut Context<AppView>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Select {
        let view = cx.entity();
        let shown = options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_default();
        Select::new(id, shown).width(width).menu(move || {
            options
                .iter()
                .map(|(value, label)| {
                    let (view, set, value) = (view.clone(), set.clone(), value.clone());
                    MenuEntry::item(MenuOption::new(label.clone()).checked(value == current).on_click(move |_, _, cx| {
                        let value = value.clone();
                        view.update(cx, |this, cx| set(this, value, cx));
                    }))
                })
                .collect()
        })
    }

    /// The row of controls: Day/Week/Month, the range, the project, the account and Export CSV.
    fn render_usage_controls(&self, report: Option<&UsageReport>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let state = &self.reports;
        let seg = seg_group(
            [(ReportBucket::Day, "Day"), (ReportBucket::Week, "Week"), (ReportBucket::Month, "Month")]
                .into_iter()
                .enumerate()
                .map(|(i, (bucket, label))| {
                    seg_item(("usage-bucket", i), label.to_string(), state.bucket == bucket, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_usage_bucket(bucket, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );
        let range = self.usage_select("usage-range", 130., state.days, RANGES.iter().map(|d| (*d, figures::range_label(*d))).collect(), |this, d, cx| this.set_usage_days(d, cx), cx);
        let scope = self.usage_select(
            "usage-project",
            130.,
            state.scope,
            vec![(ReportScope::Project, "This project".to_string()), (ReportScope::All, "All projects".to_string())],
            |this, s, cx| this.set_usage_scope(s, cx),
            cx,
        );
        let mut accounts = vec![(None, "All accounts".to_string())];
        let names: Vec<String> = report.map(|r| r.accounts.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| self.accounts.iter().map(|a| a.name.clone()).collect());
        accounts.extend(names.into_iter().map(|n| (Some(n.clone()), n)));
        let account = self.usage_select("usage-account", 140., state.account.clone(), accounts, |this, a, cx| this.set_usage_account(a, cx), cx);
        let exporting = state.exporting();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(seg)
            .child(range)
            .child(scope)
            .child(account)
            .child(div().flex_1())
            .children(state.export_note.as_ref().map(|n| div().max_w(px(380.)).truncate().text_size(px(11.5)).text_color(if n.ok { t.mu } else { t.red }).child(n.text.clone())))
            .child(
                Btn::new("usage-export", if exporting { "Exporting\u{2026}" } else { "Export CSV" })
                    .icon("download")
                    .kind(BtnKind::Default)
                    .disabled(exporting || report.is_none())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.export_usage(cx))),
            )
            .into_any_element()
    }

    /// The five stat cards. With no report yet they show dashes and say they are loading.
    fn render_usage_stats(&self, report: Option<&UsageReport>, cx: &mut Context<Self>) -> AnyElement {
        let (paused_count, paused_names) = paused_now(&self.accounts);
        let card_of = |label: &'static str, value: String, sub: String, tip: Option<String>, cx: &App| {
            let figure = live_figure(label, value, Some(sub.into()), cx);
            div().flex_1().min_w(px(150.)).child(match tip {
                Some(tip) => with_tip(SharedString::from(format!("usage-stat-{label}")), tip, figure).size_full().into_any_element(),
                None => figure.into_any_element(),
            })
        };
        let days = self.reports.days;
        let loading = if self.reports.usage_loading() { "loading\u{2026}".to_string() } else { "not read yet".to_string() };
        let cards = match report {
            Some(r) => {
                let t = &r.totals;
                let pauses = (r.pause_count.to_string(), figures::pause_summary(r));
                vec![
                    card_of("Tokens in", figures::tokens_short(figures::tokens_in(t)), format!("{} \u{b7} {}% cached", range_words(days), figures::percent_cached(t)), None, cx),
                    card_of("Tokens out", figures::tokens_short(t.output), figures::out_of_in(t), None, cx),
                    card_of("Cached", figures::tokens_short(t.cache_read), format!("{}% of tokens in", figures::percent_cached(t)), None, cx),
                    card_of("Cost estimate", figures::cost_short(t), "at API prices \u{b7} not billed".into(), Some(figures::cost_tip(t)), cx),
                    card_of("Limit pauses", pauses.0, pauses.1, None, cx),
                ]
            }
            None => {
                let dash = || "\u{2014}".to_string();
                vec![
                    card_of("Tokens in", dash(), loading.clone(), None, cx),
                    card_of("Tokens out", dash(), loading.clone(), None, cx),
                    card_of("Cached", dash(), loading.clone(), None, cx),
                    card_of("Cost estimate", "\u{2248}$\u{2014}".into(), "at API prices \u{b7} not billed".into(), None, cx),
                    card_of("Limit pauses", dash(), loading, None, cx),
                ]
            }
        };
        // "Paused now" stays as the sixth figure: who is at a limit this minute.
        let paused = card_of("Paused now", paused_count.to_string(), paused_names, None, cx);
        div().flex().flex_wrap().gap(px(10.)).children(cards).child(paused).into_any_element()
    }

    /// Tokens per day (or week or month) by account, stacked.
    fn render_usage_tokens_chart(&self, report: &UsageReport, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let data = figures::stack_data(report, 6);
        let count = data.starts.len();
        let labels: Vec<String> = data
            .starts
            .iter()
            .map(|s| if report.bucket == ReportBucket::Day && count <= 8 { resume_time::parse_date(s).map(|d| format!("{} {}", resume_time::date_weekday(d), d.2)).unwrap_or_else(|| s.clone()) } else { figures::bucket_label(s, report.bucket) })
            .collect();
        let series: Vec<ChartSeries> = data
            .keys
            .iter()
            .map(|(key, values)| {
                let slot = if key == "Other" { 5 } else { figures::key_slot(&report.accounts, key).min(4) };
                ChartSeries::new(key.clone(), values.clone()).slot(slot).note(figures::tokens_short(values.iter().sum::<f32>() as u64))
            })
            .collect();
        let unit = match report.bucket {
            ReportBucket::Day => "day",
            ReportBucket::Week => "week",
            ReportBucket::Month => "month",
        };
        card(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(format!("Tokens per {unit} by account")))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child(total_line(report))),
            )
            .child(BarChart::new(labels, series).stacked(true).height(130.).id("usage-chart"))
            .into_any_element()
    }

    /// How much of each limit was used over the window, with the pause line and the pauses.
    fn render_usage_limit_chart(&self, report: &UsageReport, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let kind = self.reports.limit_kind;
        let weekly = kind == LimitKind::WeeklyAll;
        const SAMPLES: usize = 48;
        let seg = seg_group(
            [(LimitKind::Session, "5-hour"), (LimitKind::WeeklyAll, "Week")]
                .into_iter()
                .enumerate()
                .map(|(i, (k, label))| {
                    seg_item(("limit-kind", i), label.to_string(), kind == k, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_limit_kind(k, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );
        let body = match figures::limit_grid(&report.limit_series, SAMPLES) {
            Some(grid) => {
                let labels: Vec<String> = (0..SAMPLES).map(|i| figures::grid_label(&grid, i, SAMPLES, weekly)).collect();
                let series: Vec<ChartSeries> = report
                    .limit_series
                    .iter()
                    .zip(grid.values.iter())
                    .map(|(s, values)| ChartSeries::new(s.account.clone(), values.clone()).slot(figures::key_slot(&report.accounts, &s.account).min(4)).note(format!("{:.0}%", values.last().copied().unwrap_or(0.))))
                    .collect();
                let pause_at = report.limit_series.first().map(|s| s.pause_at_percent as f32).unwrap_or(80.);
                // One band: the longest pause of the window that overlaps the grid.
                let band = report
                    .pauses
                    .iter()
                    .filter(|p| (p.window == "session") == !weekly)
                    .filter_map(|p| {
                        let from = resume_time::parse_iso(&p.started_at)?.epoch;
                        let to = p.ended_at.as_deref().and_then(resume_time::parse_iso).map(|t| t.epoch);
                        let range = figures::band_range(grid.start, grid.end, SAMPLES, from, to)?;
                        Some((range, p.account.clone(), resume_time::clock(&p.started_at)))
                    })
                    .max_by_key(|(r, _, _)| r.len());
                let mut chart = LineChart::new(labels, series).height(130.).y_max(100.).limit(pause_at, format!("pauses at {pause_at:.0}%"));
                if let Some((range, account, clock)) = band {
                    chart = chart.band(range, format!("{account} paused {clock}"));
                }
                chart.into_any_element()
            }
            None => div().py(px(30.)).text_size(px(12.)).text_color(t.mu).child("No limit reading in this window yet. Metal reads the limits after each turn.").into_any_element(),
        };
        card(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Limit use"))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child(if weekly { "last 7 days" } else { "last 12 hours" }))
                    .child(div().flex_1())
                    .child(seg),
            )
            .child(body)
            .into_any_element()
    }

    /// Largest runs and largest agents of the range.
    fn render_usage_largest(&self, report: &UsageReport, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let all = report.scope == ReportScope::All;
        let row = |id: SharedString, title: String, project: Option<String>, live: bool, totals: &metal_protocol::UsageTotals, max: u64, cx: &App| {
            let tip = figures::cost_tip(totals);
            let fraction = figures::tokens_all(totals) as f32 / max.max(1) as f32;
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .child(div().flex_none().w(px(150.)).truncate().text_size(px(12.)).text_color(tokens(cx).tx).child(title))
                .children(project.map(|p| div().flex_none().max_w(px(70.)).truncate().text_size(px(11.)).text_color(tokens(cx).fa).child(p)))
                .children(live.then(|| tag("live", TagKind::Info, None, cx)))
                .child(div().flex_1().min_w(px(40.)).flex().child(bar_id(SharedString::from(format!("usage-largest-bar-{}", id)), fraction, tokens(cx).chart[0], 6., cx)))
                .child(with_tip(id, tip, div().flex_none().w(px(104.)).flex().justify_end().font_family(mono_font(cx)).text_size(px(11.)).text_color(tokens(cx).tx2).child(format!("{} {}", figures::tokens_short(figures::tokens_all(totals)), figures::cost_short(totals)))))
                .into_any_element()
        };
        let runs_max = report.largest_runs.iter().map(|r| figures::tokens_all(&r.totals)).max().unwrap_or(0);
        let runs: Vec<AnyElement> = report
            .largest_runs
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, r)| row(SharedString::from(format!("big-run-{i}")), run_name(r.title.as_deref(), r.number), all.then(|| r.project_name.clone()), r.live, &r.totals, runs_max, cx))
            .collect();
        let agents_max = report.largest_agents.iter().map(|r| figures::tokens_all(&r.totals)).max().unwrap_or(0);
        let agents: Vec<AnyElement> = report
            .largest_agents
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, a)| row(SharedString::from(format!("big-agent-{i}")), a.name.clone(), all.then(|| a.project_name.clone()), false, &a.totals, agents_max, cx))
            .collect();
        let section = |title: &str, rows: Vec<AnyElement>, none: &str| {
            div().flex().flex_col().child(div().pb(px(4.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.fa).child(title.to_uppercase())).child(if rows.is_empty() {
                div().text_size(px(12.)).text_color(t.mu).child(none.to_string()).into_any_element()
            } else {
                div().flex().flex_col().children(rows).into_any_element()
            })
        };
        card(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.))
            .gap(px(12.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Largest in this range"))
            .child(section("Runs", runs, "No run recorded tokens in this range."))
            .child(section("Agents", agents, "No agent recorded tokens in this range."))
            .into_any_element()
    }

    /// The breakdown card: a select over the five dimensions, bars of tokens, cost at the right.
    fn render_usage_breakdown(&self, report: &UsageReport, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let rows = figures::fold_other(&report.breakdown, 6);
        let max = rows.iter().map(|r| figures::tokens_all(&r.totals)).max().unwrap_or(0).max(1);
        let select = self.usage_select("usage-breakdown", 140., self.reports.breakdown, DIMENSIONS.iter().map(|(d, n)| (*d, n.to_string())).collect(), |this, d, cx| this.set_usage_breakdown(d, cx), cx);
        let list: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let tip = figures::cost_tip(&r.totals);
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(26.))
                    .child(div().flex_none().w(px(110.)).truncate().text_size(px(12.)).text_color(t.tx2).child(r.label.clone()))
                    .child(div().flex_1().min_w(px(40.)).flex().child(bar_id(SharedString::from(format!("usage-break-bar-{i}")), figures::tokens_all(&r.totals) as f32 / max as f32, if r.key == "other" { t.chart[5] } else { t.chart[i.min(4)] }, 6., cx)))
                    .child(with_tip(SharedString::from(format!("breakdown-{i}")), tip, div().flex_none().w(px(128.)).flex().justify_end().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.tx2).child(breakdown_value(r))))
                    .into_any_element()
            })
            .collect();
        card(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(340.))
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(8.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Breakdown")).child(div().flex_1()).child(select))
            .child(if list.is_empty() { div().text_size(px(12.)).text_color(t.mu).child("Nothing to break down in this range.").into_any_element() } else { div().flex().flex_col().children(list).into_any_element() })
            .into_any_element()
    }

    /// The prices card: where the table comes from, and the models that have no price.
    fn render_usage_prices(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let body: AnyElement = match &self.reports.prices {
            None => div().text_size(px(12.)).text_color(t.mu).child("Reading the price table\u{2026}").into_any_element(),
            Some(p) => {
                let files: Vec<AnyElement> = p
                    .files
                    .iter()
                    .map(|f| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_none().w(px(58.)).text_size(px(11.5)).text_color(t.fa).child(f.layer.clone()))
                            .child(div().flex_1().min_w_0().truncate().font_family(mono_font(cx)).text_size(px(11.)).text_color(if f.exists { t.tx2 } else { t.fa }).child(f.path.clone()))
                            .child(div().flex_none().text_size(px(11.)).text_color(t.fa).child(if f.exists { "in use" } else { "not created" }))
                            .into_any_element()
                    })
                    .collect();
                let unpriced: Vec<AnyElement> = p
                    .unpriced
                    .iter()
                    .map(|u| {
                        let sdk = u.sdk_cost_usd.map(|c| format!(" \u{b7} the SDK reported {}", figures::cost_short(&metal_protocol::UsageTotals { cost_usd: Some(c), ..Default::default() }))).unwrap_or_default();
                        div().flex().gap(px(8.)).text_size(px(12.)).child(div().font_family(mono_font(cx)).text_color(t.tx).child(u.model.clone())).child(div().text_color(t.mu).child(format!("{} tokens{sdk}", figures::tokens_short(u.tokens)))).into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().flex().flex_col().gap(px(3.)).children(files))
                    .child(if unpriced.is_empty() {
                        div().text_size(px(12.)).text_color(t.mu).child(format!("Every model seen has a price ({} priced).", p.models.len())).into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_size(px(12.)).text_color(t.mu).child("No price for these models; their tokens count, their cost does not (the cost shows a +):"))
                            .children(unpriced)
                            .into_any_element()
                    })
                    .into_any_element()
            }
        };
        card(cx)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Prices"))
                    .child(div().text_size(px(11.5)).text_color(t.mu).child("per million tokens, US dollars"))
                    .child(div().flex_1())
                    .child(Btn::new("prices-open", "Open file").kind(BtnKind::Ghost).icon("file-text").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_prices_file(cx)))),
            )
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_usage(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let narrow = is_narrow(self.shell.window_width);
        let now = resume_time::now_epoch();
        let key = self.wanted_usage_key();
        // The report of the controls, or the one still on screen while the new one is on its way.
        let report = self.reports.usage_for(&key).or_else(|| self.reports.report.as_ref().map(|(_, r)| r));
        let accounts: Vec<AnyElement> = self.accounts.iter().map(|a| self.render_usage_account(a, cx)).collect();
        let empty = report.is_some_and(|r| figures::tokens_all(&r.totals) == 0 && r.pauses.is_empty());

        let paused_rows: Vec<AnyElement> = self
            .accounts
            .iter()
            .filter(|a| a.paused)
            .map(|a| {
                let until = a.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now)).map(|(_, tip)| tip.replace("Resumes ", "resumes "));
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(7.))
                    .child(glyph(Status::Paused, 14., cx))
                    .child(div().flex_none().w(px(90.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.vio).child(a.name.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.tx2).child(match (&a.pause_reason, until) {
                        (Some(reason), Some(until)) => format!("{} \u{b7} {until}", reason.trim_end_matches('.')),
                        (Some(reason), None) => reason.trim_end_matches('.').to_string(),
                        (None, Some(until)) => format!("Paused \u{b7} {until}"),
                        (None, None) => "Paused".to_string(),
                    }))
                    .into_any_element()
            })
            .collect();
        // Pauses of the range that are over.
        let past_rows: Vec<AnyElement> = report
            .map(|r| {
                r.pauses
                    .iter()
                    .filter(|p| p.ended_at.is_some())
                    .enumerate()
                    .map(|(i, p)| {
                        div()
                            .id(("past-pause", i))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .py(px(6.))
                            .border_t_1()
                            .border_color(t.line)
                            .child(icon("check", 14., t.fa))
                            .child(div().flex_none().w(px(90.)).text_size(px(12.5)).text_color(t.tx2).child(p.account.clone()))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.mu).child(format!("{} \u{b7} {}", p.reason.trim_end_matches('.'), pause_span(&p.started_at, p.ended_at.as_deref(), now))))
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        let history: AnyElement = match report {
            Some(_) if empty => centred_empty(empty_state(
                "chart-column",
                "No usage recorded in this range",
                "Metal records tokens when an agent finishes a turn. Pick a longer range, or another project or account.",
                None,
                cx,
            )),
            Some(r) => div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(div().flex().flex_wrap().gap(px(14.)).when(narrow, |d| d.flex_nowrap().flex_col()).child(self.render_usage_tokens_chart(r, cx)).child(self.render_usage_limit_chart(r, cx)))
                .child(div().flex().flex_wrap().gap(px(14.)).when(narrow, |d| d.flex_nowrap().flex_col()).child(self.render_usage_largest(r, cx)).child(self.render_usage_breakdown(r, cx)))
                .into_any_element(),
            None => match &self.reports.report_error {
                Some(error) => centred_empty(empty_state("triangle-alert", "The usage report could not be read", error.clone(), None, cx)),
                None => centred_empty(empty_state("chart-column", "Reading usage", "Metal is adding up the turns of this range.", None, cx)),
            },
        };

        div()
            .id("usage")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle("usage"))
            .bg(t.bg)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .px(px(18.))
                    .py(px(14.))
                    .child(self.render_usage_controls(report, cx))
                    .child(self.render_usage_stats(report, cx))
                    .child(history)
                    .child(section_label("Accounts", cx))
                    .child(if self.accounts.is_empty() {
                        empty_state(
                            "user",
                            "No accounts yet",
                            "Accounts come from the Claude config folders Metal finds. Each one appears here with its plan, how much of its 5-hour and weekly limits is used, and whether it is paused.",
                            None,
                            cx,
                        )
                        .into_any_element()
                    } else {
                        div().flex().flex_wrap().gap(px(14.)).when(narrow, |d| d.flex_nowrap().flex_col()).children(accounts).into_any_element()
                    })
                    .child(section_label("Paused at a limit", cx))
                    .child(card(cx).py(px(8.)).child(if paused_rows.is_empty() && past_rows.is_empty() {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .py(px(6.))
                            .text_size(px(12.))
                            .text_color(t.mu)
                            .child(icon("check", 14., t.add))
                            .child("No account is paused. When one reaches a limit, it is listed here with the time it resumes.")
                            .into_any_element()
                    } else {
                        div().flex().flex_col().children(paused_rows).children(past_rows).into_any_element()
                    }))
                    .child(self.render_usage_prices(cx))
                    .child(div().text_size(px(11.)).text_color(t.fa).child("Every cost here is an estimate at per-token API prices. Your subscriptions are flat-fee; nothing is billed per token.")),
            )
            .into_any_element()
    }
}

fn centred_empty(content: Div) -> AnyElement {
    div().flex().justify_center().py(px(24.)).child(content).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{breakdown_value, paused_now, pause_span, range_words, run_name};
    use core::prelude::v1::test;
    use metal_protocol::{AccountState, BreakdownRow, UsageTotals};

    fn account(name: &str, paused: bool) -> AccountState {
        AccountState {
            name: name.into(),
            config_dir: "/".into(),
            plan: None,
            ok: true,
            checked: true,
            problem: None,
            usage: vec![],
            paused,
            pause_reason: None,
            resumes_at: None,
            active: 0,
            queued: 0,
        }
    }

    #[test]
    fn the_paused_card_names_the_accounts_at_a_limit() {
        assert_eq!(paused_now(&[]), (0, "no account at a limit".to_string()));
        assert_eq!(paused_now(&[account("personal", false), account("work", true)]), (1, "work".to_string()));
        assert_eq!(paused_now(&[account("personal", true), account("work", true)]), (2, "personal, work".to_string()));
    }

    #[test]
    fn titles_and_ranges_are_written_for_the_cards() {
        assert_eq!((range_words(14), range_words(365)), ("14 days".to_string(), "1 year".to_string()));
        assert_eq!(run_name(Some("Rate limiting"), 7), "Rate limiting");
        assert_eq!(run_name(Some("  "), 7), "Run #7");
        assert_eq!(run_name(None, 3), "Run #3");
    }

    #[test]
    fn a_breakdown_row_says_tokens_then_the_estimate() {
        let totals = UsageTotals { input: 3_000_000, output: 1_400_000, cache_read: 17_000_000, cache_write: 0, cost_usd: Some(171.2), unpriced_tokens: 0, turns: 4 };
        let row = BreakdownRow { key: "m".into(), label: "m".into(), totals };
        assert_eq!(breakdown_value(&row), "21.4M \u{2248}$171");
        let unpriced = UsageTotals { unpriced_tokens: 500, ..totals };
        assert!(breakdown_value(&BreakdownRow { key: "m".into(), label: "m".into(), totals: unpriced }).ends_with('+'));
    }

    #[test]
    fn a_pause_says_when_it_began_and_ended() {
        let now = 1_796_656_800;
        assert!(pause_span("2026-12-07T21:10:00.000+01:00", Some("2026-12-07T22:10:00.000+01:00"), now).ends_with("to 22:10"));
        assert!(pause_span("2026-12-07T21:10:00.000+01:00", None, now).starts_with("since "));
    }
}
