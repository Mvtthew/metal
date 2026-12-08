//! The Usage screen (screens.md 3.25): the part of the design the app has data for today. The figures
//! that need token and cost accounting show "—"; the charts and tables that need history (tokens per
//! day, limit use over time, largest runs, the breakdown, the CSV export) stand behind one empty state
//! that says they arrive with usage tracking. What is real: the accounts with their plan, their
//! 5-hour and weekly bars, and the pause state with its countdown and "Resume now".

use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::AccountState;

use super::settings::{account_status, agents_line, paused_agents, paused_band_text, plan_text, usage_rows};
use super::{AppView, resume_time};
use crate::ui::components::{Btn, TagKind, card, empty_state, live_figure, section_label, tag};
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

    pub(super) fn render_usage(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let narrow = is_narrow(self.shell.window_width);
        let dash = || "\u{2014}".to_string();
        let (paused_count, paused_names) = paused_now(&self.accounts);
        let accounts: Vec<AnyElement> = self.accounts.iter().map(|a| self.render_usage_account(a, cx)).collect();
        let figure = |label: &'static str, value: String, sub: &str, cx: &App| div().flex_1().min_w(px(150.)).child(live_figure(label, value, Some(sub.to_string().into()), cx));

        let paused_rows: Vec<AnyElement> = self
            .accounts
            .iter()
            .filter(|a| a.paused)
            .map(|a| {
                let until = a.resumes_at.as_deref().and_then(|r| resume_time::describe(r, resume_time::now_epoch())).map(|(_, tip)| tip.replace("Resumes ", "resumes "));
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

        div()
            .id("usage")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(t.bg)
            .child(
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
                            .child(figure("Tokens in", dash(), "not recorded yet", cx))
                            .child(figure("Tokens out", dash(), "not recorded yet", cx))
                            .child(figure("Cached", dash(), "not recorded yet", cx))
                            .child(figure("Cost estimate", dash(), "at API prices \u{b7} not billed", cx))
                            .child(figure("Paused now", paused_count.to_string(), &paused_names, cx)),
                    )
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
                    .child(
                        card(cx).py(px(8.)).child(if paused_rows.is_empty() {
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
                            div().flex().flex_col().children(paused_rows).into_any_element()
                        }),
                    )
                    .child(empty_state(
                        "chart-column",
                        "Usage history arrives with usage tracking",
                        "Tokens per day by account, limit use over time, the largest runs and agents, the breakdown by role and model, past limit pauses and Export CSV need token and cost figures for every turn. Metal does not record them yet; they appear here once usage tracking is on.",
                        None,
                        cx,
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::paused_now;
    use metal_protocol::AccountState;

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
}
