//! The requests behind the Usage screen and the Code report: what is asked for, what came back,
//! and when to ask again (round3.md 1f, 2f). The screens read [`ReportState`]; nothing here draws.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use metal_protocol::{
    Command, ExportGranularity, LimitKind, LinesGroup, LinesReport, ReportBucket, ReportScope, Response, UsageBreakdown, UsageExported, UsagePrices, UsageReport, UsageStack,
};

use super::shell::Route;
use super::{AppView, figures};
use crate::resume_time;

/// How long a report stays before the visible screen asks again.
const REFRESH: Duration = Duration::from_secs(55);

/// What a usage report was asked for. A held report is shown while its key is the wanted one.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageKey {
    pub from: String,
    pub to: String,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub account: Option<String>,
    pub breakdown: UsageBreakdown,
    pub limit_kind: LimitKind,
}

/// What a lines report was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct LinesKey {
    pub from: String,
    pub to: String,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub group: LinesGroup,
}

/// A request the screens wait for.
#[derive(Debug, Clone, PartialEq)]
pub enum ReportCall {
    Usage(UsageKey),
    Prices,
    Export,
    Lines(LinesKey),
}

/// The answer of the last export, for the line under the Export button.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportNote {
    pub ok: bool,
    pub text: String,
}

/// The controls and the answers of the Usage screen and the Code report.
pub struct ReportState {
    // Usage
    pub days: u32,
    pub bucket: ReportBucket,
    pub scope: ReportScope,
    pub account: Option<String>,
    pub breakdown: UsageBreakdown,
    pub limit_kind: LimitKind,
    pub report: Option<(UsageKey, UsageReport)>,
    pub report_error: Option<String>,
    pub prices: Option<UsagePrices>,
    pub export_note: Option<ExportNote>,
    usage_asked: Option<Instant>,
    // Lines
    pub lines_days: u32,
    pub lines_bucket: ReportBucket,
    pub lines_scope: ReportScope,
    pub lines_report: Option<(LinesKey, LinesReport)>,
    pub lines_error: Option<String>,
    lines_asked: Option<Instant>,
    pending: HashMap<u64, ReportCall>,
}

impl Default for ReportState {
    fn default() -> Self {
        Self {
            days: 14,
            bucket: ReportBucket::Day,
            scope: ReportScope::All,
            account: None,
            breakdown: UsageBreakdown::Role,
            limit_kind: LimitKind::Session,
            report: None,
            report_error: None,
            prices: None,
            export_note: None,
            usage_asked: None,
            lines_days: 7,
            lines_bucket: ReportBucket::Day,
            lines_scope: ReportScope::Project,
            lines_report: None,
            lines_error: None,
            lines_asked: None,
            pending: HashMap::new(),
        }
    }
}

impl ReportState {
    fn in_flight(&self, call: &ReportCall) -> bool {
        self.pending.values().any(|c| c == call)
    }

    /// True while a usage report is on its way.
    pub fn usage_loading(&self) -> bool {
        self.pending.values().any(|c| matches!(c, ReportCall::Usage(_)))
    }

    pub fn exporting(&self) -> bool {
        self.pending.values().any(|c| matches!(c, ReportCall::Export))
    }

    /// The held usage report when it answers the current controls.
    pub fn usage_for(&self, key: &UsageKey) -> Option<&UsageReport> {
        self.report.as_ref().filter(|(held, _)| held == key).map(|(_, r)| r)
    }

    /// The held lines report when it answers the current controls.
    pub fn lines_for(&self, key: &LinesKey) -> Option<&LinesReport> {
        self.lines_report.as_ref().filter(|(held, _)| held == key).map(|(_, r)| r)
    }
}

/// The wanted lines range as the app writes dates, from the controls and today.
fn lines_key(state: &ReportState, today: resume_time::Date) -> LinesKey {
    let (from, to) = figures::range_dates(today, state.lines_days);
    LinesKey { from, to, bucket: state.lines_bucket, scope: state.lines_scope, group: LinesGroup::Role }
}

fn usage_key(state: &ReportState, today: resume_time::Date) -> UsageKey {
    let (from, to) = figures::range_dates(today, state.days);
    UsageKey { from, to, bucket: state.bucket, scope: state.scope, account: state.account.clone(), breakdown: state.breakdown, limit_kind: state.limit_kind }
}

impl AppView {
    /// The local UTC offset in seconds, from the times the sidecar writes.
    fn local_offset(&self) -> i32 {
        self.usage.as_ref().and_then(|u| resume_time::parse_iso(&u.as_of)).map(|t| t.offset).unwrap_or_else(crate::demo::cached_local_offset)
    }

    /// Today's date in the local zone.
    pub(super) fn today(&self) -> resume_time::Date {
        resume_time::local_date(resume_time::now_epoch(), self.local_offset())
    }

    /// What the Usage screen wants to show now.
    pub(super) fn wanted_usage_key(&self) -> UsageKey {
        usage_key(&self.reports, self.today())
    }

    /// What the Code report wants to show now.
    pub(super) fn wanted_lines_key(&self) -> LinesKey {
        lines_key(&self.reports, self.today())
    }

    fn send_report(&mut self, command: Command, call: ReportCall) {
        if let Some(id) = self.request(command) {
            self.reports.pending.insert(id, call);
        }
    }

    /// Asks for the usage report of the current controls unless that very request is on its way.
    pub(super) fn request_usage_report(&mut self) {
        let key = self.wanted_usage_key();
        let call = ReportCall::Usage(key.clone());
        if self.reports.in_flight(&call) {
            return;
        }
        self.reports.usage_asked = Some(Instant::now());
        let command = Command::UsageReport {
            from: key.from.clone(),
            to: key.to.clone(),
            bucket: key.bucket,
            scope: key.scope,
            account: key.account.clone(),
            stack: UsageStack::Account,
            breakdown: key.breakdown,
            limit_kind: key.limit_kind,
            limit_hours: if key.limit_kind == LimitKind::Session { 12 } else { 168 },
        };
        self.send_report(command, call);
    }

    pub(super) fn request_prices(&mut self) {
        if self.reports.in_flight(&ReportCall::Prices) {
            return;
        }
        self.send_report(Command::UsagePrices {}, ReportCall::Prices);
    }

    pub(super) fn request_lines_report(&mut self) {
        let key = self.wanted_lines_key();
        let call = ReportCall::Lines(key.clone());
        if self.reports.in_flight(&call) {
            return;
        }
        self.reports.lines_asked = Some(Instant::now());
        self.send_report(Command::LinesReport { from: key.from, to: key.to, bucket: key.bucket, scope: key.scope, group_by: key.group }, call);
    }

    /// A screen came into view: ask for what it shows.
    pub(super) fn screen_opened(&mut self, route: Route, cx: &mut Context<Self>) {
        match route {
            Route::Usage => {
                self.request_usage_report();
                self.request_prices();
            }
            Route::Code => self.code_screen_opened(),
            _ => {}
        }
        cx.notify();
    }

    /// Called every 30 seconds: the visible report asks again once it is a minute old.
    pub(super) fn refresh_reports(&mut self, cx: &mut Context<Self>) {
        // Demo mode has no sidecar to push figures; its server moves them on this beat.
        if self.demo {
            self.request(Command::Hello {});
            cx.notify();
        }
        let old = |asked: Option<Instant>| asked.is_none_or(|at| at.elapsed() >= REFRESH);
        if self.route == Route::Usage && old(self.reports.usage_asked) {
            self.request_usage_report();
            cx.notify();
        }
        if self.route == Route::Code && self.code_tab_now() == super::memory::code::CodeTab::Report && old(self.reports.lines_asked) {
            self.request_lines_report();
            cx.notify();
        }
    }

    // ---- controls of the Usage screen -------------------------------------------------

    pub(super) fn set_usage_bucket(&mut self, bucket: ReportBucket, cx: &mut Context<Self>) {
        self.reports.bucket = bucket;
        self.request_usage_report();
        cx.notify();
    }

    pub(super) fn set_usage_days(&mut self, days: u32, cx: &mut Context<Self>) {
        self.reports.days = days;
        self.request_usage_report();
        cx.notify();
    }

    pub(super) fn set_usage_scope(&mut self, scope: ReportScope, cx: &mut Context<Self>) {
        self.reports.scope = scope;
        self.request_usage_report();
        cx.notify();
    }

    pub(super) fn set_usage_account(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        self.reports.account = account;
        self.request_usage_report();
        cx.notify();
    }

    pub(super) fn set_usage_breakdown(&mut self, breakdown: UsageBreakdown, cx: &mut Context<Self>) {
        self.reports.breakdown = breakdown;
        self.request_usage_report();
        cx.notify();
    }

    pub(super) fn set_limit_kind(&mut self, kind: LimitKind, cx: &mut Context<Self>) {
        self.reports.limit_kind = kind;
        self.request_usage_report();
        cx.notify();
    }

    // ---- controls of the Code report ------------------------------------------------------

    pub(super) fn set_lines_bucket(&mut self, bucket: ReportBucket, cx: &mut Context<Self>) {
        self.reports.lines_bucket = bucket;
        self.request_lines_report();
        cx.notify();
    }

    pub(super) fn set_lines_days(&mut self, days: u32, cx: &mut Context<Self>) {
        self.reports.lines_days = days;
        self.request_lines_report();
        cx.notify();
    }

    pub(super) fn set_lines_scope(&mut self, scope: ReportScope, cx: &mut Context<Self>) {
        self.reports.lines_scope = scope;
        self.request_lines_report();
        cx.notify();
    }

    // ---- export ------------------------------------------------------------------------

    /// Export CSV: the system save dialog, then `usage.export` for the range on screen.
    pub(super) fn export_usage(&mut self, cx: &mut Context<Self>) {
        if self.reports.exporting() {
            return;
        }
        let key = self.wanted_usage_key();
        let name = format!("metal-usage-{}_{}.csv", key.from, key.to);
        let folder = std::env::var_os("HOME").map(std::path::PathBuf::from).map(|h| h.join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir);
        let picked = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = picked.await {
                let path = path.to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| {
                    // The system dialog already asked about replacing a file.
                    let command = Command::UsageExport { from: key.from.clone(), to: key.to.clone(), scope: key.scope, account: key.account.clone(), granularity: ExportGranularity::Day, path, overwrite: true };
                    this.reports.export_note = None;
                    this.send_report(command, ReportCall::Export);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Opens the global prices file, creating it with a commented template when it is missing.
    pub(super) fn open_prices_file(&mut self, cx: &mut Context<Self>) {
        if self.demo {
            self.notice = Some(crate::demo_server::NOTHING_SENT.into());
            cx.notify();
            return;
        }
        let Some(dir) = crate::recent::config_dir() else { return };
        let path = dir.join("prices.toml");
        if !path.exists() {
            let made = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, PRICES_TEMPLATE));
            if let Err(error) = made {
                self.notice = Some(format!("Could not create {}: {error}", path.display()));
                cx.notify();
                return;
            }
        }
        cx.open_with_system(&path);
    }

    // ---- answers -------------------------------------------------------------------------

    /// The request this answer belongs to, if it was one of ours.
    pub(super) fn take_report_call(&mut self, id: i64) -> Option<ReportCall> {
        self.reports.pending.remove(&u64::try_from(id).ok()?)
    }

    pub(super) fn finish_report_call(&mut self, call: ReportCall, response: Response, cx: &mut Context<Self>) {
        let failure = (!response.ok).then(|| response.error.clone().unwrap_or_else(|| "The request failed.".into()));
        match call {
            ReportCall::Usage(key) => {
                match (failure, serde_json::from_value::<UsageReport>(response.result)) {
                    (Some(error), _) => self.reports.report_error = Some(error),
                    (None, Ok(report)) => {
                        self.reports.report_error = None;
                        self.reports.report = Some((key, report));
                    }
                    (None, Err(error)) => self.reports.report_error = Some(format!("The usage report could not be read: {error}")),
                }
                // The controls moved while it was on its way.
                if self.route == Route::Usage && self.reports.usage_for(&self.wanted_usage_key()).is_none() && self.reports.report_error.is_none() {
                    self.request_usage_report();
                }
            }
            ReportCall::Prices => {
                if let (None, Ok(prices)) = (failure, serde_json::from_value::<UsagePrices>(response.result)) {
                    self.reports.prices = Some(prices);
                }
            }
            ReportCall::Export => {
                self.reports.export_note = Some(match (failure, serde_json::from_value::<UsageExported>(response.result)) {
                    (Some(error), _) => ExportNote { ok: false, text: error },
                    (None, Ok(done)) => ExportNote { ok: true, text: format!("Saved {} rows to {}", done.rows, done.path) },
                    (None, Err(_)) => ExportNote { ok: false, text: "The export answered with something unreadable.".into() },
                });
            }
            ReportCall::Lines(key) => {
                match (failure, serde_json::from_value::<LinesReport>(response.result)) {
                    (Some(error), _) => self.reports.lines_error = Some(error),
                    (None, Ok(report)) => {
                        self.reports.lines_error = None;
                        self.reports.lines_report = Some((key, report));
                    }
                    (None, Err(error)) => self.reports.lines_error = Some(format!("The lines report could not be read: {error}")),
                }
                if self.route == Route::Code && self.code_tab_now() == super::memory::code::CodeTab::Report && self.reports.lines_for(&self.wanted_lines_key()).is_none() && self.reports.lines_error.is_none() {
                    self.request_lines_report();
                }
            }
        }
        cx.notify();
    }
}

/// What a new prices file starts with: every line a comment, so it changes nothing until edited.
pub const PRICES_TEMPLATE: &str = "\
# Prices for the usage estimate, in US dollars per million tokens.
# A model listed here overrides the built-in price of the same name.
# Metal adds up tokens at these prices; nothing is billed per token.
#
# web_search_per_1k = 10.0
#
# [models.\"claude-sonnet-5-5\"]
# input = 3.0
# output = 15.0
# cache_read = 0.3        # optional, default input x 0.1
# cache_write_5m = 3.75   # optional, default input x 1.25
# cache_write_1h = 6.0    # optional, default input x 2
#
# [aliases]
# sonnet = \"claude-sonnet-5-5\"
";

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn keys_follow_the_controls_and_today() {
        let mut state = ReportState::default();
        let today = (2026, 12, 7);
        let key = usage_key(&state, today);
        assert_eq!((key.from.as_str(), key.to.as_str(), key.bucket, key.scope), ("2026-11-24", "2026-12-07", ReportBucket::Day, ReportScope::All));
        state.days = 7;
        state.account = Some("work".into());
        state.bucket = ReportBucket::Week;
        let key = usage_key(&state, today);
        assert_eq!((key.from.as_str(), key.bucket, key.account.as_deref()), ("2026-12-01", ReportBucket::Week, Some("work")));
        let lines = lines_key(&state, today);
        assert_eq!((lines.from.as_str(), lines.to.as_str(), lines.scope, lines.group), ("2026-12-01", "2026-12-07", ReportScope::Project, LinesGroup::Role));
    }

    #[test]
    fn a_held_report_answers_only_its_own_controls() {
        let mut state = ReportState::default();
        let key = usage_key(&state, (2026, 12, 7));
        assert!(state.usage_for(&key).is_none());
        let report: UsageReport = serde_json::from_value(serde_json::json!({
            "from": "2026-11-24", "to": "2026-12-07", "bucket": "day", "scope": "all", "account": null,
            "totals": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"costUsd":null,"unpricedTokens":0,"turns":0},
            "series": [], "limitSeries": [], "breakdown": [], "largestRuns": [], "largestAgents": [], "pauses": [], "pauseCount": 0, "projects": [], "accounts": []
        }))
        .unwrap();
        state.report = Some((key.clone(), report));
        assert!(state.usage_for(&key).is_some());
        let mut other = key.clone();
        other.bucket = ReportBucket::Week;
        assert!(state.usage_for(&other).is_none());
    }

    #[test]
    fn calls_in_flight_are_found_by_what_they_ask() {
        let mut state = ReportState::default();
        let key = usage_key(&state, (2026, 12, 7));
        state.pending.insert(1, ReportCall::Usage(key.clone()));
        state.pending.insert(2, ReportCall::Prices);
        assert!(state.in_flight(&ReportCall::Usage(key.clone())));
        assert!(state.usage_loading() && !state.pending.values().any(|c| matches!(c, ReportCall::Lines(_))) && !state.exporting());
        let mut moved = key;
        moved.days_changed();
        assert!(!state.in_flight(&ReportCall::Usage(moved)));
    }

    impl UsageKey {
        fn days_changed(&mut self) {
            self.from = "2026-12-01".into();
        }
    }

    #[test]
    fn the_prices_template_is_all_comments() {
        assert!(PRICES_TEMPLATE.lines().all(|l| l.is_empty() || l.starts_with('#')));
    }
}
