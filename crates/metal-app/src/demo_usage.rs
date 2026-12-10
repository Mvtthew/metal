//! Demo mode's tokens, cost, lines and git figures, and the reports and prices the demo server
//! answers (round3.md 1f). Everything is derived from the demo's own cast (`demo.rs`: agents
//! `a1` to `a26`) with the split rule of the spec, so the Run tab, the Crew list, the Usage screen
//! and the Code report agree with one another. Prices here are illustrative: they stand in for the
//! user's price file. No randomness: fixed tables.

use metal_protocol::*;

use crate::demo::iso_at;
use crate::resume_time::{self, Date};
use crate::view::figures;

/// The sidecar run the live figures belong to.
const RUN: &str = "run-7";

/// The model mix of history: model, share in percent. The last one has no price.
const MIX: [(&str, u64); 4] = [("claude-sonnet-5-5", 68), ("claude-opus-5-5", 24), ("claude-haiku-5-5", 6), ("claude-fable-5-2", 2)];

/// Illustrative USD per million tokens: input, output, cache read, cache write (5 minutes).
fn price(model: &str) -> Option<[f64; 4]> {
    match model {
        "claude-opus-5-5" => Some([5.0, 25.0, 0.5, 6.25]),
        "claude-sonnet-5-5" => Some([3.0, 15.0, 0.3, 3.75]),
        "claude-haiku-5-5" => Some([1.0, 5.0, 0.1, 1.25]),
        _ => None,
    }
}

/// The split of the spec: output 6.5%, cache reads 72%, cache writes 8%, the rest uncached input.
pub fn split(total: u64) -> (u64, u64, u64, u64) {
    let part = |percent: f64| (total as f64 * percent / 100.).round() as u64;
    let (output, cache_read, cache_write) = (part(6.5), part(72.), part(8.));
    (total - output - cache_read - cache_write, output, cache_read, cache_write)
}

/// The figure of `tokens` tokens on one model.
pub fn totals(model: &str, tokens: u64, turns: u64) -> UsageTotals {
    let (input, output, cache_read, cache_write) = split(tokens);
    let cost = price(model).map(|p| (input as f64 * p[0] + output as f64 * p[1] + cache_read as f64 * p[2] + cache_write as f64 * p[3]) / 1_000_000.);
    UsageTotals {
        input,
        output,
        cache_read,
        cache_write,
        cost_usd: cost.map(|c| (c * 10_000.).round() / 10_000.),
        unpriced_tokens: if cost.is_none() { tokens } else { 0 },
        turns,
    }
}

/// Adds two figures; the cost stays `None` only when neither has one.
pub fn add(a: &UsageTotals, b: &UsageTotals) -> UsageTotals {
    UsageTotals {
        input: a.input + b.input,
        output: a.output + b.output,
        cache_read: a.cache_read + b.cache_read,
        cache_write: a.cache_write + b.cache_write,
        cost_usd: match (a.cost_usd, b.cost_usd) {
            (None, None) => None,
            (x, y) => Some(((x.unwrap_or(0.) + y.unwrap_or(0.)) * 10_000.).round() / 10_000.),
        },
        unpriced_tokens: a.unpriced_tokens + b.unpriced_tokens,
        turns: a.turns + b.turns,
    }
}

fn sum(parts: impl IntoIterator<Item = UsageTotals>) -> UsageTotals {
    parts.into_iter().fold(UsageTotals { cost_usd: Some(0.), ..Default::default() }, |acc, t| add(&acc, &t))
}

/// `tokens` tokens spread over the model mix of history.
fn blended(tokens: u64, turns: u64) -> UsageTotals {
    sum(MIX.iter().map(|(model, share)| totals(model, tokens * share / 100, turns * share / 100)))
}

// ---- the live run ----------------------------------------------------------------------

/// Tokens and turns of each agent of the sample: the share of the design's run (about 1.8M tokens)
/// each of the demo's agents has, and the earlier runs' agents for the Past list.
const AGENT_TOKENS: [(&str, u64, u64); 23] = [
    ("a1", 48_000, 3),
    ("a2", 22_000, 2),
    ("a3", 120_000, 6),
    ("a4", 210_000, 9),
    ("a5", 210_000, 8),
    ("a6", 60_000, 4),
    ("a7", 133_000, 7),
    ("a8", 96_000, 3),
    ("a9", 58_000, 4),
    ("a10", 133_000, 6),
    ("a11", 150_000, 8),
    ("a12", 240_000, 11),
    ("a13", 91_000, 5),
    ("a14", 640_000, 14),
    ("a15", 412_000, 22),
    ("a16", 96_000, 3),
    ("a17", 58_000, 5),
    ("a18", 206_000, 12),
    ("a19", 288_000, 11),
    ("a20", 74_000, 4),
    ("a22", 31_000, 6),
    ("a23", 22_000, 2),
    ("a25", 46_000, 3),
];

/// The share of its account's 5-hour window each agent of the run used, in percent.
const LIMIT_SHARE: [(&str, f64); 10] = [("a14", 18.), ("a15", 14.), ("a16", 3.), ("a17", 2.), ("a18", 7.), ("a19", 9.), ("a20", 6.), ("a22", 1.), ("a23", 1.), ("a25", 2.)];

/// Agents that are in a turn right now: their figure carries the overlay of the turn.
const LIVE: [&str; 2] = ["a19", "a22"];

fn agent_totals(agent: &AgentInfo, tokens: u64, turns: u64) -> UsageTotals {
    totals(&agent.model, tokens, turns)
}

fn keyed(map: Vec<(String, UsageTotals)>) -> Vec<KeyedTotals> {
    let mut rows: Vec<KeyedTotals> = map.into_iter().map(|(key, totals)| KeyedTotals { key, totals }).collect();
    rows.sort_by(|a, b| figures::tokens_all(&b.totals).cmp(&figures::tokens_all(&a.totals)));
    rows
}

fn group(rows: &mut Vec<(String, UsageTotals)>, key: &str, t: UsageTotals) {
    match rows.iter_mut().find(|(k, _)| k == key) {
        Some((_, existing)) => *existing = add(existing, &t),
        None => rows.push((key.to_string(), t)),
    }
}

/// The minute table of the run panel's chart: tokens per minute, oldest first, ending now.
const MINUTES: [u64; 18] = [12_000, 18_000, 9_000, 31_000, 44_000, 38_000, 52_000, 61_000, 47_000, 39_000, 88_000, 72_000, 65_000, 91_000, 77_000, 120_000, 98_000, 142_000];

/// Tokens the busiest agent gains at each tick of the demo, cycling.
const TICK: [u64; 6] = [3_200, 4_800, 2_400, 5_600, 3_900, 4_300];

/// What `usage.updated` and the snapshot carry for the demo's agents.
pub fn live(now: i64, offset: i32, agents: &[AgentInfo], workflow_runs: &[(&str, Vec<&str>, LinesFigure)]) -> UsageLive {
    let mut figures_of: Vec<AgentUsage> = Vec::new();
    for (id, tokens, turns) in AGENT_TOKENS {
        let Some(agent) = agents.iter().find(|a| a.id == id) else { continue };
        figures_of.push(AgentUsage {
            agent_id: id.to_string(),
            totals: agent_totals(agent, tokens, turns),
            live: LIVE.contains(&id),
            limit_share: LIMIT_SHARE.iter().find(|(a, _)| *a == id).map(|(_, percent)| LimitShare {
                account: agent.account.clone(),
                window: "session".into(),
                percent: *percent,
            }),
        });
    }
    let mut by_role = Vec::new();
    let mut by_model = Vec::new();
    let mut by_account = Vec::new();
    let mut run_total = sum([]);
    for usage in &figures_of {
        let Some(agent) = agents.iter().find(|a| a.id == usage.agent_id) else { continue };
        if agent.run.as_deref() != Some(RUN) {
            continue;
        }
        group(&mut by_role, &agent.role, usage.totals);
        group(&mut by_model, &agent.model, usage.totals);
        group(&mut by_account, &agent.account, usage.totals);
        run_total = add(&run_total, &usage.totals);
    }
    let started = agents.iter().filter(|a| a.run.as_deref() == Some(RUN)).filter_map(|a| a.created_at.clone()).min();
    let workflows = workflow_runs
        .iter()
        .map(|(run_id, members, lines)| WorkflowUsage {
            run_id: run_id.to_string(),
            totals: sum(figures_of.iter().filter(|f| members.contains(&f.agent_id.as_str())).map(|f| f.totals)),
            lines: Some(lines.clone()),
        })
        .collect();
    UsageLive {
        as_of: iso_at(now, offset),
        run: RunUsage { id: RUN.into(), number: 7, started_at: started, totals: run_total },
        agents: figures_of,
        by_role: keyed(by_role),
        by_model: keyed(by_model),
        by_account: keyed(by_account),
        workflows,
        per_minute: per_minute(now, offset, 0),
    }
}

/// The minute series: the table ends at the current minute; `shift` minutes later the table
/// has moved on (a tick appends the current minute with the next number of the cycle).
pub fn per_minute(now: i64, offset: i32, shift: usize) -> Vec<MinuteTokens> {
    let minute = now.div_euclid(60);
    let len = MINUTES.len();
    (0..len + shift)
        .map(|i| {
            let ago = (len + shift - 1 - i) as i64;
            let tokens = if i < len { MINUTES[i] } else { MINUTES[(i * 7 + 3) % len] };
            MinuteTokens { minute: iso_at((minute - ago) * 60, offset), tokens }
        })
        .collect()
}

/// A tick of the demo clock: the busiest agent's turn grows, and with it the run and the current
/// minute. Returns the `usage.updated` value (only the changed agent, as the sidecar sends it).
pub fn tick(held: &mut UsageLive, now: i64, offset: i32, n: usize) -> UsageLive {
    let add_tokens = TICK[n % TICK.len()];
    let model = "claude-sonnet-5-5";
    let gain = totals(model, add_tokens, 0);
    let mut changed = Vec::new();
    if let Some(agent) = held.agents.iter_mut().find(|a| a.agent_id == "a19") {
        agent.totals = add(&agent.totals, &gain);
        agent.live = true;
        changed.push(agent.clone());
    }
    held.run.totals = add(&held.run.totals, &gain);
    for (rows, key) in [(&mut held.by_role, "developer"), (&mut held.by_model, model), (&mut held.by_account, "personal")] {
        if let Some(row) = rows.iter_mut().find(|r| r.key == key) {
            row.totals = add(&row.totals, &gain);
        }
    }
    // The current minute: add to it, or open it.
    let minute = now.div_euclid(60);
    let label = iso_at(minute * 60, offset);
    match held.per_minute.last_mut() {
        Some(last) if last.minute == label => last.tokens += add_tokens,
        _ => held.per_minute.push(MinuteTokens { minute: label, tokens: add_tokens }),
    }
    let keep = held.per_minute.len().saturating_sub(60);
    held.per_minute.drain(..keep);
    held.as_of = iso_at(now, offset);
    UsageLive { agents: changed, ..held.clone() }
}

// ---- lines and git --------------------------------------------------------------------------

fn figure(added: u64, removed: u64, files: u64, commits: u64, source: LinesSource) -> LinesFigure {
    LinesFigure { added, removed, files, commits, source, stale: false }
}

/// The figures of the workflow runs of the sample (`w3` live, `w2` finished), for [`live`].
pub fn workflow_lines() -> [(&'static str, LinesFigure); 2] {
    [("w3", figure(310, 50, 7, 2, LinesSource::Mixed)), ("w2", figure(38, 4, 1, 1, LinesSource::Git))]
}

/// Lines of the sample: Developer #2 in its own worktree (git), Developer #1 and Tester #1 in the
/// shared folder (counted from their edits), the interrupted Developer #3's worktree, and the
/// folder's own changes. The run total leaves the folder out.
pub fn lines(now: i64, offset: i32) -> LinesLive {
    // Developer #2's figure is the last one that could be measured: it is shown as stale.
    let dev2 = LinesFigure { stale: true, ..figure(214, 38, 4, 2, LinesSource::Git) };
    let dev1 = figure(96, 12, 3, 0, LinesSource::Edits);
    let tester = figure(41, 0, 2, 0, LinesSource::Edits);
    let dev3 = figure(40, 0, 1, 1, LinesSource::Git);
    LinesLive {
        as_of: iso_at(now, offset),
        run: RunLines { added: 351, removed: 50, files: 9, commits: 2, branches: 2, source: LinesSource::Mixed, stale: true },
        agents: vec![
            AgentLines { agent_id: "a19".into(), branch: Some("metal/run-7/developer-2".into()), figure: dev2.clone() },
            AgentLines { agent_id: "a18".into(), branch: None, figure: dev1 },
            AgentLines { agent_id: "a20".into(), branch: None, figure: tester },
            AgentLines { agent_id: "a13".into(), branch: Some("metal/run-6/developer-3".into()), figure: dev3.clone() },
        ],
        branches: vec![
            BranchLines { branch: "metal/run-7/developer-2".into(), agent_id: Some("a19".into()), agent_name: "Developer #2".into(), base: "main".into(), figure: dev2 },
            BranchLines { branch: "metal/run-6/developer-3".into(), agent_id: Some("a13".into()), agent_name: "Developer #3".into(), base: "main".into(), figure: dev3 },
        ],
        project_folder: FolderLines { branch: Some("main".into()), figure: figure(26, 3, 4, 0, LinesSource::Git) },
        // The user's own commits of the last 30 days: a figure of their own, not part of the run's.
        user: figure(212, 40, 18, 5, LinesSource::Git),
    }
}

/// The project folder: on `main`, two commits ahead of `origin/main`, three changed files.
pub fn git(now: i64, offset: i32) -> GitSummary {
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
        fetched_at: Some(iso_at(now - 30 * 60, offset)),
        gh_installed: true,
    }
}

/// The unmerged commits of the sample's two worktrees, newest first.
pub fn unmerged(branch: &str) -> Vec<UnmergedCommit> {
    let commit = |hash: &str, subject: &str| UnmergedCommit { hash: crate::demo_git::full_hash(hash), short: hash.to_string(), subject: subject.to_string() };
    if branch.ends_with("developer-2") {
        vec![commit("a41c9e2", "RedisStore: INCR + EXPIRE in one MULTI"), commit("7fd03b1", "Add the CounterStore trait")]
    } else {
        vec![commit("c0ffee1", "Document 429 responses")]
    }
}

// ---- the usage report ----------------------------------------------------------------------

const PERSONAL: [u64; 14] = [2_100_000, 3_400_000, 3_900_000, 2_800_000, 3_600_000, 800_000, 600_000, 3_100_000, 4_200_000, 3_700_000, 2_900_000, 4_400_000, 1_100_000, 1_900_000];
const WORK: [u64; 14] = [1_200_000, 1_900_000, 2_600_000, 2_100_000, 1_500_000, 200_000, 100_000, 1_800_000, 2_400_000, 2_000_000, 1_600_000, 2_300_000, 300_000, 1_100_000];

fn day_tokens(date: Date, account: &str) -> u64 {
    let day = resume_time::days_between((1970, 1, 1), date);
    let table = if account == "work" { &WORK } else { &PERSONAL };
    table[day.rem_euclid(14) as usize]
}

/// The role shares of the breakdown, in percent.
const ROLES: [(&str, &str, u64); 9] = [
    ("developer", "Developer", 38),
    ("leader", "Leader", 19),
    ("reviewer", "Reviewer", 14),
    ("tester", "Tester", 10),
    ("master", "Master", 9),
    ("planner", "Planner", 4),
    ("explorer", "Explorer", 3),
    ("websearch", "WebSearch", 2),
    ("webchrome", "WebChrome", 1),
];

/// What `usage.report` asks for, as far as the demo reads it.
pub struct ReportParams {
    pub from: String,
    pub to: String,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub account: Option<String>,
    pub breakdown: UsageBreakdown,
    pub limit_kind: LimitKind,
}

fn parse_time(iso: &str) -> i64 {
    resume_time::parse_iso(iso).map(|t| t.epoch).unwrap_or(0)
}

/// The report for fourteen-day patterns repeated over the range; harbor alone, or harbor and tidepool.
pub fn report(now: i64, offset: i32, p: &ReportParams, live: &UsageLive, accounts: &[AccountState]) -> UsageReport {
    let all = p.scope == ReportScope::All;
    // Tidepool adds 40% to every day when all projects are shown.
    let factor = |tokens: u64| if all { tokens * 14 / 10 } else { tokens };
    let names = ["personal", "work"];
    let shown: Vec<&str> = names.iter().copied().filter(|n| p.account.as_deref().is_none_or(|a| a == *n)).collect();
    let (from, to) = (resume_time::parse_date(&p.from).unwrap_or((2026, 12, 1)), resume_time::parse_date(&p.to).unwrap_or((2026, 12, 7)));
    let days = resume_time::days_between(from, to).clamp(0, 400);

    let mut series: Vec<UsageSeriesPoint> = Vec::new();
    let mut total = sum([]);
    for d in 0..=days {
        let date = resume_time::add_days(from, d);
        let start = resume_time::date_string(figures::bucket_start(date, p.bucket));
        for account in &shown {
            let tokens = factor(day_tokens(date, account));
            let t = blended(tokens, tokens / 85_000);
            total = add(&total, &t);
            match series.iter_mut().find(|s| s.start == start && s.key == *account) {
                Some(point) => point.totals = add(&point.totals, &t),
                None => series.push(UsageSeriesPoint { start: start.clone(), key: account.to_string(), totals: t }),
            }
        }
    }
    series.sort_by(|a, b| a.start.cmp(&b.start).then(a.key.cmp(&b.key)));

    let tokens_total = figures::tokens_all(&total);
    let share_row = |key: &str, label: &str, percent: u64| BreakdownRow {
        key: key.to_string(),
        label: label.to_string(),
        totals: blended(tokens_total * percent / 100, total.turns * percent / 100),
    };
    let mut breakdown: Vec<BreakdownRow> = match p.breakdown {
        UsageBreakdown::Role => ROLES.iter().map(|(key, label, percent)| share_row(key, label, *percent)).collect(),
        UsageBreakdown::Account => shown
            .iter()
            .map(|a| {
                let tokens: u64 = (0..=days).map(|d| factor(day_tokens(resume_time::add_days(from, d), a))).sum();
                BreakdownRow { key: a.to_string(), label: a.to_string(), totals: blended(tokens, tokens / 85_000) }
            })
            .collect(),
        UsageBreakdown::Model => MIX.iter().map(|(model, percent)| BreakdownRow { key: model.to_string(), label: model.to_string(), totals: totals(model, tokens_total * percent / 100, total.turns * percent / 100) }).collect(),
        UsageBreakdown::Workflow => vec![share_row("none", "No workflow", 40), share_row("feature-build", "feature-build", 46), share_row("release-check", "release-check", 14)],
        UsageBreakdown::Project => {
            if all {
                vec![share_row("/Users/demo/code/harbor", "harbor", 71), share_row("/Users/demo/code/tidepool", "tidepool", 29)]
            } else {
                vec![share_row("/Users/demo/code/harbor", "harbor", 100)]
            }
        }
    };
    breakdown.sort_by(|a, b| figures::tokens_all(&b.totals).cmp(&figures::tokens_all(&a.totals)));

    // Runs and agents: the sample's own (from the figures above) and two of tidepool.
    let project = |name: &str| format!("/Users/demo/code/{name}");
    let run_tokens = |ids: &[&str]| sum(live.agents.iter().filter(|a| ids.contains(&a.agent_id.as_str())).map(|a| a.totals));
    let mut runs = vec![
        LargestRun { project: project("harbor"), project_name: "harbor".into(), run_id: "run-7".into(), number: 7, title: Some("Rate limiting".into()), started_at: live.run.started_at.clone(), live: true, totals: live.run.totals },
        LargestRun { project: project("harbor"), project_name: "harbor".into(), run_id: "run-6".into(), number: 6, title: Some("Cursor pagination".into()), started_at: Some(iso_at(now - 30 * 3600, offset)), live: false, totals: run_tokens(&["a11", "a12", "a13"]) },
        LargestRun { project: project("harbor"), project_name: "harbor".into(), run_id: "run-5".into(), number: 5, title: Some("Release notes 0.13".into()), started_at: Some(iso_at(now - 3 * 86_400, offset)), live: false, totals: run_tokens(&["a6", "a7", "a8", "a9", "a10"]) },
        LargestRun { project: project("harbor"), project_name: "harbor".into(), run_id: "run-4".into(), number: 4, title: Some("Request ids in logs".into()), started_at: Some(iso_at(now - 4 * 86_400, offset)), live: false, totals: run_tokens(&["a3", "a4", "a5"]) },
    ];
    let mut agents: Vec<LargestAgent> = live
        .agents
        .iter()
        .filter_map(|u| {
            let (run, name, role) = demo_agent(&u.agent_id)?;
            Some(LargestAgent { project: project("harbor"), project_name: "harbor".into(), run_id: run.into(), agent_id: u.agent_id.clone(), name: name.into(), role: role.into(), totals: u.totals })
        })
        .collect();
    if all {
        runs.push(LargestRun { project: project("tidepool"), project_name: "tidepool".into(), run_id: "run-2".into(), number: 2, title: Some("Search index rebuild".into()), started_at: Some(iso_at(now - 5 * 86_400, offset)), live: false, totals: blended(2_640_000, 31) });
        runs.push(LargestRun { project: project("tidepool"), project_name: "tidepool".into(), run_id: "run-1".into(), number: 1, title: Some("Schema migration tool".into()), started_at: Some(iso_at(now - 9 * 86_400, offset)), live: false, totals: blended(1_120_000, 14) });
        agents.push(LargestAgent { project: project("tidepool"), project_name: "tidepool".into(), run_id: "run-2".into(), agent_id: "a2.3".into(), name: "Developer #1".into(), role: "developer".into(), totals: blended(980_000, 12) });
    }
    runs.sort_by(|a, b| figures::tokens_all(&b.totals).cmp(&figures::tokens_all(&a.totals)));
    agents.sort_by(|a, b| figures::tokens_all(&b.totals).cmp(&figures::tokens_all(&a.totals)));
    agents.truncate(10);

    // Limit use over the window ending now.
    let hours: i64 = if p.limit_kind == LimitKind::Session { 12 } else { 168 };
    let (pct_personal, pct_work): (&[f64], &[f64]) = if p.limit_kind == LimitKind::Session {
        (&[4., 15., 22., 31., 40., 48., 55., 62.], &[10., 25., 52., 70., 88., 100., 100., 100.])
    } else {
        (&[8., 14., 19., 25., 31., 36., 41., 41.], &[12., 22., 35., 48., 60., 70., 77., 77.])
    };
    let window = if p.limit_kind == LimitKind::Session { "session" } else { "weekly_all" };
    let point_series = |account: &str, percents: &[f64]| LimitSeries {
        account: account.to_string(),
        window: window.to_string(),
        pause_at_percent: 80.,
        points: percents
            .iter()
            .enumerate()
            .map(|(i, percent)| LimitPoint { time: iso_at(now - hours * 3600 * (percents.len() - 1 - i) as i64 / (percents.len() as i64 - 1), offset), percent: *percent })
            .collect(),
    };
    let limit_series: Vec<LimitSeries> = shown.iter().map(|a| point_series(a, if *a == "work" { pct_work } else { pct_personal })).collect();

    // The pauses of the sample: the open one of work, and two ended ones.
    let work_pause = accounts.iter().find(|a| a.name == "work").and_then(|a| a.pause_reason.clone()).unwrap_or_else(|| "usage is at 100% of the session window".into());
    let mut pauses = vec![
        LimitPause { account: "work".into(), window: "session".into(), started_at: iso_at(now - 65 * 60, offset), ended_at: None, reason: work_pause },
        LimitPause { account: "personal".into(), window: "session".into(), started_at: iso_at(now - 3 * 86_400 - 3600, offset), ended_at: Some(iso_at(now - 3 * 86_400, offset)), reason: "usage is at 81% of the session window (pause threshold 80%)".into() },
        LimitPause { account: "work".into(), window: "weekly_all".into(), started_at: iso_at(now - 8 * 86_400, offset), ended_at: Some(iso_at(now - 7 * 86_400 - 9 * 3600, offset)), reason: "usage limit reached (seven_day window)".into() },
    ];
    let (from_epoch, to_epoch) = (resume_time::days_between((1970, 1, 1), from) * 86_400 - offset as i64, (resume_time::days_between((1970, 1, 1), to) + 1) * 86_400 - offset as i64);
    pauses.retain(|pause| {
        let at = parse_time(&pause.started_at);
        at >= from_epoch && at < to_epoch && p.account.as_deref().is_none_or(|a| a == pause.account)
    });

    UsageReport {
        from: p.from.clone(),
        to: p.to.clone(),
        bucket: p.bucket,
        scope: p.scope,
        account: p.account.clone(),
        totals: total,
        series,
        limit_series,
        breakdown,
        largest_runs: runs,
        largest_agents: agents,
        pause_count: pauses.len() as u32,
        pauses,
        projects: vec![ProjectRef { path: project("harbor"), name: "harbor".into() }, ProjectRef { path: project("tidepool"), name: "tidepool".into() }],
        accounts: vec!["personal".into(), "work".into()],
    }
}

/// Run, name and role of an agent of the sample.
fn demo_agent(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match id {
        "a14" => ("run-7", "Master", "master"),
        "a15" => ("run-7", "Leader #1", "leader"),
        "a16" => ("run-7", "Planner #1", "planner"),
        "a17" => ("run-7", "Explorer #1", "explorer"),
        "a18" => ("run-7", "Developer #1", "developer"),
        "a19" => ("run-7", "Developer #2", "developer"),
        "a20" => ("run-7", "Tester #1", "tester"),
        "a22" => ("run-7", "WebSearch #1", "websearch"),
        "a23" => ("run-7", "WebChrome #1", "webchrome"),
        "a25" => ("run-7", "Explorer #3", "explorer"),
        "a12" => ("run-6", "Leader #1", "leader"),
        "a13" => ("run-6", "Developer #3", "developer"),
        "a4" => ("run-4", "Leader #1", "leader"),
        "a5" => ("run-4", "Tester #2", "tester"),
        _ => return None,
    })
}

/// The effective prices of the demo: a global file with two rows; the rest is priced by what the
/// SDK reports, and one model has neither.
pub fn prices() -> UsagePrices {
    let row = |model: &str, tokens_seen: u64| {
        let p = price(model).unwrap_or([0.; 4]);
        PriceRow { model: model.into(), input: p[0], output: p[1], cache_read: p[2], cache_write5m: p[3], cache_write1h: p[3] * 1.6, layer: "global".into(), tokens_seen }
    };
    UsagePrices {
        files: vec![
            PriceFile { layer: "builtin".into(), path: "registry/prices.toml".into(), exists: false },
            PriceFile { layer: "global".into(), path: "~/.config/metal/prices.toml".into(), exists: true },
            PriceFile { layer: "project".into(), path: ".metal/prices.toml".into(), exists: false },
        ],
        models: vec![row("claude-opus-5-5", 5_300_000), row("claude-sonnet-5-5", 41_200_000)],
        aliases: vec![
            PriceAlias { alias: "opus".into(), model: "claude-opus-5-5".into() },
            PriceAlias { alias: "sonnet".into(), model: "claude-sonnet-5-5".into() },
            PriceAlias { alias: "haiku".into(), model: "claude-haiku-5-5".into() },
        ],
        web_search_per_1k: 10.0,
        unpriced: vec![UnpricedModel { model: "claude-fable-5-2".into(), tokens: 840_000, sdk_cost_usd: None }],
    }
}

// ---- the lines report --------------------------------------------------------------------

/// Added, removed and commits of the days of a week pattern (Monday first).
const LINES_DAY: [(u64, u64, u64); 7] = [(351, 50, 7), (420, 130, 6), (610, 220, 9), (280, 90, 4), (940, 310, 14), (1, 0, 1), (120, 40, 2)];

pub fn lines_report(now: i64, offset: i32, from: &str, to: &str, bucket: ReportBucket, scope: ReportScope) -> LinesReport {
    let (from_d, to_d) = (resume_time::parse_date(from).unwrap_or((2026, 12, 1)), resume_time::parse_date(to).unwrap_or((2026, 12, 7)));
    let days = resume_time::days_between(from_d, to_d).clamp(0, 400);
    let mut buckets: Vec<LinesBucket> = figures::bucket_starts(from, to, bucket).into_iter().map(|start| LinesBucket { start, added: 0, removed: 0, commits: 0 }).collect();
    for d in 0..=days {
        let date = resume_time::add_days(from_d, d);
        let start = resume_time::date_string(figures::bucket_start(date, bucket));
        let weekday = resume_time::days_between((1970, 1, 5), date).rem_euclid(7) as usize;
        let (added, removed, commits) = LINES_DAY[weekday];
        if let Some(b) = buckets.iter_mut().find(|b| b.start == start) {
            b.added += added;
            b.removed += removed;
            b.commits += commits;
        }
    }
    let totals = LinesTotals { added: buckets.iter().map(|b| b.added).sum(), removed: buckets.iter().map(|b| b.removed).sum(), commits: buckets.iter().map(|b| b.commits).sum() };
    let share = |key: &str, label: &str, percent: u64| LinesGroupRow {
        key: key.into(),
        label: label.into(),
        added: totals.added * percent / 100,
        removed: totals.removed * percent / 100,
        commits: totals.commits * percent / 100,
    };
    let groups = vec![share("developer", "Developer", 71), share("tester", "Tester", 12), share("you", "You", 11), share("reviewer", "Reviewer", 6)];
    let run = |project: &str, name: &str, id: &str, number: u32, title: &str, ago_days: i64, commits: u64, added: u64, removed: u64, merged: Option<u64>| LinesRun {
        project: format!("/Users/demo/code/{project}"),
        project_name: name.into(),
        run_id: id.into(),
        number,
        title: Some(title.into()),
        started_at: Some(iso_at(now - ago_days * 86_400, offset)),
        commits,
        added,
        removed,
        merged,
        stale: id == RUN,
    };
    let all = scope == ReportScope::All;
    let mut runs = vec![
        run("harbor", "harbor", "run-7", 7, "Rate limiting", 0, 2, 351, 50, if all { None } else { Some(0) }),
        run("harbor", "harbor", "run-6", 6, "Cursor pagination", 1, 6, 1140, 402, if all { None } else { Some(6) }),
        run("harbor", "harbor", "run-5", 5, "Release notes 0.13", 3, 2, 96, 21, if all { None } else { Some(0) }),
    ];
    if all {
        runs.push(run("tidepool", "tidepool", "run-2", 2, "Search index rebuild", 5, 5, 780, 240, None));
    }
    LinesReport {
        from: from.into(),
        to: to.into(),
        bucket,
        scope,
        totals,
        buckets,
        groups,
        runs,
        projects: vec![ProjectRef { path: "/Users/demo/code/harbor".into(), name: "harbor".into() }, ProjectRef { path: "/Users/demo/code/tidepool".into(), name: "tidepool".into() }],
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::demo;

    /// 2026-12-07T15:20:00Z.
    const NOW: i64 = 1_796_656_800;

    fn sample() -> (demo::Demo, UsageLive) {
        let d = demo::build_with_offset(NOW, 3600);
        let usage = d.snapshot.usage.clone().expect("the sample has usage");
        (d, usage)
    }

    #[test]
    fn the_split_rule_adds_up() {
        for total in [0, 1, 99, 640_000, 1_873_000] {
            let (i, o, r, w) = split(total);
            assert_eq!(i + o + r + w, total);
        }
        let (input, output, read, write) = split(1_000_000);
        assert_eq!((input, output, read, write), (135_000, 65_000, 720_000, 80_000));
    }

    #[test]
    fn the_run_total_is_the_sum_of_its_agents_and_of_every_grouping() {
        let (d, usage) = sample();
        let run_agents: Vec<&AgentUsage> = usage.agents.iter().filter(|u| d.snapshot.agents.iter().any(|a| a.id == u.agent_id && a.run.as_deref() == Some("run-7"))).collect();
        let tokens: u64 = run_agents.iter().map(|a| figures::tokens_all(&a.totals)).sum();
        assert_eq!(figures::tokens_all(&usage.run.totals), tokens);
        for rows in [&usage.by_role, &usage.by_model, &usage.by_account] {
            assert_eq!(rows.iter().map(|r| figures::tokens_all(&r.totals)).sum::<u64>(), tokens);
        }
        assert_eq!(usage.run.totals.turns, run_agents.iter().map(|a| a.totals.turns).sum::<u64>());
        // Largest first.
        assert!(usage.by_role.windows(2).all(|w| figures::tokens_all(&w[0].totals) >= figures::tokens_all(&w[1].totals)));
        // The cast's own figures: Master has the most, Dev2 288k.
        let dev2 = usage.agents.iter().find(|a| a.agent_id == "a19").unwrap();
        assert_eq!(figures::tokens_all(&dev2.totals), 288_000);
        assert!(dev2.live && dev2.limit_share.as_ref().is_some_and(|s| s.percent == 9.));
        // Agents without a turn have no entry: Reviewer, Explorer #2, WebSearch #2.
        assert!(["a21", "a24", "a26"].iter().all(|id| usage.agents.iter().all(|a| a.agent_id != *id)));
        assert_eq!(usage.run.totals.unpriced_tokens, 0);
    }

    #[test]
    fn workflows_sum_their_agents() {
        let (_, usage) = sample();
        let w3 = usage.workflows.iter().find(|w| w.run_id == "w3").unwrap();
        assert_eq!(figures::tokens_all(&w3.totals), 58_000 + 96_000 + 206_000 + 288_000 + 31_000);
        assert_eq!(w3.lines.as_ref().map(|l| (l.added, l.removed)), Some((310, 50)));
        assert!(usage.workflows.iter().any(|w| w.run_id == "w2"));
    }

    #[test]
    fn the_lines_of_the_sample_agree_with_the_run() {
        let (d, _) = sample();
        let lines = d.snapshot.lines.clone().unwrap();
        let run_ids: Vec<&str> = d.snapshot.agents.iter().filter(|a| a.run.as_deref() == Some("run-7")).map(|a| a.id.as_str()).collect();
        let mine: Vec<&AgentLines> = lines.agents.iter().filter(|a| run_ids.contains(&a.agent_id.as_str())).collect();
        assert_eq!(mine.iter().map(|a| a.figure.added).sum::<u64>(), lines.run.added);
        assert_eq!(mine.iter().map(|a| a.figure.removed).sum::<u64>(), lines.run.removed);
        assert_eq!(mine.iter().map(|a| a.figure.files).sum::<u64>(), lines.run.files);
        assert_eq!(lines.branches.len() as u64, lines.run.branches);
        // The branches are the worktrees of the sample.
        for branch in &lines.branches {
            let w = d.snapshot.worktrees.iter().find(|w| w.branch == branch.branch).expect("a worktree");
            assert_eq!((w.added as u64, w.removed as u64, w.files as u64), (branch.figure.added, branch.figure.removed, branch.figure.files));
            assert_eq!(w.unmerged_commits.len() as u32, w.ahead.min(10));
        }
        // The user's folder matches the git summary: its tracked files, and one untracked note.
        assert_eq!(lines.project_folder.figure.files as u32, d.snapshot.git.as_ref().unwrap().dirty + 1);
    }

    #[test]
    fn the_minute_series_moves_with_the_tick() {
        let (_, mut usage) = sample();
        assert_eq!(usage.per_minute.len(), 18);
        assert_eq!(usage.per_minute.last().unwrap().tokens, 142_000);
        let before = figures::tokens_all(&usage.run.totals);
        // A tick inside the same minute adds to it.
        let event = tick(&mut usage, NOW, 3600, 0);
        assert_eq!(event.agents.len(), 1);
        assert_eq!(event.agents[0].agent_id, "a19");
        assert_eq!(figures::tokens_all(&usage.run.totals), before + 3_200);
        assert_eq!(usage.per_minute.len(), 18);
        assert_eq!(usage.per_minute.last().unwrap().tokens, 145_200);
        // A minute later it opens a new one.
        tick(&mut usage, NOW + 60, 3600, 1);
        assert_eq!(usage.per_minute.len(), 19);
        assert_eq!(usage.per_minute.last().unwrap().tokens, 4_800);
        // The minutes are consecutive.
        let epochs: Vec<i64> = usage.per_minute.iter().map(|m| resume_time::parse_iso(&m.minute).unwrap().epoch).collect();
        assert!(epochs.windows(2).all(|w| w[1] - w[0] == 60));
    }

    fn params(bucket: ReportBucket, scope: ReportScope) -> ReportParams {
        ReportParams { from: "2026-11-24".into(), to: "2026-12-07".into(), bucket, scope, account: None, breakdown: UsageBreakdown::Role, limit_kind: LimitKind::Session }
    }

    #[test]
    fn the_report_sums_by_bucket_and_filters_by_account() {
        let (d, usage) = sample();
        let report_of = |p: &ReportParams| report(NOW, 3600, p, &usage, &d.snapshot.accounts);
        let all = report_of(&params(ReportBucket::Day, ReportScope::All));
        assert_eq!(all.series.iter().map(|s| figures::tokens_all(&s.totals)).sum::<u64>(), figures::tokens_all(&all.totals));
        assert_eq!(all.series.len(), 28);
        assert_eq!(all.accounts, ["personal", "work"]);
        assert_eq!(all.breakdown.len(), 9);
        assert!(all.breakdown.windows(2).all(|w| figures::tokens_all(&w[0].totals) >= figures::tokens_all(&w[1].totals)));
        let weeks = report_of(&params(ReportBucket::Week, ReportScope::All));
        assert_eq!(figures::tokens_all(&weeks.totals), figures::tokens_all(&all.totals));
        assert_eq!(weeks.series.iter().map(|s| s.start.as_str()).collect::<std::collections::BTreeSet<_>>().len(), 3);
        let project = report_of(&params(ReportBucket::Day, ReportScope::Project));
        assert!(figures::tokens_all(&project.totals) < figures::tokens_all(&all.totals));
        assert!(project.largest_runs.iter().all(|r| r.project_name == "harbor"));
        let mut work = params(ReportBucket::Day, ReportScope::All);
        work.account = Some("work".into());
        let work = report_of(&work);
        assert!(work.series.iter().all(|s| s.key == "work"));
        assert!(work.pauses.iter().all(|p| p.account == "work"));
        assert_eq!(work.limit_series.len(), 1);
        // The model mix leaves a part unpriced, so the cost is a lower bound.
        assert!(all.totals.unpriced_tokens > 0 && all.totals.cost_usd.is_some());
        // The open pause of work is today's.
        assert_eq!(all.pauses[0].ended_at, None);
        assert_eq!(all.pause_count as usize, all.pauses.len());
    }

    #[test]
    fn the_report_follows_every_breakdown_and_limit_window() {
        let (d, usage) = sample();
        for dimension in [UsageBreakdown::Role, UsageBreakdown::Account, UsageBreakdown::Model, UsageBreakdown::Workflow, UsageBreakdown::Project] {
            let mut p = params(ReportBucket::Day, ReportScope::All);
            p.breakdown = dimension;
            let r = report(NOW, 3600, &p, &usage, &d.snapshot.accounts);
            assert!(!r.breakdown.is_empty(), "{dimension:?}");
        }
        let mut p = params(ReportBucket::Day, ReportScope::All);
        p.limit_kind = LimitKind::WeeklyAll;
        let r = report(NOW, 3600, &p, &usage, &d.snapshot.accounts);
        assert!(r.limit_series.iter().all(|s| s.window == "weekly_all" && s.points.len() == 8));
        // The window ends now.
        let last = resume_time::parse_iso(&r.limit_series[0].points.last().unwrap().time).unwrap();
        assert_eq!(last.epoch, NOW);
    }

    #[test]
    fn the_lines_report_has_a_bucket_for_every_day() {
        let r = lines_report(NOW, 3600, "2026-12-01", "2026-12-07", ReportBucket::Day, ReportScope::Project);
        assert_eq!(r.buckets.len(), 7);
        assert_eq!((r.buckets[0].added, r.buckets[0].removed), (420, 130));
        assert_eq!((r.buckets[6].added, r.buckets[6].removed), (351, 50));
        assert_eq!(r.totals.added, r.buckets.iter().map(|b| b.added).sum::<u64>());
        assert!(r.groups.iter().any(|g| g.key == "you"));
        assert!(r.runs.iter().all(|r| r.project_name == "harbor"));
        let month = lines_report(NOW, 3600, "2026-11-01", "2026-12-07", ReportBucket::Month, ReportScope::All);
        assert_eq!(month.buckets.len(), 2);
        assert!(month.runs.iter().any(|r| r.project_name == "tidepool"));
    }

    #[test]
    fn the_prices_name_a_file_and_one_unpriced_model() {
        let p = prices();
        assert_eq!(p.files.iter().filter(|f| f.exists).count(), 1);
        assert_eq!(p.unpriced[0].model, "claude-fable-5-2");
        assert!(p.models.iter().all(|m| m.layer == "global"));
    }
}
