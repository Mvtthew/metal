//! The Settings screen: accounts and usage, the project's defaults and the limits. The pure parts
//! come first and are unit tested.

use serde_json::Number;

use super::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use proto::{AccountState, LimitKey, LimitLayers, LimitScope, Limits, NotificationKey, PartialLimits};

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
            help: format!("More spawns wait in the queue. Now: {} running, {} queued.", a.active, a.queued),
            step: 1,
            min: 1,
            max: None,
            unit: "",
        })
        .collect();
    out.push(fixed(LimitKey::MaxDepth, "Spawn depth", "How many levels below Master an agent may be.", 1, 1, None, ""));
    out.push(fixed(LimitKey::FanOutApproval, "Spawns at once without approval", "A larger request goes to your inbox first.", 1, 1, None, ""));
    out.push(fixed(
        LimitKey::PauseAtPercent,
        "Pause new spawns at usage",
        "Running agents finish their turn; queued ones wait for the reset.",
        5,
        5,
        Some(100),
        "%",
    ));
    out.push(fixed(LimitKey::AsksPerPair, "Asks between one pair of agents", "Stops two agents from asking each other in circles.", 1, 1, None, ""));
    out.push(fixed(
        LimitKey::AskTimeoutMinutes,
        "Minutes an ask waits for a reply",
        "After that the asker is told to continue without it.",
        5,
        5,
        None,
        "",
    ));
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

pub fn at_min(row: &Row, current: f64) -> bool {
    current <= f64::from(row.min)
}

pub fn at_max(row: &Row, current: f64) -> bool {
    row.max.is_some_and(|max| current >= f64::from(max))
}

/// A value for display: whole numbers without decimals, others with one decimal at most.
pub fn format_value(value: f64, unit: &str) -> String {
    if value.fract() == 0. {
        format!("{}{unit}", value as i64)
    } else {
        format!("{}{unit}", (value * 10.).round() / 10.)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OverrideNote {
    /// Global scope, and the project file sets this key: its value, formatted.
    ProjectOverrides(String),
    /// Project scope, and the project file sets this key.
    ProjectOnly,
}

pub fn override_note(scope: Scope, row: &Row, layers: &LimitLayers) -> Option<OverrideNote> {
    let set = layer_value(&layers.project, row.key, row.account.as_deref())?;
    Some(match scope {
        Scope::Global => OverrideNote::ProjectOverrides(format_value(set, row.unit)),
        Scope::Project => OverrideNote::ProjectOnly,
    })
}

/// The label of a usage bar.
pub fn usage_label(kind: &str) -> String {
    match kind {
        "session" => "5-hour window".into(),
        "weekly_all" => "This week".into(),
        other => other.replace('_', " "),
    }
}

/// "resets 16:20" when the reset is today, otherwise "resets Thu". `None` for a time that cannot be read.
pub fn reset_text(resets_at: &str, now: i64) -> Option<String> {
    let at = resume_time::parse_iso(resets_at)?;
    Some(if resume_time::is_today(now, &at) {
        format!("resets {:02}:{:02}", at.hour, at.minute)
    } else {
        format!("resets {}", resume_time::weekday_name(&at))
    })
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

/// "3 running, 1 queued." with the default-account sentence and the pause reason where they apply.
pub fn account_note(account: &AccountState, is_default: bool, project: &str) -> String {
    let mut note = format!("{} running, {} queued.", account.active, account.queued);
    if is_default {
        note.push_str(&format!(" Default for {project}."));
    }
    if account.paused {
        if let Some(reason) = &account.pause_reason {
            note.push_str(&format!(" Paused: {}.", reason.trim_end_matches('.')));
        }
    }
    note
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

/// The switches of the Mac notifications card, with the design's labels.
pub const NOTIFICATION_SWITCHES: [(NotificationKey, &str); 5] = [
    (NotificationKey::Question, "An agent asks me a question"),
    (NotificationKey::Approval, "A tool needs my approval"),
    (NotificationKey::Gate, "A workflow reaches a gate"),
    (NotificationKey::Limit, "An account reaches its limit or is paused"),
    (NotificationKey::Run, "A run finishes or fails"),
];

const NO_BUNDLE_NOTE: &str = "Notifications need the app bundle. Build it with scripts/bundle.sh and start Metal with: open target/Metal.app --args <project folder>";

impl AppView {
    /// Picks the default account of the project; `project.updated` shows it.
    fn set_default_account(&mut self, account: String, cx: &mut Context<Self>) {
        self.settings_error = None;
        if self.default_account.as_deref() != Some(account.as_str()) {
            self.account_pending = self.request(Command::ProjectAccountSet { account });
        }
        cx.notify();
    }

    /// The card of the five Mac notification switches. A switch changes when `notifications.updated` arrives.
    fn render_notifications(&self, muted: Hsla, border: Hsla, cx: &mut Context<Self>) -> impl IntoElement {
        let switches: Vec<AnyElement> = NOTIFICATION_SWITCHES
            .iter()
            .map(|(key, label)| {
                let key = *key;
                Switch::new(("notify", key as usize))
                    .checked(self.notifications.get(key))
                    .label(*label)
                    .on_click(cx.listener(move |this, value: &bool, _, cx| {
                        this.request(Command::NotificationsSet { key, value: *value });
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_2()
            .child(
                v_flex()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Mac notifications"))
                    .child(div().text_xs().text_color(muted).child("Shown when the Metal window is not in front.")),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .children(switches)
                    .when(!notify::in_bundle(), |card| card.child(div().text_xs().text_color(muted).child(NO_BUNDLE_NOTE))),
            )
    }

    /// The value a row shows in the current scope.
    fn row_value(&self, row: &Row) -> f64 {
        value_for(self.settings_scope, row, &self.limits, &self.limit_layers)
    }

    fn set_limit(&mut self, scope: Scope, key: LimitKey, account: Option<String>, value: Option<u32>, cx: &mut Context<Self>) {
        self.request(Command::LimitsSet { scope: scope.proto(), key, account, value: value.map(|v| Number::from(u64::from(v))) });
        cx.notify();
    }

    /// Sends the next value for a row. The screen changes when `limits.updated` arrives.
    fn step_limit(&mut self, row: &Row, up: bool, cx: &mut Context<Self>) {
        let current = self.row_value(row);
        let next = next_value(row, current, up);
        if f64::from(next) != current {
            self.set_limit(self.settings_scope, row.key, row.account.clone(), Some(next), cx);
        }
    }

    /// The scope toggle shown in the toolbar.
    pub(super) fn render_settings_scope(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let project = format!("Only {}", self.project_name());
        let items = vec![
            seg_item("scope-global", "Global".into(), self.settings_scope == Scope::Global, false, cx)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.settings_scope = Scope::Global;
                    cx.notify();
                }))
                .into_any_element(),
            {
                let item = seg_item("scope-project", project, self.settings_scope == Scope::Project, !self.has_project, cx);
                if self.has_project {
                    item.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.settings_scope = Scope::Project;
                        cx.notify();
                    }))
                    .into_any_element()
                } else {
                    item.into_any_element()
                }
            },
        ];
        seg_group(items, cx)
    }

    fn render_account_card(&self, account: &AccountState, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, danger, link, fill) = (theme.border, theme.muted_foreground, theme.danger, theme.link, theme.secondary);
        let mono = theme.mono_font_family.clone();
        let home = std::env::var("HOME").ok();
        let now = resume_time::now_epoch();
        let is_default = self.default_account.as_deref() == Some(account.name.as_str());
        let bars: Vec<AnyElement> = account
            .usage
            .iter()
            .map(|u| {
                let percent = u.percent.clamp(0., 100.);
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(div().w(px(100.)).flex_none().child(usage_label(&u.kind)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(6.))
                            .rounded_full()
                            .bg(fill)
                            .overflow_hidden()
                            .child(div().h_full().w(relative(percent as f32 / 100.)).bg(link)),
                    )
                    .child(div().w(px(38.)).flex_none().text_right().child(format!("{:.0}%", u.percent)))
                    .child(
                        div()
                            .w(px(92.))
                            .flex_none()
                            .text_right()
                            .text_xs()
                            .text_color(muted)
                            .child(u.resets_at.as_deref().and_then(|t| reset_text(t, now)).unwrap_or_default()),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex()
            .p_3()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .flex_wrap()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(account.name.clone()))
                    .when_some(plan_text(account), |row, plan| row.child(div().child(plan)))
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .font_family(mono)
                            .child(shorten_home(&account.config_dir, home.as_deref())),
                    )
                    .child(div().flex_1())
                    .when(account.ok, |row| row.child(div().text_sm().child("Subscription login \u{b7} no API key")))
                    .when_some(account.problem.clone(), |row, problem| row.child(div().min_w_0().max_w_full().text_sm().text_color(danger).child(problem))),
            )
            .children(bars)
            .child(div().min_w_0().text_sm().text_color(muted).child(account_note(account, is_default, &self.project_name())))
            .into_any_element()
    }

    fn render_limit_row(&self, row: &Row, last: bool, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, link) = (theme.border, theme.muted_foreground, theme.link);
        let current = self.row_value(row);
        let note = override_note(self.settings_scope, row, &self.limit_layers);
        let (down_row, up_row, clear_row) = (row.clone(), row.clone(), row.clone());
        h_flex()
            .id(("limit", ix))
            .gap_3()
            .items_center()
            .py_2()
            .when(!last, |r| r.border_b_1().border_color(border))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().child(row.label.clone()))
                    .child(div().text_xs().text_color(muted).child(row.help.clone()))
                    .when_some(note, |col, note| {
                        col.child(match note {
                            OverrideNote::ProjectOverrides(value) => {
                                div().text_xs().text_color(muted).child(format!("This project overrides it: {value}")).into_any_element()
                            }
                            OverrideNote::ProjectOnly => h_flex()
                                .gap_2()
                                .text_xs()
                                .text_color(muted)
                                .child("Set for this project only")
                                .child(
                                    div()
                                        .id(("use-global", ix))
                                        .cursor_pointer()
                                        .text_color(link)
                                        .child("Use global")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            this.set_limit(Scope::Project, clear_row.key, clear_row.account.clone(), None, cx);
                                        })),
                                )
                                .into_any_element(),
                        })
                    }),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .flex_none()
                    .child(
                        Button::new(("limit-down", ix))
                            .small()
                            .label("\u{2212}")
                            .disabled(at_min(row, current))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.step_limit(&down_row, false, cx))),
                    )
                    .child(div().min_w(px(48.)).text_center().font_weight(FontWeight::SEMIBOLD).child(format_value(current, row.unit)))
                    .child(
                        Button::new(("limit-up", ix))
                            .small()
                            .label("+")
                            .disabled(at_max(row, current))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.step_limit(&up_row, true, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let project = self.project_name();
        let heading = |title: &'static str, sub: Option<&'static str>| {
            h_flex()
                .gap_2()
                .items_baseline()
                .flex_wrap()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .when_some(sub, |h, sub| h.child(div().text_xs().text_color(muted).child(sub)))
        };
        let cards: Vec<AnyElement> = self.accounts.iter().map(|a| self.render_account_card(a, cx)).collect();
        let limit_rows = rows(&self.accounts);
        let count = limit_rows.len();
        let limit_rows: Vec<AnyElement> =
            limit_rows.iter().enumerate().map(|(ix, row)| self.render_limit_row(row, ix + 1 == count, ix, cx)).collect();
        let default_account = self.default_account.clone().unwrap_or_else(|| "none".into());
        let choices = default_account_choices(&self.accounts, self.default_account.as_deref());
        let current = self.default_account.clone();
        let view = cx.entity();
        let danger = cx.theme().danger;
        let settings_error = self.settings_error.clone();
        let account_menu = Button::new("default-account")
            .small()
            .label(format!("{default_account} \u{25be}"))
            .dropdown_menu(move |mut menu, _, _| {
                for name in choices.clone() {
                    let view = view.clone();
                    let picked = name.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(current.as_deref() == Some(name.as_str()))
                            .on_click(move |_, _, cx| view.update(cx, |this, cx| this.set_default_account(picked.clone(), cx))),
                    );
                }
                menu
            });

        // Both columns get a definite width (`min_w_0`, `max_w_full`) so a long line wraps or
        // truncates inside its card instead of widening the column.
        let left = v_flex()
            .flex_1()
            .min_w(px(340.))
            .max_w_full()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(heading("Accounts and usage", Some("Read from each account after every turn")))
                    .children(cards)
                    .when(self.accounts.is_empty(), |c| c.child(div().text_sm().text_color(muted).child("No accounts yet.")))
                    .child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .child(markdown(
                                "billing-guard",
                                "**Billing guard is on.** An agent starts only if its session reports a subscription login and no API key.",
                            )),
                    ),
            )
            .when(self.has_project, |col| {
                col.child(
                    v_flex().gap_2().child(heading("This project", None)).child(
                        v_flex()
                            .px_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .child(
                                v_flex()
                                    .py_2()
                                    .gap_1()
                                    .border_b_1()
                                    .border_color(border)
                                    .child(
                                        h_flex()
                                            .gap_3()
                                            .items_center()
                                            .child(div().flex_1().min_w_0().child(format!("Default account for {project}")))
                                            .child(div().flex_none().child(account_menu)),
                                    )
                                    .when_some(settings_error, |col, error| col.child(div().text_xs().text_color(danger).child(error)))
                                    .child(div().text_xs().text_color(muted).child(DEFAULT_ACCOUNT_NOTE)),
                            )
                            .child(
                                h_flex()
                                    .gap_3()
                                    .py_2()
                                    .child(div().flex_1().min_w_0().child("When an account reaches its limit"))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(muted)
                                            .child("Pause its agents and tell me. Never switch account."),
                                    ),
                            ),
                    ),
                )
            })
            .child(self.render_notifications(muted, border, cx));
        let right = v_flex().flex_1().min_w(px(340.)).max_w_full().gap_2().child(heading("Limits", Some("Changes apply to the running queue at once"))).child(
            v_flex().px_3().rounded_lg().border_1().border_color(border).children(limit_rows),
        );
        div()
            .id("settings")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .child(h_flex().w_full().gap_4().items_start().flex_wrap().child(left).child(right))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::{
        NOTIFICATION_SWITCHES, DEFAULT_ACCOUNT_NOTE, OverrideNote, default_account_choices, Row, Scope, account_note, at_max, at_min, format_value, next_value, override_note, plan_text, reset_text, rows,
        shorten_home, usage_label, value_for,
    };
    use metal_protocol::{AccountState, LimitKey, LimitLayers, Limits, PartialLimits};
    use std::collections::BTreeMap;

    fn limits() -> Limits {
        Limits {
            max_depth: 6,
            max_concurrent: 3,
            max_concurrent_by_account: BTreeMap::from([("work".to_string(), 2)]),
            fan_out_approval: 4,
            pause_at_percent: 90.,
            asks_per_pair: 5,
            ask_timeout_minutes: 15,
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
        assert_eq!(all.len(), 7);
        assert_eq!(all[0].label, "Agents running at once, work");
        assert_eq!(all[0].help, "More spawns wait in the queue. Now: 3 running, 1 queued.");
        assert_eq!(all[1].account.as_deref(), Some("personal"));
        let pause = find(&all, LimitKey::PauseAtPercent, None);
        assert_eq!((pause.step, pause.min, pause.max, pause.unit), (5, 5, Some(100), "%"));
        let timeout = find(&all, LimitKey::AskTimeoutMinutes, None);
        assert_eq!((timeout.step, timeout.min, timeout.max), (5, 5, None));
        assert_eq!(rows(&[]).len(), 5);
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
        assert!(at_min(&pause, 5.) && !at_min(&pause, 10.));
        assert!(at_max(&pause, 100.) && !at_max(&pause, 95.));
        assert!(!at_max(&depth, 1000.));
    }

    #[test]
    fn values_are_formatted_without_noise() {
        assert_eq!(format_value(85., "%"), "85%");
        assert_eq!(format_value(87.5, "%"), "87.5%");
        assert_eq!(format_value(4., ""), "4");
        assert_eq!(format_value(87.25, "%"), "87.3%");
    }

    #[test]
    fn override_notes_depend_on_the_scope() {
        let all = rows(&[account("work")]);
        let layers = LimitLayers {
            global: PartialLimits::default(),
            project: PartialLimits {
                pause_at_percent: Some(70.),
                max_concurrent_by_account: Some(BTreeMap::from([("work".to_string(), 2)])),
                ..Default::default()
            },
        };
        let pause = find(&all, LimitKey::PauseAtPercent, None);
        let depth = find(&all, LimitKey::MaxDepth, None);
        let work = find(&all, LimitKey::MaxConcurrentByAccount, Some("work"));
        assert_eq!(override_note(Scope::Global, &pause, &layers), Some(OverrideNote::ProjectOverrides("70%".into())));
        assert_eq!(override_note(Scope::Project, &pause, &layers), Some(OverrideNote::ProjectOnly));
        assert_eq!(override_note(Scope::Global, &work, &layers), Some(OverrideNote::ProjectOverrides("2".into())));
        assert_eq!(override_note(Scope::Global, &depth, &layers), None);
        assert_eq!(override_note(Scope::Project, &depth, &layers), None);
    }

    #[test]
    fn notification_switches_cover_every_key_once() {
        use metal_protocol::NotificationKey::*;
        let keys: Vec<_> = NOTIFICATION_SWITCHES.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, vec![Question, Approval, Gate, Limit, Run]);
        assert_eq!(NOTIFICATION_SWITCHES[3].1, "An account reaches its limit or is paused");
    }

    #[test]
    fn usage_labels() {
        assert_eq!(usage_label("session"), "5-hour window");
        assert_eq!(usage_label("weekly_all"), "This week");
        assert_eq!(usage_label("weekly_opus"), "weekly opus");
    }

    #[test]
    fn reset_is_a_clock_today_and_a_weekday_otherwise() {
        // 2026-12-07T15:20:00Z
        let now = 1_796_656_800;
        assert_eq!(reset_text("2026-12-07T17:05:00.000+01:00", now), Some("resets 17:05".into()));
        assert_eq!(reset_text("2026-12-10T08:00:00.000+01:00", now), Some("resets Thu".into()));
        assert_eq!(reset_text("someday", now), None);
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
        assert_eq!(account_note(&a, false, "acme"), "3 running, 1 queued.");
        assert_eq!(account_note(&a, true, "acme"), "3 running, 1 queued. Default for acme.");
        a.paused = true;
        a.pause_reason = Some("usage 85%".into());
        assert_eq!(account_note(&a, true, "acme"), "3 running, 1 queued. Default for acme. Paused: usage 85%.");
    }
}
