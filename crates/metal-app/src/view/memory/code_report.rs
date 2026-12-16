//! Code → Report (screens.md 3.20): lines added and removed over time as diverging bars, by role,
//! the live run by agent and branch, and the runs with the commits they produced. The numbers come
//! from `lines.report` and `lines.updated`; the history counts committed lines.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::{LinesLive, LinesReport, ReportBucket, ReportScope};

use super::super::figure_views::{lines_span, lines_span_stale};
use super::super::figures;
use super::super::resume_time;
use super::super::shell::time_label;
use super::super::AppView;
use crate::ui::components::{TagKind, bar, card, empty_state, mono_font, seg_group, seg_item, tag};
use crate::ui::forms::{MenuEntry, MenuOption, Select};
use crate::ui::glyph::{Status, glyph};
use crate::ui::theme::tokens;

/// The height of the part above the baseline; the part below is 0.6 of it, as drawn.
const PLOT_UP: f32 = 110.;

/// The chart slot of a group: "you" is the teal of the design, the others take the slots in order.
pub fn group_slot(key: &str, position: usize) -> usize {
    if key == "you" {
        return 2;
    }
    let others_before = position;
    // Slots 0, 1, 3, 4, 5 for the groups that are not "you".
    [0, 1, 3, 4, 5][others_before.min(4)]
}

/// The label under a bar: `Tue 1` for days of a short range, the day number for a long one.
pub fn x_label(start: &str, bucket: ReportBucket, count: usize) -> String {
    match (bucket, resume_time::parse_date(start)) {
        (ReportBucket::Day, Some(date)) if count <= 8 => format!("{} {}", resume_time::date_weekday(date), date.2),
        _ => figures::bucket_label(start, bucket),
    }
}

/// The tooltip of a bar: `Tue 1: +420 −130`.
pub fn bar_tip(start: &str, bucket: ReportBucket, added: u64, removed: u64) -> String {
    let name = match (bucket, resume_time::parse_date(start)) {
        (ReportBucket::Day, Some(date)) => format!("{} {}", resume_time::date_weekday(date), date.2),
        _ => figures::bucket_name(start, bucket),
    };
    format!("{name}: {}", figures::lines_label(added, removed))
}

/// `Lines changed · last 7 days`.
pub fn card_title(days: u32) -> String {
    format!("Lines changed \u{b7} {}", figures::range_label(days).to_lowercase())
}

/// The name of a branch without the `metal/run-N/` prefix of the agents' branches.
pub fn short_branch(branch: &str) -> &str {
    branch.strip_prefix("metal/").and_then(|rest| rest.split_once('/')).map(|(_, name)| name).unwrap_or(branch)
}

/// The agents of the live run that have lines, most added first.
pub fn live_rows<'a>(lines: &'a LinesLive, run_agents: Option<&[String]>) -> Vec<&'a metal_protocol::AgentLines> {
    let mut rows: Vec<&metal_protocol::AgentLines> = lines.agents.iter().filter(|a| run_agents.is_none_or(|ids| ids.contains(&a.agent_id))).collect();
    rows.sort_by(|a, b| (b.figure.added + b.figure.removed).cmp(&(a.figure.added + a.figure.removed)));
    rows
}

impl AppView {
    pub(in crate::view) fn render_code_report(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let key = self.wanted_lines_key();
        let body = match self.reports.lines_for(&key) {
            Some(report) => self.render_lines_report(report, narrow, cx),
            None => match &self.reports.lines_error {
                Some(error) => centred(empty_state("triangle-alert", "The report could not be read", error.clone(), None, cx)),
                None => centred(empty_state("chart-column", "Loading the report", "Metal is adding up the lines of this range.", None, cx)),
            },
        };
        div().id("code-report").flex().flex_col().flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&self.scrolls.handle("code-report")).bg(t.bg).child(body).into_any_element()
    }

    fn render_lines_report(&self, report: &LinesReport, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let empty = report.totals.added == 0 && report.totals.removed == 0 && report.totals.commits == 0 && self.lines.as_ref().is_none_or(|l| l.run.added + l.run.removed == 0);
        if empty {
            return centred(empty_state("chart-column", "No lines recorded in this range", "Metal counts the lines an agent adds and removes in its branch and through its edits. They appear here once an agent has changed a file or made a commit.", None, cx));
        }
        let view = cx.entity();

        // The controls: Day / Week / Month, the range, the project.
        let buckets = [(ReportBucket::Day, "Day"), (ReportBucket::Week, "Week"), (ReportBucket::Month, "Month")];
        let seg = seg_group(
            buckets
                .iter()
                .enumerate()
                .map(|(i, (bucket, label))| {
                    let bucket = *bucket;
                    seg_item(("lines-bucket", i), label.to_string(), self.reports.lines_bucket == bucket, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_lines_bucket(bucket, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );
        let days = self.reports.lines_days;
        let range_select = {
            let view = view.clone();
            Select::new("lines-range", figures::range_label(days)).width(130.).menu(move || {
                figures::RANGES
                    .iter()
                    .map(|&d| {
                        let view = view.clone();
                        MenuEntry::item(MenuOption::new(figures::range_label(d)).checked(d == days).on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.set_lines_days(d, cx));
                        }))
                    })
                    .collect()
            })
        };
        let scope = self.reports.lines_scope;
        let project_name = self.project_name();
        let project_select = {
            let view = view.clone();
            let shown = if scope == ReportScope::All { "All projects".to_string() } else { project_name.clone() };
            Select::new("lines-project", shown).width(130.).menu(move || {
                [(ReportScope::Project, project_name.clone()), (ReportScope::All, "All projects".to_string())]
                    .into_iter()
                    .map(|(s, label)| {
                        let view = view.clone();
                        MenuEntry::item(MenuOption::new(label).checked(s == scope).on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.set_lines_scope(s, cx));
                        }))
                    })
                    .collect()
            })
        };

        // The diverging bars.
        let scale = figures::lines_scale(&report.buckets);
        let count = report.buckets.len();
        let columns: Vec<AnyElement> = report
            .buckets
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let tip: SharedString = bar_tip(&b.start, report.bucket, b.added, b.removed).into();
                div()
                    .id(("lines-col", i))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(div().flex().flex_col().justify_end().items_center().w_full().h(px(PLOT_UP)).child(div().w(px(24.)).max_w_full().h(px(figures::lines_bar_height(b.added, scale, PLOT_UP))).rounded_t(px(4.)).bg(t.add)))
                    .child(div().w_full().h(px(2.)).bg(t.line2))
                    .child(div().flex().flex_col().items_center().w_full().h(px(PLOT_UP * 0.6)).child(div().w(px(24.)).max_w_full().h(px(figures::lines_bar_height(b.removed, scale, PLOT_UP * 0.6))).rounded_b(px(4.)).bg(t.red)))
                    .into_any_element()
            })
            .collect();
        let labels: Vec<AnyElement> = report
            .buckets
            .iter()
            .map(|b| div().flex_1().min_w_0().text_center().truncate().child(x_label(&b.start, report.bucket, count)).into_any_element())
            .collect();
        let labels_row = if count <= 14 {
            div().flex().font_family(mono_font(cx)).text_size(px(10.)).text_color(t.fa).children(labels)
        } else {
            let first = report.buckets.first().map(|b| figures::bucket_label(&b.start, report.bucket)).unwrap_or_default();
            let last = report.buckets.last().map(|b| figures::bucket_label(&b.start, report.bucket)).unwrap_or_default();
            div().flex().justify_between().font_family(mono_font(cx)).text_size(px(10.)).text_color(t.fa).child(first).child(last)
        };
        let legend = |color: Hsla, text: String| div().flex().items_center().gap(px(5.)).child(div().size(px(8.)).rounded(px(2.)).bg(color)).child(div().text_size(px(11.5)).text_color(t.tx2).child(text));
        let chart_card = card(cx)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(card_title(days)))
                    .child(div().flex_1())
                    .child(seg)
                    .child(range_select)
                    .child(project_select),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.))
                    .child(legend(t.add, format!("Added {}", figures::thousands(report.totals.added))))
                    .child(legend(t.red, format!("Removed {}", figures::thousands(report.totals.removed))))
                    .child(div().text_size(px(11.5)).text_color(t.fa).child("Bars above the line add, below remove \u{b7} hover for exact figures")),
            )
            .child(div().flex().flex_col().gap(px(4.)).child(div().flex().gap(px(6.)).children(columns)).child(labels_row))
            .child(div().text_size(px(11.)).text_color(t.fa).child("The history counts the lines of commits; work not yet committed shows in the live figures only."));

        // By role.
        let max = report.groups.iter().map(|g| g.added.max(g.removed)).max().unwrap_or(0).max(1);
        let mut position = 0;
        let role_rows: Vec<AnyElement> = report
            .groups
            .iter()
            .map(|g| {
                let slot = group_slot(&g.key, position);
                if g.key != "you" {
                    position += 1;
                }
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().w(px(76.)).truncate().text_size(px(12.)).text_color(t.tx2).child(g.label.clone()))
                    .child(div().flex_1().min_w_0().flex().child(bar(g.added as f32 / max as f32, t.chart[slot], 6., cx)))
                    .child(div().flex_none().w(px(112.)).flex().justify_end().font_family(mono_font(cx)).text_size(px(11.)).child(lines_span(g.added, g.removed, cx)))
                    .into_any_element()
            })
            .collect();
        let roles_card = card(cx)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(format!("By role \u{b7} {}", figures::range_label(days).to_lowercase().replace("last ", ""))))
            .child(div().flex().flex_col().gap(px(9.)).children(role_rows));

        // The live run.
        let run_ids: Option<Vec<String>> = self.usage.as_ref().map(|u| self.agents.iter().filter(|a| a.run.as_deref() == Some(u.run.id.as_str())).map(|a| a.id.clone()).collect());
        let live_card = self.lines.as_ref().map(|lines| {
            let rows = live_rows(lines, run_ids.as_deref());
            let max = rows.iter().map(|a| a.figure.added.max(a.figure.removed)).max().unwrap_or(0).max(1);
            let agent_rows: Vec<AnyElement> = rows
                .iter()
                .map(|a| {
                    let agent = self.agents.iter().find(|x| x.id == a.agent_id);
                    let name = agent.map(|x| x.name.clone()).unwrap_or_else(|| a.agent_id.clone());
                    let via = if a.figure.source == metal_protocol::LinesSource::Edits { "counted from its edits" } else { "from git" };
                    div()
                        .id(SharedString::from(format!("live-{}", a.agent_id)))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .tooltip({
                            let tip: SharedString = format!("{name}: {}, {via}", figures::files_label(a.figure.files)).into();
                            move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .children(agent.map(|x| glyph(Status::from(x.status), 12., cx)))
                        .child(div().flex_none().w(px(88.)).truncate().text_size(px(12.)).text_color(t.tx2).child(name))
                        .child(div().flex_1().min_w_0().flex().child(bar(a.figure.added as f32 / max as f32, t.chart[0], 6., cx)))
                        .child(div().flex_none().w(px(104.)).flex().justify_end().font_family(mono_font(cx)).text_size(px(11.)).child(lines_span_stale(a.figure.added, a.figure.removed, a.figure.stale, cx)))
                        .into_any_element()
                })
                .collect();
            let mut branches: Vec<AnyElement> = lines
                .branches
                .iter()
                .map(|b| div().flex().gap(px(5.)).child(div().text_color(t.tx2).child(short_branch(&b.branch).to_string())).child(lines_span_stale(b.figure.added, b.figure.removed, b.figure.stale, cx)).into_any_element())
                .collect();
            let folder = &lines.project_folder;
            branches.push(
                div()
                    .flex()
                    .gap(px(5.))
                    .child(div().text_color(t.tx2).child(format!("{} (you)", folder.branch.as_deref().unwrap_or("project folder"))))
                    .child(lines_span_stale(folder.figure.added, folder.figure.removed, folder.figure.stale, cx))
                    .into_any_element(),
            );
            let title = self.usage.as_ref().map(|u| format!("Live \u{b7} run #{}", u.run.number)).unwrap_or_else(|| "Live".into());
            card(cx)
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(title))
                .child(if agent_rows.is_empty() {
                    div().text_size(px(12.)).text_color(t.mu).child("No agent of this run has changed a line yet.").into_any_element()
                } else {
                    div().flex().flex_col().gap(px(9.)).children(agent_rows).into_any_element()
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(10.))
                        .gap_y(px(2.))
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(t.line)
                        .font_family(mono_font(cx))
                        .text_size(px(11.))
                        .text_color(t.mu)
                        .child(div().text_color(t.fa).child("Branches:"))
                        .children(branches),
                )
        });

        // Runs and the commits they produced.
        let run_rows: Vec<AnyElement> = report
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                // Two lines: the run and its figures, then when and what became of its commits.
                let when = r.started_at.as_deref().and_then(|s| time_label(s, now)).unwrap_or_default();
                let status = figures::run_status_text(r);
                let second = [when, status].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                div()
                    .id(("lines-run", i))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(7.))
                    .text_size(px(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(t.line))
                    .child(div().flex_none().w(px(58.)).child(tag(format!("run #{}", r.number), TagKind::Info, None, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.))
                            .child(div().min_w_0().truncate().text_color(t.tx).child(r.title.clone().unwrap_or_else(|| format!("Run #{}", r.number))))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(t.mu)
                                    .child(if report.scope == ReportScope::All { format!("{} \u{b7} {second}", r.project_name) } else { second }),
                            ),
                    )
                    .child(div().flex_none().flex().justify_end().font_family(mono_font(cx)).text_size(px(11.)).child(lines_span_stale(r.added, r.removed, r.stale, cx)))
                    .into_any_element()
            })
            .collect();
        let runs_card = card(cx)
            .flex()
            .flex_col()
            .child(div().pb(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Runs and the commits they produced"))
            .child(if run_rows.is_empty() {
                div().text_size(px(12.)).text_color(t.mu).child("No run made a commit in this range.").into_any_element()
            } else {
                div().flex().flex_col().children(run_rows).into_any_element()
            });

        let side = div().flex().flex_col().gap(px(14.)).flex_1().min_w(px(320.)).child(roles_card).children(live_card).child(runs_card);
        div()
            .flex()
            .gap(px(14.))
            .px(px(18.))
            .py(px(16.))
            .when(narrow, |d| d.flex_col())
            .child(div().flex().flex_col().flex_1().min_w_0().child(chart_card))
            .child(side)
            .into_any_element()
    }
}

/// Centres an element in the area.
fn centred(content: impl IntoElement) -> AnyElement {
    div().flex().flex_1().items_center().justify_center().p(px(24.)).child(content).into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use metal_protocol::{AgentLines, FolderLines, LinesFigure, LinesLive, LinesSource, ReportBucket, RunLines};

    use super::*;

    #[test]
    fn groups_keep_their_colours() {
        assert_eq!(group_slot("you", 2), 2);
        assert_eq!([0, 1, 2, 3].map(|i| group_slot("x", i)), [0, 1, 3, 4]);
        assert_eq!(group_slot("x", 9), 5);
    }

    #[test]
    fn bars_are_named_by_weekday_and_day() {
        assert_eq!(bar_tip("2026-12-01", ReportBucket::Day, 420, 130), "Tue 1: +420 \u{2212}130");
        assert_eq!(bar_tip("2026-11-30", ReportBucket::Week, 5, 1), "Week of 30 Nov: +5 \u{2212}1");
        assert_eq!(x_label("2026-12-01", ReportBucket::Day, 7), "Tue 1");
        assert_eq!(x_label("2026-12-01", ReportBucket::Day, 30), "1");
        assert_eq!(x_label("2026-12-01", ReportBucket::Month, 3), "Dec");
        assert_eq!(card_title(7), "Lines changed \u{b7} last 7 days");
    }

    #[test]
    fn agent_branches_lose_their_prefix() {
        assert_eq!(short_branch("metal/run-7/developer-2"), "developer-2");
        assert_eq!(short_branch("main"), "main");
        assert_eq!(short_branch("metal/odd"), "metal/odd");
    }

    fn row(id: &str, added: u64, removed: u64) -> AgentLines {
        AgentLines { agent_id: id.into(), branch: None, figure: LinesFigure { added, removed, files: 1, commits: 0, source: LinesSource::Edits, stale: false } }
    }

    #[test]
    fn the_live_card_lists_the_runs_agents_by_size() {
        let lines = LinesLive {
            as_of: "x".into(),
            run: RunLines { added: 0, removed: 0, files: 0, commits: 0, branches: 0, source: LinesSource::Git, stale: false },
            agents: vec![row("a1", 10, 0), row("a2", 214, 38), row("old", 900, 0)],
            branches: vec![],
            project_folder: FolderLines { branch: None, figure: LinesFigure::default() },
            user: LinesFigure::default(),
        };
        let ids = ["a1".to_string(), "a2".to_string()];
        let rows = live_rows(&lines, Some(&ids));
        assert_eq!(rows.iter().map(|r| r.agent_id.as_str()).collect::<Vec<_>>(), ["a2", "a1"]);
        assert_eq!(live_rows(&lines, None).len(), 3);
    }
}
