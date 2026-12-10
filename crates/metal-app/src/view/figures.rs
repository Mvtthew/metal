//! Every figure of round 3 as text, and the pure data behind the usage and lines charts, so no
//! screen formats a number itself (round3.md 1f, 2f). Nothing here draws.

use metal_protocol::{
    AgentUsage, BreakdownRow, LimitSeries, LinesFigure, LinesLive, LinesRun, MinuteTokens, ReportBucket, UsageLive, UsageReport, UsageTotals,
};

use crate::resume_time::{self, Date};

const MINUS: char = '\u{2212}';

// ---- tokens and cost ---------------------------------------------------------------------

/// `842`, `9.4k`, `412k`, `1.71M`, `48.2M`, `1.2B`.
pub fn tokens_short(n: u64) -> String {
    let f = n as f64;
    if n < 1000 {
        return n.to_string();
    }
    if n < 10_000 {
        let tenths = (f / 100.).round() as u64;
        // 9 950 rounds up to 10.0k, which reads better as 10k.
        return if tenths >= 100 { format!("{}k", tenths / 10) } else { format!("{}.{}k", tenths / 10, tenths % 10) };
    }
    let thousands = (f / 1000.).round() as u64;
    if thousands < 1000 {
        return format!("{thousands}k");
    }
    if n < 10_000_000 {
        let hundredths = (f / 10_000.).round() as u64;
        if hundredths < 1000 {
            return format!("{}.{:02}M", hundredths / 100, hundredths % 100);
        }
    }
    if n < 1_000_000_000 {
        let tenths = (f / 100_000.).round() as u64;
        if tenths < 10_000 {
            return format!("{}.{}M", tenths / 10, tenths % 10);
        }
    }
    let tenths = (f / 100_000_000.).round() as u64;
    format!("{}.{}B", tenths / 10, tenths % 10)
}

/// "Tokens in" of the design: uncached input plus cache reads and writes.
pub fn tokens_in(t: &UsageTotals) -> u64 {
    t.input + t.cache_read + t.cache_write
}

/// Every token of a figure: in plus out.
pub fn tokens_all(t: &UsageTotals) -> u64 {
    tokens_in(t) + t.output
}

/// `1,240` with a thousands separator.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `≈$0.84`, `≈$11.40`, `≈$412`, `≈$1,240`; `≈$<0.01` below a cent, `≈$0.00` for zero, a trailing
/// `+` when some tokens have no price, `≈$—` when nothing is priced.
pub fn cost_short(t: &UsageTotals) -> String {
    let Some(cost) = t.cost_usd else { return "\u{2248}$\u{2014}".into() };
    let plus = if t.unpriced_tokens > 0 { "+" } else { "" };
    let body = if cost <= 0.0 {
        "0.00".to_string()
    } else if cost < 0.01 {
        "<0.01".to_string()
    } else if cost < 99.995 {
        format!("{cost:.2}")
    } else {
        thousands(cost.round() as u64)
    };
    format!("\u{2248}${body}{plus}")
}

/// The tooltip of any money figure.
pub fn cost_tip(t: &UsageTotals) -> String {
    let base = "Estimate at per-token API prices; you pay a flat fee.";
    if t.unpriced_tokens > 0 {
        format!("{base} Includes no price for {} tokens. Add a row to prices.toml.", tokens_short(t.unpriced_tokens))
    } else if t.cost_usd.is_none() && tokens_all(t) > 0 {
        format!("{base} No model of these tokens has a price. Add a row to prices.toml.")
    } else {
        base.to_string()
    }
}

/// `61` for "61% cached": cache reads over tokens in.
pub fn percent_cached(t: &UsageTotals) -> u32 {
    let total = tokens_in(t);
    if total == 0 { 0 } else { (t.cache_read as f64 * 100. / total as f64).round() as u32 }
}

/// `8.1% of in`: output over tokens in, one decimal.
pub fn out_of_in(t: &UsageTotals) -> String {
    let total = tokens_in(t);
    if total == 0 { "0% of in".into() } else { format!("{:.1}% of in", t.output as f64 * 100. / total as f64) }
}

/// `118k out · 1.32M cached`: the sub-line of the Run tab's "Tokens in".
pub fn out_and_cached(t: &UsageTotals) -> String {
    format!("{} out \u{b7} {} cached", tokens_short(t.output), tokens_short(t.cache_read))
}

/// `262k in · 26k out`: the sub-line of the Agent tab's "Tokens".
pub fn in_and_out(t: &UsageTotals) -> String {
    format!("{} in \u{b7} {} out", tokens_short(tokens_in(t)), tokens_short(t.output))
}

/// `91k · ≈$0.84 est.`: what the Past aside says.
pub fn tokens_and_cost(t: &UsageTotals) -> String {
    format!("{} \u{b7} {} est.", tokens_short(tokens_all(t)), cost_short(t))
}

/// `Limit share` value: a whole percent, or `—` when the sidecar has none.
pub fn limit_share_text(agent: Option<&AgentUsage>) -> (String, Option<String>) {
    match agent.and_then(|a| a.limit_share.as_ref()) {
        Some(share) => (format!("{:.0}%", share.percent), Some(format!("{} {}", share.account, window_short(&share.window)))),
        None => ("\u{2014}".into(), None),
    }
}

/// The window of a limit as short words: `5-h`, `week`.
pub fn window_short(window: &str) -> &'static str {
    match window {
        "session" => "5-h",
        "weekly_all" | "weekly" => "week",
        _ => "limit",
    }
}

// ---- live usage -----------------------------------------------------------------------

/// The figure of one agent, when it has a recorded turn.
pub fn agent_usage<'a>(usage: Option<&'a UsageLive>, agent_id: &str) -> Option<&'a AgentUsage> {
    usage?.agents.iter().find(|a| a.agent_id == agent_id)
}

/// Puts a `usage.updated` value in place of the held one: the changed agents replace their
/// entries, the other agents (also those of earlier runs) stay, and every other key is the new one.
pub fn merge_usage(held: Option<UsageLive>, mut new: UsageLive) -> UsageLive {
    let Some(old) = held else { return new };
    let changed = std::mem::take(&mut new.agents);
    let mut agents: Vec<AgentUsage> = old.agents.into_iter().filter(|a| !changed.iter().any(|c| c.agent_id == a.agent_id)).collect();
    agents.extend(changed);
    new.agents = agents;
    new
}

/// True when `new` belongs to another run than the figures held: a new session started, so what is kept per run (the Timeline) starts again.
pub fn run_changed(held: Option<&UsageLive>, new: &UsageLive) -> bool {
    held.is_some_and(|old| old.run.id != new.run.id)
}

/// The workflow run's figure.
pub fn workflow_usage<'a>(usage: Option<&'a UsageLive>, run_id: &str) -> Option<&'a metal_protocol::WorkflowUsage> {
    usage?.workflows.iter().find(|w| w.run_id == run_id)
}

/// One bar of "Tokens per minute".
#[derive(Debug, Clone, PartialEq)]
pub struct MinuteBar {
    /// `21:52`.
    pub clock: String,
    pub tokens: u64,
}

/// The last `count` minutes of the run as bars: the minutes the sidecar sent, zeros for the gaps. The
/// window ends at the current minute while the last data is within the window, else at the last
/// data minute, so an idle run still shows its last stretch.
pub fn minute_bars(per_minute: &[MinuteTokens], now: i64, count: usize) -> Vec<MinuteBar> {
    let points: Vec<(i64, u64)> = per_minute.iter().filter_map(|m| resume_time::parse_iso(&m.minute).map(|t| (t.epoch.div_euclid(60), m.tokens))).collect();
    let offset = per_minute.iter().find_map(|m| resume_time::parse_iso(&m.minute)).map(|t| t.offset).unwrap_or(0);
    let Some(&(last, _)) = points.iter().max_by_key(|(minute, _)| *minute) else {
        return Vec::new();
    };
    let now_minute = now.div_euclid(60);
    let end = if now_minute - last < count as i64 { now_minute.max(last) } else { last };
    (0..count as i64)
        .map(|i| {
            let minute = end - (count as i64 - 1) + i;
            let local = (minute * 60 + offset as i64).rem_euclid(86_400);
            MinuteBar { clock: format!("{:02}:{:02}", local / 3600, local % 3600 / 60), tokens: points.iter().filter(|(m, _)| *m == minute).map(|(_, t)| *t).sum() }
        })
        .collect()
}

/// `142k now`: the last minute that has tokens.
pub fn minute_now(bars: &[MinuteBar]) -> Option<String> {
    bars.iter().rev().find(|b| b.tokens > 0).map(|b| format!("{} now", tokens_short(b.tokens)))
}

/// The height of a bar as a fraction of the plot: at least a sliver when it has tokens.
pub fn bar_height(tokens: u64, max: u64) -> f32 {
    if tokens == 0 || max == 0 { 0. } else { (tokens as f32 / max as f32).clamp(0.04, 1.) }
}

// ---- lines ----------------------------------------------------------------------------

fn lines_number(n: u64) -> String {
    if n >= 10_000 { thousands(n) } else { n.to_string() }
}

/// `+351 −50` (U+2212 for the minus), with a thousands separator from 10 000.
pub fn lines_label(added: u64, removed: u64) -> String {
    format!("+{} {MINUS}{}", lines_number(added), lines_number(removed))
}

/// `+351`.
pub fn added_label(added: u64) -> String {
    format!("+{}", lines_number(added))
}

/// `−50`.
pub fn removed_label(removed: u64) -> String {
    format!("{MINUS}{}", lines_number(removed))
}

/// `9 files`, `1 file`, `2000+ files` when the sidecar capped the count.
pub fn files_label(files: u64) -> String {
    match files {
        1 => "1 file".into(),
        n if n >= 2000 => "2000+ files".into(),
        n => format!("{n} files"),
    }
}

/// `9 files · 2 branches`; `no changes yet` when the run changed nothing.
pub fn run_lines_sub(added: u64, removed: u64, files: u64, branches: u64) -> String {
    if added == 0 && removed == 0 && files == 0 {
        return "no changes yet".into();
    }
    let branches = if branches == 1 { "1 branch".to_string() } else { format!("{branches} branches") };
    format!("{} \u{b7} {branches}", files_label(files))
}

/// What the sidebar's Code item says.
#[derive(Debug, Clone, PartialEq)]
pub enum CodeBadge {
    /// The run's lines, drawn green and red; `stale` puts a "~" in front (see [`STALE_MARK`]).
    Lines { added: u64, removed: u64, stale: bool },
    /// Worktrees with work waiting to merge.
    ToMerge(usize),
    /// Files of the project folder with uncommitted changes, while no agent changed lines.
    Changed(u32),
    /// The working tree is clean.
    Clean,
}

/// The run's lines if it changed any, else the worktrees waiting to merge, else the files of the
/// project folder with uncommitted changes, else "clean".
pub fn code_badge(lines: Option<&LinesLive>, to_merge: usize, changed: u32) -> CodeBadge {
    match lines {
        Some(l) if l.run.added + l.run.removed > 0 => CodeBadge::Lines { added: l.run.added, removed: l.run.removed, stale: l.run.stale },
        _ if to_merge > 0 => CodeBadge::ToMerge(to_merge),
        _ if changed > 0 => CodeBadge::Changed(changed),
        _ => CodeBadge::Clean,
    }
}

/// Put in front of a lines figure that may be off: the last one that could be measured, or an estimate.
pub const STALE_MARK: &str = "~";

/// `text` with the stale mark in front when `stale`: `~+214 \u{2212}38`.
pub fn stale_text(text: String, stale: bool) -> String {
    if stale { format!("{STALE_MARK}{text}") } else { text }
}

/// The sub line of a lines figure; a stale one says so.
pub fn stale_sub(sub: String, stale: bool) -> String {
    if stale { format!("{sub} \u{b7} stale") } else { sub }
}

/// The sub line of the user's own lines (the "You" figure of the run panel): `5 commits · last 30 days`.
pub fn user_lines_sub(user: &LinesFigure) -> String {
    let commits = if user.commits == 1 { "1 commit".to_string() } else { format!("{} commits", user.commits) };
    format!("{commits} \u{b7} last 30 days")
}

/// The words of a [`CodeBadge`] that is not drawn as lines: "2 to merge", "3 changed", "clean".
pub fn code_badge_text(badge: &CodeBadge) -> Option<String> {
    match badge {
        CodeBadge::Lines { .. } => None,
        CodeBadge::ToMerge(n) => Some(format!("{n} to merge")),
        CodeBadge::Changed(n) => Some(format!("{n} changed")),
        CodeBadge::Clean => Some("clean".into()),
    }
}

/// The lines figure of an agent: its own entry, else none.
pub fn agent_lines<'a>(lines: Option<&'a LinesLive>, agent_id: &str) -> Option<&'a LinesFigure> {
    lines?.agents.iter().find(|a| a.agent_id == agent_id).map(|a| &a.figure)
}

/// The Worktrees column: `4 files · +214 −38 · 5 commits`; commits only when there are some.
pub fn worktree_changes(files: u32, added: u32, removed: u32, ahead: u32) -> String {
    let commits = match ahead {
        0 => String::new(),
        1 => " \u{b7} 1 commit".into(),
        n => format!(" \u{b7} {n} commits"),
    };
    if files == 0 && added == 0 && removed == 0 {
        return if ahead == 0 { "\u{2014}".into() } else { commits.trim_start_matches(" \u{b7} ").to_string() };
    }
    format!("{} \u{b7} {}{commits}", files_label(files as u64), lines_label(added as u64, removed as u64))
}

/// The status text of a run in the report: `4 commits`, `6 commits · merged`,
/// `2 commits · not merged`, `3 of 6 merged`.
pub fn run_status_text(run: &LinesRun) -> String {
    let commits = if run.commits == 1 { "1 commit".to_string() } else { format!("{} commits", run.commits) };
    match run.merged {
        Some(m) if run.commits > 0 && m == run.commits => format!("{commits} \u{b7} merged"),
        Some(0) if run.commits > 0 => format!("{commits} \u{b7} not merged"),
        Some(m) if run.commits > 0 => format!("{m} of {} merged", run.commits),
        _ => commits,
    }
}

/// The bar scale of the diverging chart: the largest added or removed value of any bucket, at least 1.
pub fn lines_scale(buckets: &[metal_protocol::LinesBucket]) -> u64 {
    buckets.iter().map(|b| b.added.max(b.removed)).max().unwrap_or(0).max(1)
}

/// The height of a bar in pt: proportional, at least 2 pt when the value is above zero.
pub fn lines_bar_height(value: u64, scale: u64, plot: f32) -> f32 {
    if value == 0 { 0. } else { (value as f32 / scale.max(1) as f32 * plot).max(2.) }
}

// ---- dates and ranges -----------------------------------------------------------------

/// The ranges the Usage select offers, in days.
pub const RANGES: [u32; 5] = [7, 14, 30, 90, 365];

/// `Last 14 days`.
pub fn range_label(days: u32) -> String {
    if days == 365 { "Last year".into() } else { format!("Last {days} days") }
}

/// The inclusive `from` and `to` dates of "the last N days" ending today.
pub fn range_dates(today: Date, days: u32) -> (String, String) {
    (resume_time::date_string(resume_time::add_days(today, 1 - days as i64)), resume_time::date_string(today))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The x label of a bucket: the day of the month for days, `24 Nov` for weeks, `Nov` for months.
pub fn bucket_label(start: &str, bucket: ReportBucket) -> String {
    let Some(date) = resume_time::parse_date(start) else { return start.to_string() };
    match bucket {
        ReportBucket::Day => date.2.to_string(),
        ReportBucket::Week => format!("{} {}", date.2, MONTHS[(date.1 - 1) as usize]),
        ReportBucket::Month => MONTHS[(date.1 - 1) as usize].to_string(),
    }
}

/// The long name of a bucket for a tooltip: `Tue 1 Dec`, `Week of 30 Nov`, `Dec 2026`.
pub fn bucket_name(start: &str, bucket: ReportBucket) -> String {
    let Some(date) = resume_time::parse_date(start) else { return start.to_string() };
    let month = MONTHS[(date.1 - 1) as usize];
    match bucket {
        ReportBucket::Day => format!("{} {} {month}", resume_time::date_weekday(date), date.2),
        ReportBucket::Week => format!("Week of {} {month}", date.2),
        ReportBucket::Month => format!("{month} {}", date.0),
    }
}

/// The first day of the bucket that holds `date`: itself, the Monday of its week, or the 1st.
pub fn bucket_start(date: Date, bucket: ReportBucket) -> Date {
    match bucket {
        ReportBucket::Day => date,
        ReportBucket::Week => {
            let back = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().position(|d| *d == resume_time::date_weekday(date)).unwrap_or(0) as i64;
            resume_time::add_days(date, -back)
        }
        ReportBucket::Month => (date.0, date.1, 1),
    }
}

/// Every bucket start from `from` to `to`, so a chart has a column for a day with no use.
pub fn bucket_starts(from: &str, to: &str, bucket: ReportBucket) -> Vec<String> {
    let (Some(from), Some(to)) = (resume_time::parse_date(from), resume_time::parse_date(to)) else { return Vec::new() };
    let mut out = Vec::new();
    let mut at = bucket_start(from, bucket);
    while resume_time::days_between(at, to) >= 0 && out.len() < 400 {
        out.push(resume_time::date_string(at));
        at = match bucket {
            ReportBucket::Day => resume_time::add_days(at, 1),
            ReportBucket::Week => resume_time::add_days(at, 7),
            ReportBucket::Month => {
                if at.1 == 12 { (at.0 + 1, 1, 1) } else { (at.0, at.1 + 1, 1) }
            }
        };
    }
    out
}

// ---- the usage report as chart data -----------------------------------------------------

/// One stacked column set: a label per bucket and one value series per stack key.
#[derive(Debug, Clone, PartialEq)]
pub struct StackData {
    pub starts: Vec<String>,
    /// Key and its tokens per bucket, in the order the keys first appear, largest first; more than
    /// `keep` keys fold the smallest into "Other".
    pub keys: Vec<(String, Vec<f32>)>,
}

/// Builds the stacked columns from the report's series.
pub fn stack_data(report: &UsageReport, keep: usize) -> StackData {
    let starts = bucket_starts(&report.from, &report.to, report.bucket);
    let mut keys: Vec<(String, Vec<f32>)> = Vec::new();
    for point in &report.series {
        let Some(ix) = starts.iter().position(|s| *s == point.start) else { continue };
        let entry = match keys.iter().position(|(k, _)| *k == point.key) {
            Some(i) => i,
            None => {
                keys.push((point.key.clone(), vec![0.; starts.len()]));
                keys.len() - 1
            }
        };
        keys[entry].1[ix] += tokens_all(&point.totals) as f32;
    }
    keys.sort_by(|a, b| b.1.iter().sum::<f32>().total_cmp(&a.1.iter().sum::<f32>()).then_with(|| a.0.cmp(&b.0)));
    if keys.len() > keep {
        let rest = keys.split_off(keep - 1);
        let mut other = vec![0.; starts.len()];
        for (_, values) in rest {
            for (i, v) in values.into_iter().enumerate() {
                other[i] += v;
            }
        }
        keys.push(("Other".into(), other));
    }
    StackData { starts, keys }
}

/// The keys of an account list in a fixed order: the report's own order, so colours stay with names.
pub fn key_slot(accounts: &[String], key: &str) -> usize {
    accounts.iter().position(|a| a == key).unwrap_or(0)
}

/// The rows of the breakdown card: the first `keep` groups, and the rest folded into one "Other".
pub fn fold_other(rows: &[BreakdownRow], keep: usize) -> Vec<BreakdownRow> {
    if rows.len() <= keep {
        return rows.to_vec();
    }
    let mut shown: Vec<BreakdownRow> = rows[..keep].to_vec();
    let mut other = UsageTotals { cost_usd: Some(0.), ..Default::default() };
    let mut priced_any = false;
    for row in &rows[keep..] {
        let t = &row.totals;
        other.input += t.input;
        other.output += t.output;
        other.cache_read += t.cache_read;
        other.cache_write += t.cache_write;
        other.unpriced_tokens += t.unpriced_tokens;
        other.turns += t.turns;
        if let Some(cost) = t.cost_usd {
            other.cost_usd = Some(other.cost_usd.unwrap_or(0.) + cost);
            priced_any = true;
        }
    }
    if !priced_any {
        other.cost_usd = None;
    }
    shown.push(BreakdownRow { key: "other".into(), label: "Other".into(), totals: other });
    shown
}

/// `work ×2 · personal ×1`: the pauses of the range by account, most first.
pub fn pause_summary(report: &UsageReport) -> String {
    let mut counts: Vec<(String, u32)> = Vec::new();
    for pause in &report.pauses {
        match counts.iter_mut().find(|(a, _)| *a == pause.account) {
            Some((_, n)) => *n += 1,
            None => counts.push((pause.account.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if counts.is_empty() { "no pauses".into() } else { counts.iter().map(|(a, n)| format!("{a} \u{d7}{n}")).collect::<Vec<_>>().join(" \u{b7} ") }
}

/// Limit series on one even grid of `samples` points: linear between a series' points, held at
/// its ends, so every series shares the labels and the pause band of the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitGrid {
    /// First and last time of the grid, epoch seconds.
    pub start: i64,
    pub end: i64,
    /// The UTC offset of the sidecar's times, for labels.
    pub offset: i32,
    /// One row of values per input series (zeros for a series with no points).
    pub values: Vec<Vec<f32>>,
}

pub fn limit_grid(series: &[LimitSeries], samples: usize) -> Option<LimitGrid> {
    let samples = samples.max(2);
    let parsed: Vec<Vec<(i64, f64)>> = series.iter().map(|s| s.points.iter().filter_map(|p| resume_time::parse_iso(&p.time).map(|t| (t.epoch, p.percent))).collect()).collect();
    let start = parsed.iter().filter_map(|p| p.first()).map(|p| p.0).min()?;
    let end = parsed.iter().filter_map(|p| p.last()).map(|p| p.0).max()?;
    let offset = series.iter().flat_map(|s| s.points.first()).find_map(|p| resume_time::parse_iso(&p.time)).map(|t| t.offset).unwrap_or(0);
    let values = parsed.iter().map(|p| if p.is_empty() { vec![0.; samples] } else { resample(p, start, end, samples) }).collect();
    Some(LimitGrid { start, end, offset, values })
}

/// The label of sample `i` of `n`: `14:20`, or `Tue 14:20` for a window of days.
pub fn grid_label(grid: &LimitGrid, i: usize, n: usize, days: bool) -> String {
    let at = grid.start + (grid.end - grid.start) * i as i64 / (n as i64 - 1).max(1);
    let local = at + grid.offset as i64;
    let secs = local.rem_euclid(86_400);
    let clock = format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60);
    if days {
        let date = resume_time::local_date(at, grid.offset);
        format!("{} {clock}", resume_time::date_weekday(date))
    } else {
        clock
    }
}

/// Samples `points` (sorted by time) at `n` times from `start` to `end`.
pub fn resample(points: &[(i64, f64)], start: i64, end: i64, n: usize) -> Vec<f32> {
    let n = n.max(2);
    (0..n)
        .map(|i| {
            let at = start + (end - start) * i as i64 / (n as i64 - 1);
            let after = points.iter().position(|(t, _)| *t >= at);
            let value = match after {
                None => points.last().map(|p| p.1).unwrap_or(0.),
                Some(0) => points[0].1,
                Some(j) => {
                    let (t0, v0) = points[j - 1];
                    let (t1, v1) = points[j];
                    if t1 == t0 { v1 } else { v0 + (v1 - v0) * (at - t0) as f64 / (t1 - t0) as f64 }
                }
            };
            value as f32
        })
        .collect()
}

/// The index range of a grid of `n` samples between `start` and `end` that a pause from `from` to
/// `to` (None: still open) covers, or `None` when it does not overlap.
pub fn band_range(start: i64, end: i64, n: usize, from: i64, to: Option<i64>) -> Option<std::ops::Range<usize>> {
    let to = to.unwrap_or(end);
    if to < start || from > end || end <= start {
        return None;
    }
    let ix = |t: i64| (((t.clamp(start, end) - start) as f64 / (end - start) as f64) * (n as f64 - 1.)).round() as usize;
    let (a, b) = (ix(from), ix(to));
    Some(a..(b + 1).max(a + 1))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use metal_protocol::{LimitPoint, LimitShare, LinesBucket, LimitPause, ReportScope, UsageSeriesPoint};

    use super::*;

    fn totals(input: u64, output: u64, cache_read: u64, cache_write: u64, cost: Option<f64>, unpriced: u64) -> UsageTotals {
        UsageTotals { input, output, cache_read, cache_write, cost_usd: cost, unpriced_tokens: unpriced, turns: 1 }
    }

    #[test]
    fn tokens_follow_the_table() {
        for (n, text) in [
            (0, "0"),
            (842, "842"),
            (999, "999"),
            (1000, "1.0k"),
            (9_400, "9.4k"),
            (9_949, "9.9k"),
            (9_950, "10k"),
            (10_000, "10k"),
            (412_000, "412k"),
            (412_400, "412k"),
            (999_499, "999k"),
            (999_500, "1.00M"),
            (1_710_000, "1.71M"),
            (9_994_999, "9.99M"),
            (9_995_000, "10.0M"),
            (48_200_000, "48.2M"),
            (999_949_999, "999.9M"),
            (999_950_000, "1.0B"),
            (1_200_000_000, "1.2B"),
        ] {
            assert_eq!(tokens_short(n), text, "{n}");
        }
    }

    #[test]
    fn tokens_in_and_all_use_the_four_kinds() {
        let t = totals(100, 20, 300, 40, None, 0);
        assert_eq!((tokens_in(&t), tokens_all(&t)), (440, 460));
        assert_eq!(percent_cached(&t), 68);
        assert_eq!(percent_cached(&UsageTotals::default()), 0);
        assert_eq!(out_of_in(&t), "4.5% of in");
        assert_eq!(out_of_in(&UsageTotals::default()), "0% of in");
        assert_eq!(in_and_out(&totals(1000, 26_000, 200_000, 61_000, None, 0)), "262k in \u{b7} 26k out");
        assert_eq!(out_and_cached(&totals(0, 118_000, 1_320_000, 0, None, 0)), "118k out \u{b7} 1.32M cached");
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(12_400), "12,400");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn cost_follows_the_table() {
        let cost = |c: Option<f64>, unpriced: u64| cost_short(&totals(1, 1, 0, 0, c, unpriced));
        assert_eq!(cost(Some(0.84), 0), "\u{2248}$0.84");
        assert_eq!(cost(Some(11.4), 0), "\u{2248}$11.40");
        assert_eq!(cost(Some(412.2), 0), "\u{2248}$412");
        assert_eq!(cost(Some(1240.4), 0), "\u{2248}$1,240");
        assert_eq!(cost(Some(99.996), 0), "\u{2248}$100");
        assert_eq!(cost(Some(0.004), 0), "\u{2248}$<0.01");
        assert_eq!(cost(Some(0.0), 0), "\u{2248}$0.00");
        assert_eq!(cost(Some(11.4), 5000), "\u{2248}$11.40+");
        assert_eq!(cost(None, 5000), "\u{2248}$\u{2014}");
        assert_eq!(cost_short(&UsageTotals { cost_usd: Some(0.), ..Default::default() }), "\u{2248}$0.00");
    }

    #[test]
    fn the_cost_tooltip_names_unpriced_tokens() {
        let plain = cost_tip(&totals(1, 1, 0, 0, Some(1.), 0));
        assert_eq!(plain, "Estimate at per-token API prices; you pay a flat fee.");
        assert!(cost_tip(&totals(1, 1, 0, 0, Some(1.), 840_000)).contains("no price for 840k tokens"));
        assert!(cost_tip(&totals(1, 1, 0, 0, None, 0)).contains("No model"));
        assert_eq!(cost_tip(&UsageTotals::default()), plain);
    }

    #[test]
    fn tokens_and_cost_for_the_past_aside() {
        assert_eq!(tokens_and_cost(&totals(40_000, 3000, 45_000, 3000, Some(0.84), 0)), "91k \u{b7} \u{2248}$0.84 est.");
    }

    #[test]
    fn limit_share_reads_the_estimate_or_a_dash() {
        let agent = AgentUsage {
            agent_id: "a1".into(),
            totals: UsageTotals::default(),
            live: false,
            limit_share: Some(LimitShare { account: "personal".into(), window: "session".into(), percent: 9. }),
        };
        assert_eq!(limit_share_text(Some(&agent)), ("9%".to_string(), Some("personal 5-h".to_string())));
        assert_eq!(limit_share_text(None), ("\u{2014}".to_string(), None));
        let none = AgentUsage { limit_share: None, ..agent };
        assert_eq!(limit_share_text(Some(&none)).0, "\u{2014}");
    }

    fn agent_entry(id: &str, tokens: u64) -> AgentUsage {
        AgentUsage { agent_id: id.into(), totals: totals(tokens, 0, 0, 0, None, 0), live: false, limit_share: None }
    }

    fn live(agents: Vec<AgentUsage>, run_tokens: u64) -> UsageLive {
        UsageLive {
            as_of: "2026-12-07T22:06:40.000+01:00".into(),
            run: metal_protocol::RunUsage { id: "run-7".into(), number: 7, started_at: None, totals: totals(run_tokens, 0, 0, 0, None, 0) },
            agents,
            by_role: vec![],
            by_model: vec![],
            by_account: vec![],
            workflows: vec![],
            per_minute: vec![],
        }
    }

    #[test]
    fn a_usage_event_of_another_run_is_a_new_session() {
        let held = live(vec![], 0);
        let mut next = live(vec![], 0);
        assert!(!run_changed(Some(&held), &next));
        assert!(!run_changed(None, &next)); // nothing held yet: the first figures of the project
        next.run.id = "run-8".into();
        assert!(run_changed(Some(&held), &next));
    }

    #[test]
    fn an_event_replaces_the_changed_agents_and_keeps_the_rest() {
        let held = live(vec![agent_entry("a3.1", 5), agent_entry("a7.1", 10), agent_entry("a7.2", 20)], 30);
        let event = live(vec![agent_entry("a7.2", 25), agent_entry("a7.3", 4)], 39);
        let merged = merge_usage(Some(held), event);
        let ids: Vec<(&str, u64)> = merged.agents.iter().map(|a| (a.agent_id.as_str(), a.totals.input)).collect();
        assert_eq!(ids, [("a3.1", 5), ("a7.1", 10), ("a7.2", 25), ("a7.3", 4)]);
        assert_eq!(merged.run.totals.input, 39);
        // Nothing held yet: the event is taken as it is.
        assert_eq!(merge_usage(None, live(vec![agent_entry("a7.1", 1)], 1)).agents.len(), 1);
        assert_eq!(agent_usage(Some(&merged), "a7.3").map(|a| a.totals.input), Some(4));
        assert!(agent_usage(None, "a7.3").is_none());
    }

    fn minute(clock: &str, tokens: u64) -> MinuteTokens {
        MinuteTokens { minute: format!("2026-12-07T{clock}:00.000+01:00"), tokens }
    }

    #[test]
    fn minute_bars_pad_gaps_and_end_at_now() {
        // 2026-12-07T21:57:30+01:00
        let now = resume_time::parse_iso("2026-12-07T21:57:30.000+01:00").unwrap().epoch;
        let bars = minute_bars(&[minute("21:52", 12_000), minute("21:55", 31_000), minute("21:56", 142_000)], now, 16);
        assert_eq!(bars.len(), 16);
        assert_eq!(bars[15].clock, "21:57");
        assert_eq!(bars[14], MinuteBar { clock: "21:56".into(), tokens: 142_000 });
        assert_eq!(bars[10].tokens, 12_000);
        assert_eq!(bars[10].clock, "21:52");
        assert_eq!(bars[0].clock, "21:42");
        assert_eq!(bars[15].tokens, 0);
        assert_eq!(minute_now(&bars).as_deref(), Some("142k now"));
        // An idle run ends at its last minute.
        let later = now + 3 * 3600;
        let idle = minute_bars(&[minute("21:56", 7000)], later, 16);
        assert_eq!(idle[15].clock, "21:56");
        assert_eq!(idle[15].tokens, 7000);
        // No data, no bars.
        assert!(minute_bars(&[], now, 16).is_empty());
        assert_eq!(minute_now(&minute_bars(&[], now, 16)), None);
    }

    #[test]
    fn bar_heights_keep_a_sliver() {
        assert_eq!(bar_height(0, 100), 0.);
        assert_eq!(bar_height(100, 100), 1.);
        assert_eq!(bar_height(1, 1000), 0.04);
        assert_eq!(bar_height(50, 0), 0.);
    }

    #[test]
    fn lines_labels_use_the_real_minus_and_a_separator() {
        assert_eq!(lines_label(351, 50), "+351 \u{2212}50");
        assert_eq!(lines_label(0, 0), "+0 \u{2212}0");
        assert_eq!(lines_label(12_400, 9_999), "+12,400 \u{2212}9999");
        assert_eq!(added_label(214), "+214");
        assert_eq!(removed_label(38), "\u{2212}38");
        assert_eq!(files_label(1), "1 file");
        assert_eq!(files_label(9), "9 files");
        assert_eq!(files_label(2000), "2000+ files");
    }

    #[test]
    fn the_run_lines_sub_line() {
        assert_eq!(run_lines_sub(351, 50, 9, 2), "9 files \u{b7} 2 branches");
        assert_eq!(run_lines_sub(10, 0, 1, 1), "1 file \u{b7} 1 branch");
        assert_eq!(run_lines_sub(0, 0, 0, 0), "no changes yet");
    }

    fn folder_figure(added: u64) -> LinesFigure {
        LinesFigure { added, ..Default::default() }
    }

    fn lines_live(added: u64, removed: u64) -> LinesLive {
        LinesLive {
            as_of: "x".into(),
            run: metal_protocol::RunLines { added, removed, files: 0, commits: 0, branches: 0, source: metal_protocol::LinesSource::Git, stale: false },
            agents: vec![],
            branches: vec![],
            project_folder: metal_protocol::FolderLines { branch: None, figure: folder_figure(0) },
            user: LinesFigure::default(),
        }
    }

    #[test]
    fn the_code_badge_has_four_states() {
        assert_eq!(code_badge(Some(&lines_live(351, 50)), 2, 5), CodeBadge::Lines { added: 351, removed: 50, stale: false });
        assert_eq!(code_badge(Some(&lines_live(0, 4)), 0, 0), CodeBadge::Lines { added: 0, removed: 4, stale: false });
        assert_eq!(code_badge(Some(&lines_live(0, 0)), 2, 3), CodeBadge::ToMerge(2));
        assert_eq!(code_badge(None, 1, 0), CodeBadge::ToMerge(1));
        // No agent lines, nothing to merge, but the folder has uncommitted changes: say how many files.
        assert_eq!(code_badge(Some(&lines_live(0, 0)), 0, 3), CodeBadge::Changed(3));
        assert_eq!(code_badge(None, 0, 1), CodeBadge::Changed(1));
        assert_eq!(code_badge_text(&CodeBadge::Changed(3)).as_deref(), Some("3 changed"));
        assert_eq!(code_badge(Some(&lines_live(0, 0)), 0, 0), CodeBadge::Clean);
        assert_eq!(code_badge(None, 0, 0), CodeBadge::Clean);
    }

    #[test]
    fn a_stale_run_gets_a_stale_badge_and_sub_line() {
        let mut live = lines_live(351, 50);
        live.run.stale = true;
        assert_eq!(code_badge(Some(&live), 2, 5), CodeBadge::Lines { added: 351, removed: 50, stale: true });
        // The user's own lines never make the badge: with only those, the badge is what the worktrees and the folder say.
        live.run = metal_protocol::RunLines { added: 0, removed: 0, files: 0, commits: 0, branches: 0, source: metal_protocol::LinesSource::Git, stale: true };
        live.user = LinesFigure { added: 212, removed: 40, commits: 5, ..Default::default() };
        assert_eq!(code_badge(Some(&live), 0, 0), CodeBadge::Clean);
        assert_eq!(code_badge(Some(&live), 2, 0), CodeBadge::ToMerge(2));
        assert_eq!(stale_sub("9 files \u{b7} 2 branches".into(), true), "9 files \u{b7} 2 branches \u{b7} stale");
        assert_eq!(stale_sub("9 files \u{b7} 2 branches".into(), false), "9 files \u{b7} 2 branches");
        assert_eq!(stale_text("+214 \u{2212}38".into(), true), "~+214 \u{2212}38");
        assert_eq!(stale_text("+214 \u{2212}38".into(), false), "+214 \u{2212}38");
        assert_eq!(user_lines_sub(&live.user), "5 commits \u{b7} last 30 days");
        assert_eq!(user_lines_sub(&LinesFigure { commits: 1, ..Default::default() }), "1 commit \u{b7} last 30 days");
    }

    #[test]
    fn worktree_cells() {
        assert_eq!(worktree_changes(4, 214, 38, 5), "4 files \u{b7} +214 \u{2212}38 \u{b7} 5 commits");
        assert_eq!(worktree_changes(1, 40, 0, 1), "1 file \u{b7} +40 \u{2212}0 \u{b7} 1 commit");
        assert_eq!(worktree_changes(3, 96, 12, 0), "3 files \u{b7} +96 \u{2212}12");
        assert_eq!(worktree_changes(0, 0, 0, 2), "2 commits");
        assert_eq!(worktree_changes(0, 0, 0, 0), "\u{2014}");
    }

    fn run(commits: u64, merged: Option<u64>) -> LinesRun {
        LinesRun { project: "p".into(), project_name: "p".into(), run_id: "run-1".into(), number: 1, title: None, started_at: None, commits, added: 0, removed: 0, merged, stale: false }
    }

    #[test]
    fn run_status_text_follows_merged() {
        assert_eq!(run_status_text(&run(4, None)), "4 commits");
        assert_eq!(run_status_text(&run(6, Some(6))), "6 commits \u{b7} merged");
        assert_eq!(run_status_text(&run(2, Some(0))), "2 commits \u{b7} not merged");
        assert_eq!(run_status_text(&run(6, Some(3))), "3 of 6 merged");
        assert_eq!(run_status_text(&run(1, None)), "1 commit");
        assert_eq!(run_status_text(&run(0, Some(0))), "0 commits");
    }

    fn bucket(added: u64, removed: u64) -> LinesBucket {
        LinesBucket { start: "2026-12-01".into(), added, removed, commits: 0 }
    }

    #[test]
    fn the_lines_scale_survives_zero_and_one_huge_day() {
        assert_eq!(lines_scale(&[]), 1);
        assert_eq!(lines_scale(&[bucket(0, 0), bucket(0, 0)]), 1);
        assert_eq!(lines_scale(&[bucket(420, 130), bucket(10, 900)]), 900);
        assert_eq!(lines_bar_height(0, 900, 90.), 0.);
        assert_eq!(lines_bar_height(900, 900, 90.), 90.);
        assert_eq!(lines_bar_height(1, 100_000, 90.), 2.);
        assert_eq!(lines_bar_height(5, 0, 90.), 90. * 5.);
    }

    #[test]
    fn ranges_end_today_and_name_themselves() {
        let today = (2026, 12, 7);
        assert_eq!(range_dates(today, 14), ("2026-11-24".to_string(), "2026-12-07".to_string()));
        assert_eq!(range_dates(today, 7), ("2026-12-01".to_string(), "2026-12-07".to_string()));
        assert_eq!(range_dates((2026, 3, 1), 2), ("2026-02-28".to_string(), "2026-03-01".to_string()));
        assert_eq!(range_label(14), "Last 14 days");
        assert_eq!(range_label(365), "Last year");
    }

    #[test]
    fn buckets_start_on_mondays_and_the_first() {
        // 2026-12-07 is a Monday, 2026-12-09 a Wednesday.
        assert_eq!(bucket_start((2026, 12, 9), ReportBucket::Week), (2026, 12, 7));
        assert_eq!(bucket_start((2026, 12, 7), ReportBucket::Week), (2026, 12, 7));
        assert_eq!(bucket_start((2026, 12, 6), ReportBucket::Week), (2026, 11, 30));
        assert_eq!(bucket_start((2026, 12, 9), ReportBucket::Month), (2026, 12, 1));
        let days = bucket_starts("2026-11-24", "2026-12-07", ReportBucket::Day);
        assert_eq!((days.len(), days[0].as_str(), days[13].as_str()), (14, "2026-11-24", "2026-12-07"));
        let weeks = bucket_starts("2026-11-24", "2026-12-07", ReportBucket::Week);
        assert_eq!(weeks, ["2026-11-23", "2026-11-30", "2026-12-07"]);
        let months = bucket_starts("2026-10-15", "2027-01-02", ReportBucket::Month);
        assert_eq!(months, ["2026-10-01", "2026-11-01", "2026-12-01", "2027-01-01"]);
        assert!(bucket_starts("bad", "2026-12-07", ReportBucket::Day).is_empty());
    }

    #[test]
    fn bucket_labels() {
        assert_eq!(bucket_label("2026-11-24", ReportBucket::Day), "24");
        assert_eq!(bucket_label("2026-11-24", ReportBucket::Week), "24 Nov");
        assert_eq!(bucket_label("2026-12-01", ReportBucket::Month), "Dec");
        assert_eq!(bucket_name("2026-12-01", ReportBucket::Day), "Tue 1 Dec");
        assert_eq!(bucket_name("2026-11-30", ReportBucket::Week), "Week of 30 Nov");
        assert_eq!(bucket_name("2026-12-01", ReportBucket::Month), "Dec 2026");
        assert_eq!(bucket_label("junk", ReportBucket::Day), "junk");
    }

    fn point(start: &str, key: &str, tokens: u64) -> UsageSeriesPoint {
        UsageSeriesPoint { start: start.into(), key: key.into(), totals: totals(tokens, 0, 0, 0, None, 0) }
    }

    fn report(series: Vec<UsageSeriesPoint>, pauses: Vec<LimitPause>) -> UsageReport {
        UsageReport {
            from: "2026-12-05".into(),
            to: "2026-12-07".into(),
            bucket: ReportBucket::Day,
            scope: ReportScope::Project,
            account: None,
            totals: UsageTotals::default(),
            series,
            limit_series: vec![],
            breakdown: vec![],
            largest_runs: vec![],
            largest_agents: vec![],
            pause_count: pauses.len() as u32,
            pauses,
            projects: vec![],
            accounts: vec![],
        }
    }

    #[test]
    fn the_stack_has_a_column_per_day_and_folds_the_smallest_keys() {
        let r = report(vec![point("2026-12-05", "personal", 100), point("2026-12-07", "personal", 50), point("2026-12-07", "work", 400)], vec![]);
        let data = stack_data(&r, 6);
        assert_eq!(data.starts, ["2026-12-05", "2026-12-06", "2026-12-07"]);
        assert_eq!(data.keys[0], ("work".to_string(), vec![0., 0., 400.]));
        assert_eq!(data.keys[1], ("personal".to_string(), vec![100., 0., 50.]));
        let many = report((0..8).map(|i| point("2026-12-06", &format!("k{i}"), 10 + i as u64)).collect(), vec![]);
        let folded = stack_data(&many, 6);
        assert_eq!(folded.keys.len(), 6);
        assert_eq!(folded.keys[5].0, "Other");
        // k7..k0 are 17..10; the first five are kept, the last three (12 + 11 + 10) are folded.
        assert_eq!(folded.keys[5].1, vec![0., 33., 0.]);
        // A point outside the range is left out.
        assert_eq!(stack_data(&report(vec![point("2026-11-01", "a", 5)], vec![]), 6).keys.len(), 0);
    }

    fn row(label: &str, tokens: u64, cost: Option<f64>) -> BreakdownRow {
        BreakdownRow { key: label.to_lowercase(), label: label.into(), totals: totals(tokens, 0, 0, 0, cost, 0) }
    }

    #[test]
    fn the_breakdown_folds_after_the_sixth_group() {
        let rows: Vec<BreakdownRow> = (0..8).map(|i| row(&format!("R{i}"), 100 - i, Some(1.5))).collect();
        let shown = fold_other(&rows, 6);
        assert_eq!(shown.len(), 7);
        assert_eq!(shown[6].label, "Other");
        assert_eq!(shown[6].totals.input, 94 + 93);
        assert_eq!(shown[6].totals.cost_usd, Some(3.));
        assert_eq!(fold_other(&rows[..6], 6).len(), 6);
        let unpriced: Vec<BreakdownRow> = (0..8).map(|i| row(&format!("R{i}"), 10, None)).collect();
        assert_eq!(fold_other(&unpriced, 6)[6].totals.cost_usd, None);
    }

    #[test]
    fn pauses_are_counted_by_account() {
        let pause = |account: &str| LimitPause { account: account.into(), window: "session".into(), started_at: "x".into(), ended_at: None, reason: "r".into() };
        let r = report(vec![], vec![pause("work"), pause("personal"), pause("work")]);
        assert_eq!(pause_summary(&r), "work \u{d7}2 \u{b7} personal \u{d7}1");
        assert_eq!(pause_summary(&report(vec![], vec![])), "no pauses");
    }

    fn limit(points: &[(&str, f64)]) -> LimitSeries {
        LimitSeries {
            account: "personal".into(),
            window: "session".into(),
            pause_at_percent: 85.,
            points: points.iter().map(|(t, p)| LimitPoint { time: format!("2026-12-07T{t}:00.000+01:00"), percent: *p }).collect(),
        }
    }

    #[test]
    fn a_limit_series_is_resampled_linearly() {
        let grid = limit_grid(&[limit(&[("12:00", 0.), ("14:00", 40.), ("16:00", 40.)])], 5).unwrap();
        assert_eq!(grid.end - grid.start, 4 * 3600);
        assert_eq!(grid.values[0], vec![0., 20., 40., 40., 40.]);
        assert_eq!(grid_label(&grid, 0, 5, false), "12:00");
        assert_eq!(grid_label(&grid, 4, 5, false), "16:00");
        assert_eq!(grid_label(&grid, 2, 5, true), "Mon 14:00");
        assert!(limit_grid(&[limit(&[])], 5).is_none());
        let single = limit_grid(&[limit(&[("12:00", 7.)])], 3).unwrap();
        assert_eq!(single.values[0], vec![7., 7., 7.]);
        // Two series share one grid.
        let two = limit_grid(&[limit(&[("12:00", 10.), ("14:00", 10.)]), limit(&[("13:00", 50.), ("15:00", 70.)])], 4).unwrap();
        assert_eq!(two.end - two.start, 3 * 3600);
        assert_eq!(two.values[1].first(), Some(&50.));
        // A grid wider than the series holds the ends.
        let pts = [(100, 10.), (200, 30.)];
        assert_eq!(resample(&pts, 0, 300, 4), vec![10., 10., 30., 30.]);
    }

    #[test]
    fn a_pause_band_covers_the_samples_it_overlaps() {
        assert_eq!(band_range(0, 100, 11, 50, None), Some(5..11));
        assert_eq!(band_range(0, 100, 11, 20, Some(40)), Some(2..5));
        assert_eq!(band_range(0, 100, 11, 200, None), None);
        assert_eq!(band_range(0, 100, 11, -50, Some(-10)), None);
        assert_eq!(band_range(0, 100, 11, -50, Some(10)), Some(0..2));
        assert_eq!(band_range(5, 5, 11, 5, None), None);
    }

    #[test]
    fn window_words() {
        assert_eq!((window_short("session"), window_short("weekly_all"), window_short("x")), ("5-h", "week", "limit"));
        assert_eq!(key_slot(&["personal".into(), "work".into()], "work"), 1);
        assert_eq!(key_slot(&[], "x"), 0);
    }
}
