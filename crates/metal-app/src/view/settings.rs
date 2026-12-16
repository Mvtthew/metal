//! The Settings screen (screens.md 3.31, 3.32): tabs Accounts, Limits and Notifications. The accounts
//! with their usage bars and the billing guard, the project's default account, the limits with a
//! "This project" override per row, and the Mac notifications. The pure parts come first and are
//! unit tested.

use serde_json::Number;

use super::*;
use super::shell::{Guard, guard, names_list, window_label};
use crate::ui::components::{Btn, BtnSize, Notice, NoticeKind, TagKind, bar, card, mono_font, tag};
use crate::ui::glyph::{Status, glyph};
use crate::ui::icons::icon;
use crate::ui::layout::{HeaderSpec, HeaderTab, declare_header, is_narrow};
use crate::ui::theme::tokens;
use crate::ui::{MenuEntry, MenuOption, Select, Stepper, Switch};
use proto::{AccountState, CleanupSettingKey, LimitKey, LimitLayers, LimitScope, Limits, NotificationKey, PartialLimits};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Global,
    Project,
}

impl Scope {
    fn proto(self) -> LimitScope {
        match self {
            Self::Global => LimitScope::Global,
            Self::Project => LimitScope::Project,
        }
    }
}

/// The tabs of the Settings screen. The design's fourth tab, Log, has no data behind it yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SettingsTab {
    #[default]
    Accounts,
    Limits,
    Notifications,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 3] = [SettingsTab::Accounts, SettingsTab::Limits, SettingsTab::Notifications];

    pub fn label(self) -> &'static str {
        match self {
            Self::Accounts => "Accounts",
            Self::Limits => "Limits",
            Self::Notifications => "Notifications",
        }
    }
}

/// One stepper row of the Limits card.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: LimitKey,
    /// Set only for `MaxConcurrentByAccount`.
    pub account: Option<String>,
    pub label: String,
    pub help: String,
    pub step: u32,
    pub min: u32,
    pub max: Option<u32>,
    pub unit: &'static str,
}

/// The rows in display order: one per account, then the fixed ones. `accounts` gives each
/// account's name with its running and queued agents.
pub fn rows(accounts: &[AccountState]) -> Vec<Row> {
    let fixed = |key, label: &str, help: &str, step, min, max, unit| Row {
        key,
        account: None,
        label: label.into(),
        help: help.into(),
        step,
        min,
        max,
        unit,
    };
    let mut out: Vec<Row> = accounts
        .iter()
        .map(|a| Row {
            key: LimitKey::MaxConcurrentByAccount,
            account: Some(a.name.clone()),
            label: format!("Agents running at once, {}", a.name),
            help: format!("More wait in the queue. Now: {} running, {} queued.", a.active, a.queued),
            step: 1,
            min: 1,
            max: None,
            unit: "",
        })
        .collect();
    out.push(fixed(LimitKey::MaxDepth, "How deep agents may start agents", "Master is depth 0.", 1, 1, None, ""));
    out.push(fixed(LimitKey::FanOutApproval, "Children one parent may have open", "Starting more asks you first.", 1, 1, None, ""));
    out.push(fixed(
        LimitKey::PauseAtPercent,
        "Stop starting new agents at",
        "Usage of the 5-hour window. Running agents finish their turn; queued ones wait for the reset.",
        5,
        5,
        Some(100),
        "%",
    ));
    out.push(fixed(LimitKey::AsksPerPair, "Asks between one pair of agents", "Then the ask is refused (loop guard).", 1, 1, None, ""));
    out.push(fixed(
        LimitKey::AskTimeoutMinutes,
        "Minutes an ask waits for a reply",
        "Then it expires and the asker continues without it.",
        5,
        5,
        None,
        "",
    ));
    out.push(fixed(
        LimitKey::MaxWaitMinutes,
        "Longest an agent may wait",
        "Minutes. A longer wait is cut; one without a time ends after this long and wakes the agent.",
        10,
        1,
        None,
        "",
    ));
    out.push(fixed(LimitKey::NoteBudgetChars, "Note budget per role", "Notes above this are listed, not injected, and Optimize aims below it.", 500, 1000, None, "chars"));
    out.push(fixed(LimitKey::NoteUnreadRuns, "Runs before an unread note is stale", "A note not read for this many runs, and for the days below, is stale.", 5, 5, None, "runs"));
    out.push(fixed(LimitKey::CleanupUnreadDays, "Days before unused notes and artifacts are cleaned up", "Clean up proposes the ones not used for this long.", 1, 1, None, "days"));
    out.push(fixed(LimitKey::TrashDays, "Days to keep the trash", "Then a trashed item is deleted for good.", 5, 5, None, "days"));
    out
}

/// The value a key has when no file sets it.
fn default_value(key: LimitKey) -> f64 {
    match key {
        LimitKey::MaxDepth => 4.,
        LimitKey::MaxConcurrent | LimitKey::MaxConcurrentByAccount => 3.,
        LimitKey::FanOutApproval => 4.,
        LimitKey::PauseAtPercent => 85.,
        LimitKey::AsksPerPair => 5.,
        LimitKey::AskTimeoutMinutes => 10.,
        LimitKey::MaxWaitMinutes => 120.,
        LimitKey::NoteBudgetChars => 6000.,
        LimitKey::NoteUnreadRuns => 20.,
        LimitKey::CleanupUnreadDays => 14.,
        LimitKey::TrashDays => 30.,
    }
}

/// What one settings file sets for a key (for the account map, for one account).
fn layer_value(layer: &PartialLimits, key: LimitKey, account: Option<&str>) -> Option<f64> {
    match key {
        LimitKey::MaxDepth => layer.max_depth.map(f64::from),
        LimitKey::MaxConcurrent => layer.max_concurrent.map(f64::from),
        LimitKey::MaxConcurrentByAccount => {
            layer.max_concurrent_by_account.as_ref().and_then(|m| m.get(account?)).copied().map(f64::from)
        }
        LimitKey::FanOutApproval => layer.fan_out_approval.map(f64::from),
        LimitKey::PauseAtPercent => layer.pause_at_percent,
        LimitKey::AsksPerPair => layer.asks_per_pair.map(f64::from),
        LimitKey::AskTimeoutMinutes => layer.ask_timeout_minutes.map(f64::from),
        LimitKey::MaxWaitMinutes => layer.max_wait_minutes.map(f64::from),
        LimitKey::NoteBudgetChars => layer.note_budget_chars.map(f64::from),
        LimitKey::NoteUnreadRuns => layer.note_unread_runs.map(f64::from),
        LimitKey::CleanupUnreadDays => layer.cleanup_unread_days.map(f64::from),
        LimitKey::TrashDays => layer.trash_days.map(f64::from),
    }
}

/// The effective value of a key in the merged limits.
fn effective_value(limits: &Limits, key: LimitKey, account: Option<&str>) -> f64 {
    match key {
        LimitKey::MaxDepth => limits.max_depth.into(),
        LimitKey::MaxConcurrent => limits.max_concurrent.into(),
        LimitKey::MaxConcurrentByAccount => {
            account.and_then(|a| limits.max_concurrent_by_account.get(a)).copied().unwrap_or(limits.max_concurrent).into()
        }
        LimitKey::FanOutApproval => limits.fan_out_approval.into(),
        LimitKey::PauseAtPercent => limits.pause_at_percent,
        LimitKey::AsksPerPair => limits.asks_per_pair.into(),
        LimitKey::AskTimeoutMinutes => limits.ask_timeout_minutes.into(),
        LimitKey::MaxWaitMinutes => limits.max_wait_minutes.into(),
        LimitKey::NoteBudgetChars => limits.note_budget_chars.into(),
        LimitKey::NoteUnreadRuns => limits.note_unread_runs.into(),
        LimitKey::CleanupUnreadDays => limits.cleanup_unread_days.into(),
        LimitKey::TrashDays => limits.trash_days.into(),
    }
}

/// The value a row shows. Global: the defaults with the global file on top. Project: the
/// effective limits. An account row falls back to the plain concurrency limit.
pub fn value_for(scope: Scope, row: &Row, limits: &Limits, layers: &LimitLayers) -> f64 {
    let account = row.account.as_deref();
    match scope {
        Scope::Project => effective_value(limits, row.key, account),
        Scope::Global => layer_value(&layers.global, row.key, account)
            .or_else(|| {
                (row.key == LimitKey::MaxConcurrentByAccount)
                    .then(|| layer_value(&layers.global, LimitKey::MaxConcurrent, None))
                    .flatten()
            })
            .unwrap_or_else(|| default_value(row.key)),
    }
}

/// The value after pressing + (`up`) or − on a row. A value that is not a multiple of the step
/// moves to the next multiple in that direction. The result stays within the row's bounds.
pub fn next_value(row: &Row, current: f64, up: bool) -> u32 {
    let step = f64::from(row.step);
    let stepped = if up { (current / step).floor() * step + step } else { (current / step).ceil() * step - step };
    let mut next = stepped.max(f64::from(row.min));
    if let Some(max) = row.max {
        next = next.min(f64::from(max));
    }
    next as u32
}

/// The home folder written as `~`.
pub fn shorten_home(path: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|h| h.trim_end_matches('/')).filter(|h| !h.is_empty()) else {
        return path.to_string();
    };
    match path.strip_prefix(home) {
        Some("") => "~".into(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// The plan, or "not checked yet" for an account that has not been read.
pub fn plan_text(account: &AccountState) -> Option<String> {
    match (&account.plan, account.checked) {
        (Some(plan), _) => Some(plan.clone()),
        (None, false) => Some("not checked yet".into()),
        (None, true) => None,
    }
}

/// The accounts the default-account menu offers: the configured ones, plus the current default when
/// it is not among them.
pub fn default_account_choices(accounts: &[AccountState], current: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = accounts.iter().map(|a| a.name.clone()).collect();
    if let Some(current) = current.filter(|c| !names.iter().any(|n| n == c)) {
        names.push(current.to_string());
    }
    names
}

pub const DEFAULT_ACCOUNT_NOTE: &str = "Used for agents started from now on. Agents already open keep their account.";

/// The switches of the Cleanup card, with their labels.
pub const CLEANUP_SWITCHES: [(CleanupSettingKey, &str); 3] = [
    (CleanupSettingKey::Auto, "Clean up when a run ends"),
    (CleanupSettingKey::Optimize, "Also optimize notes that are over budget (uses a small model)"),
    (CleanupSettingKey::Notify, "Notify me after an automatic cleanup"),
];

/// The switches of the Mac notifications card, with the design's labels.
pub const NOTIFICATION_SWITCHES: [(NotificationKey, &str); 5] = [
    (NotificationKey::Question, "An agent asks me a question"),
    (NotificationKey::Approval, "A tool needs my approval"),
    (NotificationKey::Gate, "A workflow reaches a gate"),
    (NotificationKey::Limit, "An account reaches its limit or is paused"),
    (NotificationKey::Run, "A run finishes or fails"),
];

/// "resets 01:10" when the reset is today, otherwise "resets Mon 14 Dec 09:00". `None` for a time that
/// cannot be read.
pub fn reset_full(resets_at: &str, now: i64) -> Option<String> {
    let at = resume_time::parse_iso(resets_at)?;
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    Some(if resume_time::is_today(now, &at) {
        format!("resets {clock}")
    } else {
        let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(at.month.clamp(1, 12) - 1) as usize];
        format!("resets {} {} {month} {clock}", resume_time::weekday_name(&at), at.day)
    })
}

/// What the project's own settings file sets for a row, if anything.
pub fn project_override(layers: &LimitLayers, row: &Row) -> Option<f64> {
    layer_value(&layers.project, row.key, row.account.as_deref())
}

/// How many agents of the account are paused.
pub fn paused_agents(agents: &[proto::AgentInfo], account: &str) -> usize {
    agents.iter().filter(|a| a.account == account && a.status == AgentStatus::Paused).count()
}

/// "6 running · 0 queued", with "· 1 paused" when agents of the account are paused.
pub fn agents_line(account: &AccountState, paused: usize) -> String {
    let mut line = format!("{} running \u{b7} {} queued", account.active, account.queued);
    if paused > 0 {
        line.push_str(&format!(" \u{b7} {paused} paused"));
    }
    line
}

/// The glyph and the word at the top right of an account card.
pub fn account_status(account: &AccountState) -> (Status, &'static str) {
    if account.paused {
        (Status::Paused, "Paused")
    } else if account.checked && !account.ok {
        (Status::Error, "Billing check failed")
    } else if !account.checked {
        (Status::Idle, "Not checked yet")
    } else {
        (Status::Running, "Active")
    }
}

/// "1 agent paused, 2 queued." for the band of a paused account.
pub fn paused_band_text(account: &AccountState, paused: usize) -> String {
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("{n} {one}") } else { format!("{n} {many}") };
    format!(
        "{}, {} queued. Metal never moves them to another account.",
        plural(paused, "agent paused", "agents paused"),
        account.queued
    )
}

// ---- worktree setup ---------------------------------------------------------------

/// The question of the notice that asks for the approval; the command follows it, in full.
pub const SETUP_ASK: &str = "This project wants to run a setup command in each new worktree:";
/// The sentence under the command, in the notice and in the Settings card.
pub const SETUP_APPROVE_NOTE: &str = "Metal runs it only after you approve exactly this command.";
/// The Settings card says it where the project file is named.
pub const SETUP_NONE: &str = "None. Add `[worktree] setup = \"...\"` to .metal/project.toml to run a command in each new worktree.";
pub const SETUP_CHANGED_NOTE: &str = "If the command in the file changes, Metal asks again.";
/// How many lines of the last output the card shows.
pub const SETUP_OUTPUT_LINES: usize = 12;

/// The command that waits for the user's approval, if there is one.
pub fn setup_to_approve(setup: &proto::WorktreeSetup) -> Option<&str> {
    setup.command.as_deref().filter(|c| !setup.approved && !c.trim().is_empty())
}

/// The key under which "Not now" is remembered. It holds the command, so a changed command asks again.
pub fn setup_dismiss_key(command: &str) -> String {
    format!("worktree-setup:{command}")
}

/// The tag of the card: whether the command may run.
pub fn setup_status(setup: &proto::WorktreeSetup) -> (&'static str, TagKind) {
    if setup.approved { ("Approved", TagKind::Success) } else { ("Needs approval", TagKind::Amber) }
}

/// How the last run went: "Last run: ok, 42 s", "Last run failed (exit 1)", "Last run timed out after 120 s".
pub fn setup_result_text(result: &proto::WorktreeSetupResult) -> String {
    let seconds = result.seconds.round().max(0.) as u64;
    let what = if result.ok {
        format!("Last run: ok, {seconds} s")
    } else if result.timed_out {
        format!("Last run timed out after {seconds} s")
    } else {
        match result.exit_code {
            Some(code) => format!("Last run failed (exit {code})"),
            None => "Last run failed".to_string(),
        }
    };
    format!("{what} \u{b7} {}", result.agent)
}

/// The last `max` lines of the output, without the empty lines at the end.
pub fn setup_output_tail(output: &str, max: usize) -> Vec<String> {
    let lines: Vec<&str> = output.trim_end().lines().collect();
    lines[lines.len().saturating_sub(max)..].iter().map(|l| l.trim_end().to_string()).collect()
}

/// The banner of the billing guard on the Accounts tab: the kind and the text.
pub fn guard_notice(state: &Guard) -> (NoticeKind, String) {
    match state {
        Guard::Checking => (NoticeKind::Info, "Billing guard: checking. Each account is read once; agents start when it has passed.".into()),
        Guard::Passed(_) => (
            NoticeKind::Success,
            "Billing guard: passed. Every agent's session reports a subscription login and no API key. This check is always on; an agent that fails it never starts.".into(),
        ),
        Guard::Failed(list) => {
            let which: Vec<String> = list.iter().map(|(name, why)| format!("{name}: {why}")).collect();
            let names: Vec<String> = list.iter().map(|(n, _)| n.clone()).collect();
            (
                NoticeKind::Error,
                format!("Billing guard: failed on {}. Its agents stay queued until the cause is gone ({}).", names_list(&names), which.join("; ")),
            )
        }
    }
}

const NO_BUNDLE_NOTE: &str = "Notifications need the app bundle. Build it with scripts/bundle.sh and start Metal with: open target/Metal.app --args <project folder>";

/// The usage bars of an account: window, bar, percent and reset time. A paused account (and a window
/// at 100%) draws in violet.
pub(super) fn usage_rows(account: &AccountState, now: i64, cx: &App) -> Vec<AnyElement> {
    let t = tokens(cx);
    let mono = mono_font(cx);
    let color = if account.paused { t.vio } else { t.ac };
    account
        .usage
        .iter()
        .map(|u| {
            let fraction = (u.percent / 100.).clamp(0., 1.) as f32;
            let fill = if u.percent >= 100. { t.vio } else { color };
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_none().w(px(52.)).text_size(px(12.)).text_color(t.mu).child(window_label(&u.kind)))
                .child(div().flex_1().min_w_0().child(bar(fraction, fill, 6., cx)))
                .child(div().flex_none().w(px(38.)).text_right().font_family(mono.clone()).text_size(px(12.)).text_color(t.tx).child(format!("{:.0}%", u.percent)))
                .child(
                    div()
                        .flex_none()
                        .w(px(150.))
                        .text_size(px(11.5))
                        .text_color(t.mu)
                        .truncate()
                        .child(u.resets_at.as_deref().and_then(|r| reset_full(r, now)).unwrap_or_default()),
                )
                .into_any_element()
        })
        .collect()
}

/// The design's pick for how wide the screen must be to put the Limits and Notifications cards side by side.
const SIDE_BY_SIDE_FROM: f32 = 1280.;

impl AppView {
    /// Picks the default account of the project; `project.updated` shows it.
    fn set_default_account(&mut self, account: String, cx: &mut Context<Self>) {
        self.settings_error = None;
        if self.default_account.as_deref() != Some(account.as_str()) {
            self.account_pending = self.request(Command::ProjectAccountSet { account });
        }
        cx.notify();
    }

    /// Approves the setup command the app shows. The sidecar refuses when the file changed since; the
    /// error then shows as the notice of any failed request.
    pub(super) fn approve_worktree_setup(&mut self, command: String, cx: &mut Context<Self>) {
        self.request(Command::WorktreeSetupApprove { command });
        cx.notify();
    }

    fn set_limit(&mut self, scope: Scope, key: LimitKey, account: Option<String>, value: Option<u32>, cx: &mut Context<Self>) {
        self.request(Command::LimitsSet { scope: scope.proto(), key, account, value: value.map(|v| Number::from(u64::from(v))) });
        cx.notify();
    }

    /// One account: name, plan and state; the pause band; folder, billing check and agents; usage bars.
    pub(super) fn render_account_card(&self, account: &AccountState, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let home = std::env::var("HOME").ok();
        let mono = mono_font(cx);
        let paused = paused_agents(&self.agents, &account.name);
        let (status, word) = account_status(account);
        let name = account.name.clone();

        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().truncate().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(account.name.clone()))
            .children(plan_text(account).filter(|_| account.plan.is_some()).map(|plan| tag(format!("Claude {plan}"), TagKind::Neutral, None, cx)))
            .child(div().flex_1())
            .child(glyph(status, 14., cx))
            .child(div().flex_none().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.status(status)).child(word));

        let band = account.paused.then(|| {
            let countdown = account.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now));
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
                        .children(countdown.map(|(count, tip)| {
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(8.))
                                .child(div().font_family(mono.clone()).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.vio).child(count))
                                .child(div().text_size(px(11.)).text_color(t.mu).child(tip))
                        }))
                        .child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(t.tx2).child(match &account.pause_reason {
                            Some(reason) => format!("{}. {}", reason.trim_end_matches('.'), paused_band_text(account, paused)),
                            None => paused_band_text(account, paused),
                        })),
                )
                .child(
                    Btn::new(SharedString::from(format!("settings-resume-{}", account.name)), "Resume now")
                        .icon("play")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.resume_account(name.clone(), cx))),
                )
        });

        let billing = if !account.checked {
            div().text_color(t.mu).child("Not checked yet").into_any_element()
        } else if account.ok {
            div().flex().items_center().gap(px(6.)).child(icon("shield-check", 14., t.add)).child("Passed \u{b7} subscription login, no API key").into_any_element()
        } else {
            div().flex().items_center().gap(px(6.)).text_color(t.red).child(icon("shield-alert", 14., t.red)).child(account.problem.clone().unwrap_or_else(|| "The billing check failed.".into())).into_any_element()
        };
        let facts = crate::ui::KvList::new()
            .label_width(110.)
            .row("Config folder", div().font_family(mono.clone()).text_size(px(12.)).truncate().child(shorten_home(&account.config_dir, home.as_deref())))
            .row("Billing check", billing)
            .row("Agents", agents_line(account, paused));

        let bars = usage_rows(account, now, cx);

        card(cx)
            .px(px(18.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_1()
            .min_w(px(340.))
            .when(account.paused, |c| c.border_color(t.vio_line))
            .child(head)
            .children(band)
            .child(facts)
            .children(bars)
            .into_any_element()
    }

    /// The three cleanup switches. Optimize and Notify are disabled while Auto is off.
    fn render_cleanup_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let auto = self.cleanup_settings.auto;
        let switches: Vec<AnyElement> = CLEANUP_SWITCHES
            .iter()
            .map(|(key, label)| {
                let key = *key;
                let view = view.clone();
                div()
                    .py(px(7.))
                    .child(
                        Switch::new(("cleanup-switch", key as usize), self.cleanup_settings.get(key))
                            .label(*label)
                            .disabled(!auto && key != CleanupSettingKey::Auto)
                            .on_change(move |value, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.request(Command::CleanupSettingsSet { key, value });
                                    cx.notify();
                                });
                            }),
                    )
                    .into_any_element()
            })
            .collect();
        card(cx)
            .px(px(18.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Cleanup"))
            .child(div().flex().flex_col().children(switches))
            .into_any_element()
    }

    /// The Mac notification switches with their preview. A switch changes when `notifications.updated` arrives.
    fn render_notifications_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let switches: Vec<AnyElement> = NOTIFICATION_SWITCHES
            .iter()
            .map(|(key, label)| {
                let key = *key;
                let view = view.clone();
                div()
                    .py(px(7.))
                    .child(Switch::new(("notify", key as usize), self.notifications.get(key)).label(*label).on_change(move |value, _, cx| {
                        view.update(cx, |this, cx| {
                            this.request(Command::NotificationsSet { key, value });
                            cx.notify();
                        });
                    }))
                    .into_any_element()
            })
            .collect();
        let project = self.project_name();
        card(cx)
            .px(px(18.))
            .py(px(16.))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(300.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Mac notifications"))
                    .child(div().text_size(px(12.)).text_color(t.mu).child("Only when the window isn't in front. Clicking one opens the item.")),
            )
            .child(div().flex().flex_col().children(switches))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line2)
                    .bg(t.s2)
                    .child(div().flex().items_center().justify_center().size(px(30.)).rounded(px(8.)).bg(t.s1).child(icon("bot", 16., t.ac)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(format!("Metal \u{b7} {project}")))
                            .child(div().text_size(px(12.)).text_color(t.tx2).truncate().child("Leader #1 asks: Requests without an API key: per IP, or 401?"))
                            .child(div().text_size(px(11.)).text_color(t.fa).child("now \u{b7} click to answer \u{b7} preview")),
                    ),
            )
            .when(!notify::in_bundle(), |c| c.child(div().text_size(px(11.5)).line_height(relative(1.4)).text_color(t.mu).child(NO_BUNDLE_NOTE)))
            .into_any_element()
    }

    /// One row of the Limits table: the label, the global stepper, and the project override.
    fn render_limit_row(&self, row: &Row, ix: usize, last: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let global = value_for(Scope::Global, row, &self.limits, &self.limit_layers);
        let over = project_override(&self.limit_layers, row);
        let max = row.max.map_or(999, i64::from);
        let min = i64::from(row.min);
        let stepper = |id: (&'static str, usize), value: f64, scope: Scope, view: Entity<AppView>, row: &Row| {
            let row = row.clone();
            Stepper::new(id, value.round() as i64).range(min, max).step(i64::from(row.step)).suffix(row.unit).on_change(move |new, _, cx| {
                let row = row.clone();
                view.update(cx, |this, cx| {
                    let current = match scope {
                        Scope::Global => value_for(Scope::Global, &row, &this.limits, &this.limit_layers),
                        Scope::Project => project_override(&this.limit_layers, &row).unwrap_or(value_for(Scope::Global, &row, &this.limits, &this.limit_layers)),
                    };
                    let next = next_value(&row, current, new as f64 > current);
                    if f64::from(next) != current {
                        this.set_limit(scope, row.key, row.account.clone(), Some(next), cx);
                    }
                });
            })
        };
        let global_cell = div().flex_none().w(px(170.)).child(stepper(("limit-global", ix), global, Scope::Global, view.clone(), row));

        let project_cell = {
            let toggle_row = row.clone();
            let toggle_view = view.clone();
            let switch = Switch::new(("limit-override", ix), over.is_some()).disabled(!self.has_project).on_change(move |on, _, cx| {
                let row = toggle_row.clone();
                toggle_view.update(cx, |this, cx| {
                    let value = on.then(|| value_for(Scope::Global, &row, &this.limits, &this.limit_layers).round() as u32);
                    this.set_limit(Scope::Project, row.key, row.account.clone(), value, cx);
                });
            });
            let cell = div().flex().flex_none().items_center().gap(px(10.)).w(px(250.)).child(switch);
            match over {
                Some(value) => cell.child(stepper(("limit-project", ix), value, Scope::Project, view.clone(), row)),
                None => cell.child(div().text_size(px(12.)).text_color(t.mu).child(if self.has_project { "Uses global" } else { "No project open" })),
            }
        };

        div()
            .id(("limit", ix))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(11.))
            .when(!last, |r| r.border_b_1().border_color(t.line))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(div().text_size(px(12.5)).text_color(t.tx).child(row.label.clone()))
                    .child(div().text_size(px(11.5)).line_height(relative(1.35)).text_color(t.mu).child(row.help.clone())),
            )
            .child(global_cell)
            .child(project_cell)
            .into_any_element()
    }

    fn render_limits_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let project = self.project_name();
        let limit_rows = rows(&self.accounts);
        let count = limit_rows.len();
        let rows: Vec<AnyElement> = limit_rows.iter().enumerate().map(|(ix, row)| self.render_limit_row(row, ix, ix + 1 == count, cx)).collect();
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(8.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fa)
            .child(div().flex_1().child("LIMIT"))
            .child(div().flex_none().w(px(170.)).child("GLOBAL"))
            .child(div().flex_none().w(px(250.)).truncate().child(if self.has_project { format!("THIS PROJECT ({})", project.to_uppercase()) } else { "THIS PROJECT".to_string() }));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(520.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.line)
            .bg(t.s1)
            .child(header)
            .children(rows)
            .into_any_element()
    }

    fn render_default_account_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let choices = default_account_choices(&self.accounts, self.default_account.as_deref());
        let current = self.default_account.clone();
        let shown = current.clone().unwrap_or_else(|| "none".into());
        let select = Select::new("default-account", shown).width(180.).menu(move || {
            choices
                .iter()
                .map(|name| {
                    let (view, picked) = (view.clone(), name.clone());
                    MenuEntry::item(MenuOption::new(name.clone()).checked(current.as_deref() == Some(name.as_str())).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.set_default_account(picked.clone(), cx));
                    }))
                })
                .collect()
        });
        card(cx)
            .px(px(18.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_1()
            .min_w(px(340.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(format!("Default account for {}", self.project_name())))
                            .child(div().text_size(px(12.)).text_color(t.mu).child("Agents use it unless their role names another account.")),
                    )
                    .child(select),
            )
            .children(self.settings_error.clone().map(|e| div().text_size(px(11.5)).text_color(t.red).child(e)))
            .child(div().text_size(px(11.5)).text_color(t.mu).child(DEFAULT_ACCOUNT_NOTE))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(12.))
                    .child(div().flex_none().w(px(170.)).text_color(t.mu).child("When an account reaches its limit"))
                    .child(div().flex_1().text_color(t.tx2).child("Pause its agents and tell me. Never switch account.")),
            )
            .into_any_element()
    }

    /// "Worktree setup": the command of `.metal/project.toml`, whether it is approved and how it last ran.
    fn render_worktree_setup_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let setup = self.worktree_setup.as_ref();
        let command = setup.and_then(|s| s.command.as_deref().map(|c| (s, c)));
        let mut body = card(cx).px(px(18.)).py(px(14.)).flex().flex_col().gap(px(8.)).flex_1().min_w(px(340.)).max_w(px(760.));
        let mut head = div().flex().items_center().gap(px(10.)).child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Worktree setup"));
        if let Some((setup, _)) = command {
            let (label, kind) = setup_status(setup);
            head = head.child(tag(label, kind, None, cx));
        }
        body = body.child(head);
        let Some((setup, command)) = command else {
            return body.child(div().text_size(px(12.)).text_color(t.mu).child(SETUP_NONE)).into_any_element();
        };
        body = body
            .child(div().rounded(px(6.)).bg(t.s2).px(px(8.)).py(px(5.)).font_family(mono.clone()).text_size(px(12.)).text_color(t.tx).child(command.to_string()))
            .child(div().text_size(px(12.)).text_color(t.mu).child(format!("Runs in each new worktree. {SETUP_APPROVE_NOTE} {SETUP_CHANGED_NOTE}")));
        if !setup.approved {
            let approve = command.to_string();
            body = body.child(div().flex().child(
                Btn::new("settings-setup-approve", "Approve").size(BtnSize::Small).icon("check").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.approve_worktree_setup(approve.clone(), cx))),
            ));
        }
        if let Some(result) = &setup.last_result {
            let tail = setup_output_tail(&result.output, SETUP_OUTPUT_LINES);
            let tone = if result.ok { t.tx2 } else { t.red };
            body = body.child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(tone).child(setup_result_text(result)));
            if !tail.is_empty() {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.line)
                        .px(px(8.))
                        .py(px(5.))
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(t.tx2)
                        .children(tail.into_iter().map(|line| div().min_h(px(15.)).child(if line.is_empty() { " ".to_string() } else { line }))),
                );
            }
        }
        body.into_any_element()
    }

    fn render_guard_states_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let state = |status: Status, word: &'static str, cx: &App| {
            div().flex().items_center().gap(px(6.)).child(glyph(status, 14., cx)).child(div().text_size(px(12.)).text_color(t.tx2).child(word))
        };
        card(cx)
            .px(px(18.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_w(px(340.))
            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Billing guard states"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.))
                    .child(state(Status::Starting, "Checking", cx))
                    .child(state(Status::Running, "Passed", cx))
                    .child(state(Status::Error, "An account failed", cx)),
            )
            .child(div().text_size(px(12.)).line_height(relative(1.45)).text_color(t.mu).child(
                "When an account fails, its agents stay queued, the sidebar shield turns red, and a notice names the account and the reason, for example \"work: ANTHROPIC_API_KEY is set in ~/.zshrc\".",
            ))
            .into_any_element()
    }

    fn render_accounts_tab(&self, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (kind, text) = guard_notice(&guard(&self.accounts));
        let accounts: Vec<AnyElement> = self.accounts.iter().map(|a| self.render_account_card(a, cx)).collect();
        let mut out = vec![Notice::new("guard-notice", kind, text).into_any_element()];
        if accounts.is_empty() {
            out.push(
                crate::ui::components::empty_state(
                    "user",
                    "No accounts yet",
                    "Accounts come from the Claude config folders Metal finds. Each one appears here with its plan, its billing check and how much of its limits is used.",
                    None,
                    cx,
                )
                .into_any_element(),
            );
        } else {
            out.push(div().flex().flex_wrap().gap(px(14.)).when(narrow, |d| d.flex_nowrap().flex_col()).children(accounts).into_any_element());
        }
        if self.has_project {
            out.push(div().flex().flex_wrap().gap(px(14.)).child(self.render_default_account_card(cx)).child(self.render_guard_states_card(cx)).into_any_element());
            out.push(div().flex().child(self.render_worktree_setup_card(cx)).into_any_element());
        } else {
            out.push(div().flex().flex_wrap().gap(px(14.)).child(self.render_guard_states_card(cx)).into_any_element());
        }
        out
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let tab = super::screen_state::with(cx, |s| s.settings_tab);
        let narrow = is_narrow(self.shell.window_width);
        let mut spec = HeaderSpec::new();
        for candidate in SettingsTab::ALL {
            spec = spec.tab(
                HeaderTab::new(("settings-tab", candidate as usize), candidate.label(), tab == candidate).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    super::screen_state::with(cx, |s| s.settings_tab = candidate);
                    cx.notify();
                })),
            );
        }
        declare_header(cx, spec);

        let wide = self.shell.window_width >= SIDE_BY_SIDE_FROM;
        let body: Vec<AnyElement> = match tab {
            SettingsTab::Accounts => self.render_accounts_tab(narrow, cx),
            SettingsTab::Limits => vec![
                Notice::new("limits-note", NoticeKind::Info, "Changes apply immediately to new agents and asks. Running agents keep the limits they started with.").into_any_element(),
                div()
                    .flex()
                    .gap(px(14.))
                    .items_start()
                    .when(!wide, |d| d.flex_col().items_stretch())
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(14.)).child(self.render_limits_card(cx)).child(self.render_cleanup_card(cx)))
                    .child(div().flex().flex_col().when(wide, |d| d.w(px(340.))).child(self.render_notifications_card(cx)))
                    .into_any_element(),
            ],
            SettingsTab::Notifications => vec![div().flex().max_w(px(560.)).child(self.render_notifications_card(cx)).into_any_element()],
        };
        div()
            .id("settings")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle(format!("settings:{tab:?}")))
            .bg(t.bg)
            .child(div().flex().flex_col().gap(px(14.)).px(px(18.)).py(px(16.)).children(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        CLEANUP_SWITCHES, DEFAULT_ACCOUNT_NOTE, NOTIFICATION_SWITCHES, Row, SETUP_ASK, SETUP_NONE, Scope, SettingsTab, account_status, agents_line, default_account_choices, guard_notice,
        next_value, paused_agents, paused_band_text, plan_text, project_override, reset_full, rows, setup_dismiss_key, setup_output_tail, setup_result_text, setup_status,
        setup_to_approve, shorten_home, value_for,
    };
    use crate::ui::components::NoticeKind;
    use crate::ui::glyph::Status;
    use super::super::shell::Guard;
    use metal_protocol::{AccountState, LimitKey, LimitLayers, Limits, PartialLimits};
    use std::collections::BTreeMap;

    fn setup(approved: bool) -> metal_protocol::WorktreeSetup {
        metal_protocol::WorktreeSetup { command: Some("bun install --frozen-lockfile".into()), approved, last_result: None }
    }

    fn result(ok: bool, timed_out: bool, exit_code: Option<i32>) -> metal_protocol::WorktreeSetupResult {
        metal_protocol::WorktreeSetupResult {
            branch: "metal/run-6/developer-4".into(),
            agent: "Developer #4".into(),
            ok,
            timed_out,
            exit_code,
            output: "a\nb\n".into(),
            seconds: 41.6,
            at: "2026-12-07T14:00:00.000+01:00".into(),
        }
    }

    #[test]
    fn only_a_command_that_is_not_approved_asks_for_approval() {
        assert_eq!(setup_to_approve(&setup(false)), Some("bun install --frozen-lockfile"));
        assert_eq!(setup_to_approve(&setup(true)), None);
        let mut none = setup(false);
        none.command = None;
        assert_eq!(setup_to_approve(&none), None);
        assert!(SETUP_ASK.ends_with(':') && SETUP_NONE.contains(".metal/project.toml"));
        assert_eq!(setup_status(&setup(true)), ("Approved", crate::ui::components::TagKind::Success));
        assert_eq!(setup_status(&setup(false)).0, "Needs approval");
    }

    #[test]
    fn not_now_is_remembered_per_command() {
        assert_ne!(setup_dismiss_key("bun install"), setup_dismiss_key("bun install --frozen-lockfile"));
        assert!(setup_dismiss_key("bun install").contains("bun install"));
    }

    #[test]
    fn the_last_run_says_how_it_went() {
        assert_eq!(setup_result_text(&result(true, false, Some(0))), "Last run: ok, 42 s \u{b7} Developer #4");
        assert_eq!(setup_result_text(&result(false, false, Some(1))), "Last run failed (exit 1) \u{b7} Developer #4");
        assert_eq!(setup_result_text(&result(false, true, None)), "Last run timed out after 42 s \u{b7} Developer #4");
        assert_eq!(setup_result_text(&result(false, false, None)), "Last run failed \u{b7} Developer #4");
    }

    #[test]
    fn the_output_shows_its_last_lines_only() {
        let output = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join("\n") + "\n\n";
        let tail = setup_output_tail(&output, 12);
        assert_eq!((tail.len(), tail[0].as_str(), tail[11].as_str()), (12, "9", "20"));
        assert_eq!(setup_output_tail("one\ntwo", 12), ["one", "two"]);
        assert!(setup_output_tail("", 12).is_empty());
    }

    fn limits() -> Limits {
        Limits {
            max_depth: 6,
            max_concurrent: 3,
            max_concurrent_by_account: BTreeMap::from([("work".to_string(), 2)]),
            fan_out_approval: 4,
            pause_at_percent: 90.,
            asks_per_pair: 5,
            ask_timeout_minutes: 15,
            max_wait_minutes: 120,
            note_budget_chars: 6000,
            note_unread_runs: 20,
            cleanup_unread_days: 14,
            trash_days: 30,
        }
    }

    fn account(name: &str) -> AccountState {
        AccountState {
            name: name.into(),
            config_dir: "/Users/me/.claude".into(),
            plan: None,
            ok: true,
            checked: false,
            problem: None,
            usage: vec![],
            paused: false,
            pause_reason: None,
            resumes_at: None,
            active: 3,
            queued: 1,
        }
    }

    fn find(rows: &[Row], key: LimitKey, account: Option<&str>) -> Row {
        rows.iter().find(|r| r.key == key && r.account.as_deref() == account).cloned().unwrap()
    }

    #[test]
    fn the_default_account_menu_lists_the_accounts_and_keeps_an_unknown_current() {
        let accounts = [account("work"), account("personal")];
        assert_eq!(default_account_choices(&accounts, Some("work")), ["work", "personal"]);
        assert_eq!(default_account_choices(&accounts, None), ["work", "personal"]);
        assert_eq!(default_account_choices(&accounts, Some("old")), ["work", "personal", "old"]);
        assert!(default_account_choices(&[], None).is_empty());
        assert!(DEFAULT_ACCOUNT_NOTE.contains("keep their account"));
    }

    #[test]
    fn rows_list_accounts_first_with_their_help() {
        let all = rows(&[account("work"), account("personal")]);
        assert_eq!(all.len(), 12);
        assert_eq!(all[0].label, "Agents running at once, work");
        assert_eq!(all[0].help, "More wait in the queue. Now: 3 running, 1 queued.");
        assert_eq!(all[1].account.as_deref(), Some("personal"));
        let pause = find(&all, LimitKey::PauseAtPercent, None);
        assert_eq!((pause.step, pause.min, pause.max, pause.unit), (5, 5, Some(100), "%"));
        let timeout = find(&all, LimitKey::AskTimeoutMinutes, None);
        assert_eq!((timeout.step, timeout.min, timeout.max), (5, 5, None));
        let wait = find(&all, LimitKey::MaxWaitMinutes, None);
        assert_eq!((wait.step, wait.min, wait.max), (10, 1, None));
        assert_eq!(rows(&[]).len(), 10);
    }

    #[test]
    fn global_value_is_defaults_with_the_global_layer() {
        let all = rows(&[account("work"), account("personal")]);
        let layers = LimitLayers {
            global: PartialLimits {
                max_depth: Some(2),
                max_concurrent: Some(5),
                max_concurrent_by_account: Some(BTreeMap::from([("work".to_string(), 1)])),
                ..Default::default()
            },
            project: PartialLimits { max_depth: Some(9), ..Default::default() },
        };
        let v = |key, acc| value_for(Scope::Global, &find(&all, key, acc), &limits(), &layers);
        assert_eq!(v(LimitKey::MaxDepth, None), 2.);
        assert_eq!(v(LimitKey::PauseAtPercent, None), 85.); // default, not the effective 90
        assert_eq!(v(LimitKey::AsksPerPair, None), 5.);
        assert_eq!(v(LimitKey::AskTimeoutMinutes, None), 10.);
        assert_eq!(v(LimitKey::FanOutApproval, None), 4.);
        assert_eq!(v(LimitKey::MaxConcurrentByAccount, Some("work")), 1.);
        assert_eq!(v(LimitKey::MaxConcurrentByAccount, Some("personal")), 5.); // falls back to maxConcurrent
        let empty = LimitLayers::default();
        assert_eq!(value_for(Scope::Global, &find(&all, LimitKey::MaxConcurrentByAccount, Some("personal")), &limits(), &empty), 3.);
    }

    #[test]
    fn project_value_is_the_effective_limit() {
        let all = rows(&[account("work"), account("personal")]);
        let layers = LimitLayers::default();
        let v = |key, acc| value_for(Scope::Project, &find(&all, key, acc), &limits(), &layers);
        assert_eq!(v(LimitKey::MaxDepth, None), 6.);
        assert_eq!(v(LimitKey::PauseAtPercent, None), 90.);
        assert_eq!(v(LimitKey::AskTimeoutMinutes, None), 15.);
        assert_eq!(v(LimitKey::MaxConcurrentByAccount, Some("work")), 2.);
        assert_eq!(v(LimitKey::MaxConcurrentByAccount, Some("personal")), 3.);
    }

    #[test]
    fn stepping_moves_to_the_next_multiple_and_respects_bounds() {
        let all = rows(&[]);
        let depth = find(&all, LimitKey::MaxDepth, None);
        let pause = find(&all, LimitKey::PauseAtPercent, None);
        let timeout = find(&all, LimitKey::AskTimeoutMinutes, None);
        assert_eq!(next_value(&depth, 4., true), 5);
        assert_eq!(next_value(&depth, 1., false), 1);
        assert_eq!(next_value(&pause, 85., true), 90);
        assert_eq!(next_value(&pause, 85., false), 80);
        assert_eq!(next_value(&pause, 87.5, true), 90);
        assert_eq!(next_value(&pause, 87.5, false), 85);
        assert_eq!(next_value(&pause, 100., true), 100);
        assert_eq!(next_value(&pause, 5., false), 5);
        assert_eq!(next_value(&timeout, 12., true), 15);
        assert_eq!(next_value(&timeout, 12., false), 10);
        assert_eq!(next_value(&timeout, 3., false), 5);
    }

    #[test]
    fn notification_switches_cover_every_key_once() {
        use metal_protocol::NotificationKey::*;
        let keys: Vec<_> = NOTIFICATION_SWITCHES.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, vec![Question, Approval, Gate, Limit, Run]);
        assert_eq!(NOTIFICATION_SWITCHES[3].1, "An account reaches its limit or is paused");
    }

    #[test]
    fn home_is_shortened() {
        assert_eq!(shorten_home("/Users/me/.claude", Some("/Users/me")), "~/.claude");
        assert_eq!(shorten_home("/Users/me", Some("/Users/me/")), "~");
        assert_eq!(shorten_home("/Users/mel/.claude", Some("/Users/me")), "/Users/mel/.claude");
        assert_eq!(shorten_home("/opt/x", None), "/opt/x");
    }

    #[test]
    fn account_text() {
        let mut a = account("work");
        assert_eq!(plan_text(&a).as_deref(), Some("not checked yet"));
        a.plan = Some("Max".into());
        assert_eq!(plan_text(&a).as_deref(), Some("Max"));
    }

    #[test]
    fn the_design_wording_labels_the_limits() {
        let all = rows(&[]);
        assert_eq!(find(&all, LimitKey::MaxDepth, None).label, "How deep agents may start agents");
        assert_eq!(find(&all, LimitKey::FanOutApproval, None).label, "Children one parent may have open");
        assert_eq!(find(&all, LimitKey::PauseAtPercent, None).label, "Stop starting new agents at");
        assert_eq!(find(&all, LimitKey::AsksPerPair, None).help, "Then the ask is refused (loop guard).");
    }

    #[test]
    fn a_full_reset_names_the_day_unless_it_is_today() {
        // 2026-12-07T15:20:00Z, a Monday
        let now = 1_796_656_800;
        assert_eq!(reset_full("2026-12-07T17:05:00.000+01:00", now), Some("resets 17:05".into()));
        assert_eq!(reset_full("2026-12-14T09:00:00.000+01:00", now), Some("resets Mon 14 Dec 09:00".into()));
        assert_eq!(reset_full("someday", now), None);
    }

    #[test]
    fn the_project_override_is_what_the_project_file_sets() {
        let all = rows(&[account("work")]);
        let layers = LimitLayers {
            global: PartialLimits { max_depth: Some(2), ..Default::default() },
            project: PartialLimits { pause_at_percent: Some(80.), max_concurrent_by_account: Some(BTreeMap::from([("work".to_string(), 8)])), ..Default::default() },
        };
        assert_eq!(project_override(&layers, &find(&all, LimitKey::PauseAtPercent, None)), Some(80.));
        assert_eq!(project_override(&layers, &find(&all, LimitKey::MaxConcurrentByAccount, Some("work"))), Some(8.));
        assert_eq!(project_override(&layers, &find(&all, LimitKey::MaxDepth, None)), None);
    }

    #[test]
    fn an_account_says_how_it_stands() {
        let mut a = account("work");
        assert_eq!(account_status(&a), (Status::Idle, "Not checked yet"));
        a.checked = true;
        assert_eq!(account_status(&a), (Status::Running, "Active"));
        a.ok = false;
        assert_eq!(account_status(&a), (Status::Error, "Billing check failed"));
        a.paused = true;
        assert_eq!(account_status(&a), (Status::Paused, "Paused"));
        assert_eq!(agents_line(&a, 0), "3 running \u{b7} 1 queued");
        assert_eq!(agents_line(&a, 2), "3 running \u{b7} 1 queued \u{b7} 2 paused");
        assert_eq!(paused_band_text(&a, 1), "1 agent paused, 1 queued. Metal never moves them to another account.");
        assert_eq!(paused_band_text(&a, 2), "2 agents paused, 1 queued. Metal never moves them to another account.");
        assert_eq!(paused_agents(&[], "work"), 0);
    }

    #[test]
    fn the_billing_guard_banner_follows_the_check() {
        assert_eq!(guard_notice(&Guard::Checking).0, NoticeKind::Info);
        let (kind, text) = guard_notice(&Guard::Passed(vec!["personal".into()]));
        assert_eq!(kind, NoticeKind::Success);
        assert!(text.starts_with("Billing guard: passed."));
        let (kind, text) = guard_notice(&Guard::Failed(vec![("work".into(), "ANTHROPIC_API_KEY is set".into())]));
        assert_eq!(kind, NoticeKind::Error);
        assert!(text.contains("work: ANTHROPIC_API_KEY is set"), "{text}");
    }

    #[test]
    fn cleanup_switches_cover_every_key_once() {
        use metal_protocol::CleanupSettingKey::*;
        let keys: Vec<_> = CLEANUP_SWITCHES.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, vec![Auto, Optimize, Notify]);
        assert_eq!(CLEANUP_SWITCHES[0].1, "Clean up when a run ends");
    }

    #[test]
    fn the_tabs_are_accounts_limits_notifications() {
        assert_eq!(SettingsTab::default(), SettingsTab::Accounts);
        assert_eq!(SettingsTab::ALL.map(SettingsTab::label), ["Accounts", "Limits", "Notifications"]);
    }
}
