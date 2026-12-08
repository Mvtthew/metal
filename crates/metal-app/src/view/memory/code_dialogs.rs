//! The questions of the Code area: discard, fetch, pull, push, switching with agents in the folder,
//! the name of a new branch and the pull request. All use the confirmation pattern (screens.md
//! section 0) and say what will happen. The inputs they need live here too.

use super::code_git::{self, Confirm, InputId};
use super::*;
use crate::ui::forms::{Switch, TextArea, TextField};

/// The text boxes of the Code area. They need the window to be made, so they are made the first
/// time the area is drawn.
pub struct CodeInputs {
    pub message: Entity<TextareaState>,
    pub branch_name: Entity<InputState>,
    pub pr_title: Entity<InputState>,
    pub pr_body: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

impl AppView {
    /// ⌘↵ with the cursor in the commit message box. The shell binds ⌘↵ for approvals, and a global
    /// binding beats the text box's own, so the box never sees the key: the shell hands it here.
    pub(in crate::view) fn commit_from_key(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.memory.code.inputs.as_ref().is_some_and(|i| i.message.focus_handle(cx).is_focused(window));
        if focused {
            self.commit(cx);
        }
    }

    /// Makes the inputs of the Code area when it is drawn for the first time, puts in the values that
    /// were queued (they need the window) and moves focus to the box a dialog asked for.
    pub(in crate::view) fn sync_code_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Code {
            return;
        }
        if self.memory.code.inputs.is_none() {
            let message = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder("Commit message"));
            let branch_name = cx.new(|cx| InputState::new(window, cx).placeholder("feature/name"));
            let pr_title = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
            let pr_body = cx.new(|cx| TextareaState::new(window, cx).placeholder("What this changes and why (optional)"));
            let subs = vec![
                cx.subscribe_in(&message, window, |this, _, ev: &InputEvent, _, cx| match ev {
                    InputEvent::PressEnter { secondary: true, .. } => this.commit(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
                cx.subscribe_in(&branch_name, window, |this, _, ev: &InputEvent, _, cx| match ev {
                    InputEvent::PressEnter { .. } => this.do_create_branch(cx),
                    InputEvent::Change => {
                        if this.memory.code.create_error.take().is_some() {
                            cx.notify();
                        }
                    }
                    _ => {}
                }),
                cx.subscribe_in(&pr_title, window, |_, _, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ];
            self.memory.code.inputs = Some(CodeInputs { message, branch_name, pr_title, pr_body, _subs: subs });
        }
        let sets = std::mem::take(&mut self.memory.code.input_sets);
        let focus = self.memory.code.focus.take();
        let Some(inputs) = &self.memory.code.inputs else { return };
        for (id, text) in sets {
            match id {
                InputId::Message => inputs.message.update(cx, |i, cx| i.set_value(text, window, cx)),
                InputId::BranchName => inputs.branch_name.update(cx, |i, cx| i.set_value(text, window, cx)),
                InputId::PrTitle => inputs.pr_title.update(cx, |i, cx| i.set_value(text, window, cx)),
                InputId::PrBody => inputs.pr_body.update(cx, |i, cx| i.set_value(text, window, cx)),
            }
        }
        match focus {
            Some(InputId::BranchName) => inputs.branch_name.update(cx, |i, cx| i.focus(window, cx)),
            Some(InputId::PrTitle) => inputs.pr_title.update(cx, |i, cx| i.focus(window, cx)),
            Some(InputId::Message) => inputs.message.update(cx, |i, cx| i.focus(window, cx)),
            Some(InputId::PrBody) => inputs.pr_body.update(cx, |i, cx| i.focus(window, cx)),
            None => {}
        }
    }

    /// The dialog that is open, over the centre of the area.
    pub(in crate::view) fn render_code_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirm = self.memory.code.confirm.clone()?;
        let t = tokens(cx);
        let cancel_btn = Btn::new("code-dialog-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_confirm(cx))).into_any_element();
        let line = |text: String| div().min_w_0().child(text);
        let summary = self.git.clone();
        let dialog = match confirm {
            Confirm::Discard(plan) => {
                let list = div()
                    .id("discard-list")
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .children(plan.lines.iter().map(|l| div().flex().gap(px(6.)).child(div().flex_none().child("\u{2022}")).child(div().min_w_0().font_family(mono_font(cx)).text_size(px(11.5)).text_color(t.tx).child(l.clone()))));
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("You will lose:"))
                    .child(list)
                    .when(plan.deletes, |d| d.child(div().child("Files marked deleted are not in git: they are deleted for good and cannot be brought back.")))
                    .child(div().child("Discarded changes cannot be brought back."));
                confirmation(
                    ConfirmTone::Conflict,
                    plan.title.clone(),
                    body,
                    vec![cancel_btn, Btn::new("code-discard-yes", "Discard").kind(BtnKind::ConfirmDestructive).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_discard(cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::Fetch => {
                let (title, body) = summary.as_ref().map(code_git::fetch_text).unwrap_or_else(|| ("Fetch?".into(), String::new()));
                confirmation(
                    ConfirmTone::Action("refresh-cw"),
                    title,
                    line(body),
                    vec![cancel_btn, Btn::new("code-fetch-yes", "Fetch").kind(BtnKind::Primary).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.do_fetch(cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::Pull => {
                let agents = self.memory.code.statuses.get(&None).map(|s| s.working_agents.iter().map(|a| a.name.clone()).collect::<Vec<_>>()).unwrap_or_default();
                let (title, body) = summary.as_ref().map(|s| code_git::pull_text(s, &agents)).unwrap_or_else(|| ("Pull?".into(), String::new()));
                confirmation(
                    ConfirmTone::Action("download"),
                    title,
                    line(body),
                    vec![cancel_btn, Btn::new("code-pull-yes", "Pull").kind(BtnKind::Primary).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.do_pull(cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::Push { subjects } => {
                let Some(s) = summary.as_ref() else { return None };
                let (title, lines) = code_git::push_text(s, subjects.as_deref());
                let body = div().flex().flex_col().gap(px(6.)).children(lines.into_iter().map(line)).when(subjects.is_none(), |d| d.child(div().text_color(t.fa).child("Reading the commits\u{2026}")));
                confirmation(
                    ConfirmTone::Action("upload"),
                    title,
                    body,
                    vec![cancel_btn, Btn::new("code-push-yes", "Push").kind(BtnKind::Primary).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.do_push(cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::Switch { name } => {
                let agents = self.memory.code.statuses.get(&None).map(|s| s.working_agents.iter().map(|a| a.name.clone()).collect::<Vec<_>>()).unwrap_or_default();
                let dirty = self.memory.code.statuses.get(&None).map_or(0, |s| s.files.len()).max(summary.as_ref().map_or(0, |s| s.dirty as usize));
                let text = code_git::switch_warning(&agents, dirty).unwrap_or_default();
                let target = name.clone();
                confirmation(
                    ConfirmTone::Action("git-branch"),
                    format!("Switch to {name}?"),
                    line(text),
                    vec![cancel_btn, Btn::new("code-switch-yes", "Switch").kind(BtnKind::Primary).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.do_switch(target.clone(), cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::CreateBranch => {
                let inputs = self.memory.code.inputs.as_ref()?;
                let from = self.memory.code.create_from.clone().or_else(|| summary.as_ref().and_then(|s| s.branch.clone())).unwrap_or_else(|| "HEAD".into());
                let mut field = TextField::new(&inputs.branch_name).label("Name").mono(true).help(format!("Starts from {from}. The project folder switches to the new branch."));
                if let Some(error) = &self.memory.code.create_error {
                    field = field.error(error.clone());
                }
                confirmation(
                    ConfirmTone::Action("git-branch"),
                    "Create a branch",
                    field,
                    vec![cancel_btn, Btn::new("code-create-yes", "Create and switch").kind(BtnKind::Primary).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.do_create_branch(cx))).into_any_element()],
                    cx,
                )
            }
            Confirm::PullRequest { branch } => {
                let inputs = self.memory.code.inputs.as_ref()?;
                let branches = self.memory.code.branches.as_ref().map(|b| b.branches.clone()).unwrap_or_default();
                let needs_push = branches.iter().find(|b| b.name == branch).is_none_or(code_git::pr_needs_push);
                let remote = summary.as_ref().map(code_git::remote_name).unwrap_or_else(|| "origin".into());
                let base = self.memory.code.pr_base.clone();
                let title_ready = !inputs.pr_title.read(cx).value().trim().is_empty();
                let view = cx.entity();
                let choices: Vec<String> = branches.iter().filter(|b| !code_git::is_agent_branch(b) && b.name != branch).map(|b| b.name.clone()).collect();
                let current_base = base.clone();
                let select = Select::new("pr-base", base.clone().unwrap_or_else(|| "Choose\u{2026}".into())).label("Into").menu(move || {
                    choices
                        .iter()
                        .map(|name| {
                            let (view, name2) = (view.clone(), name.clone());
                            MenuEntry::item(MenuOption::new(name.clone()).checked(current_base.as_deref() == Some(name.as_str())).on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.set_pr_base(name2.clone(), cx));
                            }))
                        })
                        .collect()
                });
                let draft = self.memory.code.pr_draft;
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .w_full()
                    .child(div().child(format!("Opens a pull request for {branch} on GitHub through the GitHub CLI.")))
                    .child(TextField::new(&inputs.pr_title).label("Title"))
                    .child(TextArea::new(&inputs.pr_body).label("Description").rows(4))
                    .child(select)
                    .child(Switch::new("pr-draft", draft).label("Draft pull request").on_change({
                        let view = cx.entity();
                        move |on, _, cx| {
                            view.update(cx, |this, cx| this.set_pr_draft(on, cx));
                        }
                    }))
                    .when(needs_push, |d| d.child(div().text_color(t.mu).child(format!("Pushes {branch} to {remote} first."))));
                let ready = base.is_some() && title_ready;
                confirmation(
                    ConfirmTone::Action("git-pull-request"),
                    format!("Open a pull request for {branch}?"),
                    body,
                    vec![cancel_btn, Btn::new("code-pr-yes", "Open pull request").kind(BtnKind::Primary).disabled(!ready).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit_pull_request(cx))).into_any_element()],
                    cx,
                )
            }
        };
        Some(modal("code-dialog", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_confirm(cx)), cx).into_any_element())
    }

    /// The notices of the Code area: what git said, each dismissible.
    pub(in crate::view) fn render_code_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.memory
            .code
            .notices
            .iter()
            .map(|n| {
                let id = n.id;
                let mut notice = Notice::new(SharedString::from(format!("code-notice-{id}")), n.kind, n.text.clone());
                if let Some(lead) = &n.lead {
                    notice = notice.lead(lead.clone());
                }
                if let Some(url) = n.url.clone() {
                    notice = notice.action(Btn::new(SharedString::from(format!("code-notice-open-{id}")), "Open").kind(BtnKind::Ghost).size(BtnSize::Small).icon("git-pull-request").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_url(url.clone(), cx))));
                }
                notice
                    .on_dismiss(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.memory.code.dismiss(id);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect()
    }
}
