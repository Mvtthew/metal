//! The frame of the window: the page header (screens.md 1.3, 1.5), the notices, and the layout that
//! puts the sidebar, the centre and the run panel side by side, with their resize gutters.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashMap;
use metal_protocol as proto;
use proto::{AgentStatus, Command};

use super::needs::{NeedItem, needs_subtitle};
use crate::ui::components::{TagKind, tag};
use crate::ui::feedback::close_top;
use super::shell::{
    Drag, HEADER_HEIGHT, Route, SHEET_WIDTH, SidebarMode, clamp_panel, run_panel_docked, run_panel_width, sidebar_width,
};
use super::background::role_changed_tag;
use super::{AppView, memory, resume_time};
use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, IconBtn, Notice, NoticeKind, confirmation, resize_gutter};
use crate::ui::glyph::{Status, glyph_for};
use crate::ui::feedback::modal;
use crate::ui::icons::icon;
use crate::ui::layout::take_header;
use crate::ui::motion;
use crate::ui::theme::tokens;

/// The title of a screen: the route's name, except that Graph and Timeline say which run they show.
fn title(view: &AppView, route: Route) -> String {
    let run = || view.run_info().map_or_else(|| "Run".to_string(), |r| r.label);
    match route {
        Route::Graph => format!("{} \u{b7} Graph", run()),
        Route::Timeline => format!("{} \u{b7} Timeline", run()),
        Route::Agent => view.selected_agent().map_or_else(|| route.title().to_string(), |a| a.name.clone()),
        _ => route.title().to_string(),
    }
}

/// The one-line subtitle under the title of a screen.
fn subtitle(view: &AppView, route: Route, needs: usize) -> String {
    match route {
        Route::Master => String::new(),
        Route::NeedsYou => needs_subtitle(needs),
        Route::Tasks => "Agents add and move tasks as they work; you can too".into(),
        Route::Notes => "Shared notes, role notes and artifacts of this project".into(),
        Route::Designs => super::screenshots::review_subtitle(super::screenshots::ReviewPage::Designs, super::screenshots::pending_count(&view.screenshots, super::screenshots::ReviewPage::Designs)),
        Route::Screenshots => super::screenshots::review_subtitle(super::screenshots::ReviewPage::Screenshots, super::screenshots::pending_count(&view.screenshots, super::screenshots::ReviewPage::Screenshots)),
        Route::Code => "Whose changes are whose: yours in the project folder, each agent\u{2019}s in its own worktree".into(),
        Route::Workflows => "Runs and the library of workflow files".into(),
        Route::Usage => "Every cost here is an estimate at per-token API prices. Your subscriptions are flat-fee; nothing is billed per token".into(),
        Route::Roles => view.roles_subtitle(),
        Route::Servers => "MCP servers give agents extra tools; each is checked per account before any agent starts".into(),
        Route::Settings => "Applies to this Mac. Limits can be overridden for one project".into(),
        Route::Graph => "Who started whom, and how many messages passed on each link".into(),
        Route::Timeline => "Every message of this run, newest first".into(),
        Route::Past => "Agents of this project that are no longer running, newest first".into(),
        Route::Agent => view.selected_agent().map(|a| a.now.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "What this agent is doing, and what it was asked".into()),
    }
}

/// A click handler that remembers a notice as dismissed.
fn dismiss_listener(key: String, cx: &mut Context<AppView>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _: &ClickEvent, _, cx| {
        this.shell.dismissed.insert(key.clone());
        cx.notify();
    })
}

impl AppView {
    /// The 54 pt header of the screen on show.
    ///
    /// A screen adds tabs and actions to it by calling `ui::layout::declare_header` while it renders
    /// its body (the body is built before the header, so the declaration is here by now). It is taken
    /// once per frame; on the Master screen, whose header is fixed, it is dropped. The per-route
    /// `render_*_tabs` / `render_*_actions` of the old screens below still work and come first.
    pub(super) fn render_header(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let mut declared = take_header(cx);
        let page = declared.as_mut().map(|spec| spec.take_page());
        let t = tokens(cx);
        let route = self.route;
        let shown_route = route;
        let tile = div().flex().flex_none().items_center().justify_center().size(px(30.)).rounded(px(9.)).bg(t.s2).child(icon(shown_route.icon(), 16., t.ac));

        let back = |cx: &mut Context<Self>| {
            Btn::new("back-to-master", "Back to Master")
                .kind(BtnKind::Ghost)
                .icon("arrow-left")
                .key("\u{2318}1")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_screen(Route::Master, cx);
                }))
        };

        if route == Route::Master {
            let master = self.master();
            let status = master.map(|m| Status::from(m.status)).unwrap_or(Status::Idle);
            let now = master.map(|m| m.now.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "Ready for your first message".into());
            // The centre between the sidebar and the run panel: the model chip gives way before the title is squeezed.
            let side = sidebar_width(self.shell.sidebar_mode(), self.shell.prefs.sidebar.width);
            let panel = if self.shell.run_panel_visible(Route::Master) { run_panel_width(self.shell.prefs.run_panel.width, self.shell.run_tab) } else { 0. };
            let centre = self.shell.window_width - side - panel;
            let chip = master.filter(|_| centre >= 700.).map(|m| {
                let mut parts = vec![m.model.clone()];
                if centre >= 780. {
                    parts.extend(m.effort.clone());
                }
                if centre >= 880. {
                    parts.push(m.account.clone());
                }
                parts.join(" \u{b7} ")
            });
            let (pause_label, pause_enabled) = master.map(|m| super::pause_button(m.status)).unwrap_or(("Pause", false));
            let master_id = master.map(|m| m.id.clone());
            let (pause_id, interrupt_id) = (master_id.clone(), master_id);
            let interrupt_enabled = master.is_some_and(|m| m.status == AgentStatus::Running);
            let panel_shown = self.shell.run_panel_visible(Route::Master) || self.shell.sheet_visible(Route::Master);
            let demo = self.demo_tag(cx);
            let background = self.background_button(cx);
            let stale = master.is_some_and(|m| m.role_stale && m.status.is_open());
            let restart = master.and_then(|m| self.restart_button("restart-master", m, "Restart Master with current role settings".into(), false, cx));
            return self.header_frame(
                t.line,
                None,
                tile,
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_none().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Master"))
                            .child(glyph_for("master-head-g", status, 14.))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.status(status)).child(status.label()))
                            .when(stale, |row| row.child(role_changed_tag("master-role-changed", cx))),
                    )
                    .child(div().truncate().text_size(px(12.)).text_color(t.mu).child(now))
                    .into_any_element(),
                vec![
                    demo,
                    Some(self.new_session_button(cx)),
                    chip.map(|c| div().flex_none().px(px(7.)).py(px(2.)).rounded(px(6.)).border_1().border_color(t.line2).text_size(px(11.)).text_color(t.mu).child(c).into_any_element()),
                    background,
                    restart,
                    Some(
                        IconBtn::new("pause-master", if pause_label == "Resume" { "play" } else { "pause" }, if pause_label == "Resume" { "Resume Master" } else { "Pause Master" })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let (Some(id), true) = (pause_id.clone(), pause_enabled) {
                                    this.request(super::pause_command(id, pause_label));
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    ),
                    Some(
                        IconBtn::new("interrupt-master", "circle-slash", "Interrupt Master (\u{2318}.)")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let (Some(id), true) = (interrupt_id.clone(), interrupt_enabled) {
                                    this.request(Command::AgentInterrupt { agent_id: id });
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    ),
                    Some({
                        let button = IconBtn::new("toggle-run-panel", "panel-right", "Toggle run panel (\u{2325}\u{2318}0)");
                        let button = if panel_shown { button.secondary() } else { button };
                        button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_run_panel(cx))).into_any_element()
                    }),
                ],
                cx,
            );
        }

        // Screens that have their own tabs and actions declare them; only the full-width Graph and
        // Timeline, which are the run panel's tabs, get their controls here.
        let mut controls: Vec<Option<AnyElement>> = match route {
            Route::Graph => vec![Some(self.render_graph_scope(false, cx).into_any_element()), Some(back(cx).into_any_element())],
            Route::Timeline => vec![Some(back(cx).into_any_element())],
            _ => vec![],
        };
        if let Some(spec) = declared {
            controls.extend(spec.into_elements(cx).into_iter().map(Some));
        }
        let (title_text, subtitle_text, badge, back_button) = match page {
            Some(page) => (
                page.title.map(|t| t.to_string()).unwrap_or_else(|| title(self, route)),
                page.subtitle.map(|s| s.to_string()).unwrap_or_else(|| subtitle(self, route, needs.len())),
                page.badge,
                page.back,
            ),
            None => (title(self, route), subtitle(self, route, needs.len()), None, None),
        };
        let back_button = back_button.map(|(tooltip, on_click)| IconBtn::new("header-back", "arrow-left", tooltip).on_click(move |e, w, cx| on_click(e, w, cx)).into_any_element());
        let title = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(title_text))
                    .children(badge),
            )
            .when(self.shell.window_width >= super::shell::NARROW_BELOW, |col| col.child(div().truncate().text_size(px(12.)).text_color(t.mu).child(subtitle_text)))
            .into_any_element();
        let mut row = vec![self.demo_tag(cx), self.background_button(cx)];
        row.extend(controls);
        self.header_frame(t.line, back_button, tile, title, row, cx)
    }

    /// The "Demo" tag of the header in demo mode, so a sample can't be taken for a real run.
    fn demo_tag(&self, cx: &App) -> Option<AnyElement> {
        self.demo.then(|| tag("Demo", TagKind::Amber, None, cx).flex_none().into_any_element())
    }

    /// The common 54 pt row: optional Back button, tile, title block, controls.
    fn header_frame(&self, line: Hsla, back: Option<AnyElement>, tile: Div, title: AnyElement, controls: Vec<Option<AnyElement>>, cx: &mut Context<Self>) -> AnyElement {
        self.window_drag(div().id("header"), cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .h(px(HEADER_HEIGHT))
            .pl(px(18.))
            .pr(px(14.))
            .border_b_1()
            .border_color(line)
            .window_control_area(WindowControlArea::Drag)
            .children(back)
            .child(tile)
            .child(motion::enter(div().flex().flex_1().min_w_0().child(title), self.shell.area_phase, motion::TITLE_SLIDE))
            .children(controls.into_iter().flatten())
            .into_any_element()
    }

    /// The notices above the screen, newest first: the last error, an interrupted Master, a paused
    /// account, a failed billing check. Dismissed ones stay away until their cause changes.
    pub(super) fn render_notices(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let mut notices: Vec<AnyElement> = Vec::new();
        let dismissed = |key: &str| self.shell.dismissed.contains(key);

        if let Some(text) = self.notice.clone() {
            let copy = text.clone();
            // "Demo mode: nothing was sent." is information, not a failure.
            let demo_note = crate::demo_server::is_demo_notice(&text);
            let notice = Notice::new("notice-error", if demo_note { NoticeKind::Info } else { NoticeKind::Error }, text);
            let notice = if demo_note {
                notice
            } else {
                notice.action(Btn::new("notice-copy", "Copy details").kind(BtnKind::Ghost).size(BtnSize::Small).icon("copy").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                }))
            };
            notices.push(
                notice
                    .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        if let super::shell::Guard::Failed(failed) = super::shell::guard(&self.accounts) {
            let key = format!("guard:{}", failed.iter().map(|(n, w)| format!("{n}={w}")).collect::<Vec<_>>().join(";"));
            if !dismissed(&key) {
                let text = failed.iter().map(|(name, why)| format!("{name}: {why}")).collect::<Vec<_>>().join(" \u{b7} ");
                notices.push(
                    Notice::new("notice-guard", NoticeKind::Error, format!("{text}. Its agents stay queued."))
                        .lead("Billing guard failed.")
                        .on_dismiss(dismiss_listener(key, cx))
                        .into_any_element(),
                );
            }
        }

        // A paused account and an interrupted Master are Master's news; on the other screens the run strip carries them.
        let on_master = self.route == super::shell::Route::Master;
        for account in self.accounts.iter().filter(|a| a.checked && a.paused && on_master) {
            let key = format!("paused:{}:{}", account.name, account.resumes_at.clone().unwrap_or_default());
            if dismissed(&key) {
                continue;
            }
            let countdown = account.resumes_at.as_deref().and_then(|r| resume_time::describe(r, now)).map(|(left, _)| left);
            let mut text = match &account.pause_reason {
                Some(reason) => format!("{reason}."),
                None => "Paused.".to_string(),
            };
            if let Some(left) = countdown {
                text.push_str(&format!(" It {left}."));
            }
            if account.queued > 0 {
                text.push_str(&format!(" {} {} queued on it; Metal won't move {} to another account.", account.queued, if account.queued == 1 { "agent is" } else { "agents are" }, if account.queued == 1 { "it" } else { "them" }));
            }
            let name = account.name.clone();
            notices.push(
                Notice::new(SharedString::from(format!("notice-paused-{}", account.name)), NoticeKind::Paused, text)
                    .lead(format!("{} is paused.", account.name))
                    .action(Btn::new(SharedString::from(format!("notice-resume-{}", account.name)), format!("Resume {} now", account.name)).kind(BtnKind::Ghost).size(BtnSize::Small).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.resume_account(name.clone(), cx)),
                    ))
                    .on_dismiss(dismiss_listener(key, cx))
                    .into_any_element(),
            );
        }

        if let Some(master) = self.master().filter(|m| on_master && m.status == AgentStatus::Interrupted) {
            let key = format!("interrupted:{}", master.id);
            if !dismissed(&key) {
                let others: Vec<&proto::AgentInfo> = self.agents.iter().filter(|a| a.status == AgentStatus::Interrupted && a.parent_id.is_some() && a.run == master.run).collect();
                let mut text = "Sending a message continues its turn where it stopped.".to_string();
                if !others.is_empty() {
                    let names: Vec<String> = others.iter().map(|a| a.name.clone()).collect();
                    text.push_str(&format!(" {} {} interrupted too.", super::shell::names_list(&names), if others.len() == 1 { "was" } else { "were" }));
                }
                let ids: Vec<String> = others.iter().map(|a| a.id.clone()).collect();
                let count = ids.len();
                let mut notice = Notice::new("notice-interrupted", NoticeKind::Info, text).lead("Master was interrupted when Metal quit.");
                if count > 0 {
                    notice = notice.action(Btn::new("notice-resume-all", format!("Resume all {count}")).size(BtnSize::Small).icon("play").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        for id in &ids {
                            this.request(Command::AgentResume { agent_id: id.clone() });
                        }
                        cx.notify();
                    })));
                }
                notices.push(notice.on_dismiss(dismiss_listener(key, cx)).into_any_element());
            }
        }

        if let Some(disk) = self.disk.as_ref().filter(|d| d.low && !dismissed(memory::code::LOW_DISK_KEY)) {
            notices.push(
                Notice::new("notice-low-disk", NoticeKind::Warning, memory::code::low_disk_text(disk))
                    .action(Btn::new("notice-low-disk-open", "Open worktrees").kind(BtnKind::Ghost).size(BtnSize::Small).icon("git-branch").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if this.open_screen(super::shell::Route::Code, cx) {
                            this.set_code_tab(memory::code::CodeTab::Worktrees, cx);
                        }
                    })))
                    .on_dismiss(dismiss_listener(memory::code::LOW_DISK_KEY.to_string(), cx))
                    .into_any_element(),
            );
        }

        if let Some(command) = self.worktree_setup.as_ref().and_then(super::settings::setup_to_approve) {
            let key = super::settings::setup_dismiss_key(command);
            if !dismissed(&key) {
                let (approve, later) = (command.to_string(), key);
                let mono = crate::ui::components::mono_font(cx);
                let detail = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pt(px(4.))
                    .child(div().rounded(px(6.)).bg(t.s2).px(px(8.)).py(px(5.)).font_family(mono).text_size(px(12.)).text_color(t.tx).child(command.to_string()))
                    .child(div().text_color(t.mu).child(super::settings::SETUP_APPROVE_NOTE));
                notices.push(
                    Notice::new("notice-worktree-setup", NoticeKind::Warning, super::settings::SETUP_ASK)
                        .icon("terminal")
                        .detail(detail)
                        .action(Btn::new("notice-setup-approve", "Approve").size(BtnSize::Small).icon("check").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.approve_worktree_setup(approve.clone(), cx))))
                        .action(Btn::new("notice-setup-later", "Not now").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.shell.dismissed.insert(later.clone());
                            cx.notify();
                        })))
                        .into_any_element(),
                );
            }
        }

        (!notices.is_empty()).then(|| {
            div().id("notices").flex().flex_col().flex_none().gap(px(8.)).px(px(18.)).py(px(12.)).border_b_1().border_color(t.line).children(notices).into_any_element()
        })
    }

    /// The Stop confirmation, over the centre.
    fn render_stop_confirmation(&self, agent_id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.agents.iter().find(|a| a.id == agent_id)?;
        let id = agent.id.clone();
        let dialog = confirmation(
            ConfirmTone::Destructive,
            format!("Stop {}?", agent.name),
            "Cuts off its current turn. A stopped agent can't be resumed; its worktree and branch stay where they are.",
            vec![
                Btn::new("stop-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.shell.stop_confirm = None;
                    cx.notify();
                })).into_any_element(),
                Btn::new("stop-confirm", "Stop agent").kind(BtnKind::ConfirmDestructive).icon("circle-stop").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.shell.stop_confirm = None;
                    this.request(Command::AgentStop { agent_id: id.clone() });
                    cx.notify();
                })).into_any_element(),
            ],
            cx,
        );
        let cancel = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.shell.stop_confirm = None;
            cx.notify();
        });
        Some(modal("stop-scrim", dialog, cancel, cx).top(px(HEADER_HEIGHT)).into_any_element())
    }

    /// Starts dragging a panel edge, or resets the width on a double click.
    fn gutter_down(&mut self, sidebar: bool, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = f32::from(event.position.x);
        if event.click_count >= 2 {
            let panel = if sidebar { &mut self.shell.prefs.sidebar } else { &mut self.shell.prefs.run_panel };
            panel.width = None;
            self.save_ui_prefs();
        } else if sidebar {
            let start_width = sidebar_width(SidebarMode::Full, self.shell.prefs.sidebar.width);
            self.shell.drag = Some(Drag::Sidebar { start_x: x, start_width });
        } else {
            let start_width = run_panel_width(self.shell.prefs.run_panel.width, self.shell.run_tab);
            self.shell.drag = Some(Drag::RunPanel { start_x: x, start_width });
        }
        cx.notify();
    }

    /// Follows the mouse while a panel edge is dragged.
    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.shell.drag else { return };
        if !event.dragging() {
            self.drag_end(cx);
            return;
        }
        let x = f32::from(event.position.x);
        match drag {
            Drag::Sidebar { start_x, start_width } => self.shell.prefs.sidebar.width = Some(clamp_panel(start_width + (x - start_x))),
            Drag::RunPanel { start_x, start_width } => self.shell.prefs.run_panel.width = Some(clamp_panel(start_width - (x - start_x))),
        }
        cx.notify();
    }

    /// Makes a bar move the window (the window options leave the drag to the app): a press arms it,
    /// the next move starts the system move, a double click zooms. Controls that take the press
    /// (`prevent_default`) do not arm it.
    pub(super) fn window_drag(&self, el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, _| {
            if window.default_prevented() {
                this.shell.window_move_armed = false;
            } else if event.click_count == 2 {
                this.shell.window_move_armed = false;
                window.titlebar_double_click();
            } else {
                this.shell.window_move_armed = true;
            }
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.shell.window_move_armed = false))
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
            if event.pressed_button != Some(MouseButton::Left) {
                this.shell.window_move_armed = false;
            } else if this.shell.window_move_armed {
                this.shell.window_move_armed = false;
                window.start_window_move();
            }
        }))
    }

    fn drag_end(&mut self, cx: &mut Context<Self>) {
        self.shell.window_move_armed = false;
        if self.shell.drag.take().is_some() {
            self.save_ui_prefs();
            cx.notify();
        }
    }

    /// The whole window: sidebar, centre (header, notices, screen) and run panel, with the strip under both.
    pub(super) fn render_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        self.shell.window_width = f32::from(window.viewport_size().width);
        self.shell.crew_active = self.shell.crew_focus.contains_focused(window, cx);
        // The areas of the old Memory screen follow the tab the note editor's guard settled on.
        if self.route.is_memory() {
            self.route = Route::for_tab(self.memory_tab());
        }
        let route = self.route;
        // Area switch: the centre fades in and the header title slides 6 pt. Not on the first frame.
        if self.shell.area_route != route {
            self.shell.area_route = route;
            self.shell.area_gen += 1;
        }
        self.shell.area_phase = motion::entering(window, cx, ("area", self.shell.area_gen), self.shell.area_gen > 0, motion::spec::AREA);
        let area = self.shell.area_phase;
        let needs = self.needs();
        self.update_needs_motion(&needs, window, cx);
        // Agents that join the run: their Crew row fades in from 4 pt below, their graph node fades in.
        {
            let rows = motion::Arrivals::begin(window, cx, "crew-rows");
            let nodes = motion::Arrivals::begin(window, cx, "graph-nodes");
            let mut row_phases = HashMap::new();
            let mut node_phases = HashMap::new();
            for a in &self.agents {
                row_phases.insert(a.id.clone(), rows.phase(window, cx, &a.id, motion::spec::LIST_IN));
                node_phases.insert(a.id.clone(), nodes.phase(window, cx, &a.id, motion::spec::NODE));
            }
            self.shell.agent_phases = row_phases;
            self.shell.node_phases = node_phases;
            // The graph zoom eases between the steps.
            let zoom = super::screen_state::with(cx, |s| s.graph.zoom);
            self.shell.graph_z = if self.graph_shown() { motion::animated(window, cx, "graph-zoom", zoom, motion::spec::ZOOM) } else { zoom };
        }
        let mode = self.shell.sidebar_mode();
        let docked = run_panel_docked(self.shell.window_width);
        let full_w = sidebar_width(SidebarMode::Full, self.shell.prefs.sidebar.width);
        let sidebar_target = sidebar_width(mode, self.shell.prefs.sidebar.width);
        let panel_w = run_panel_width(self.shell.prefs.run_panel.width, self.shell.run_tab);
        // A panel edge that is dragged follows the pointer; every other change of width eases.
        let dragging = self.shell.drag.is_some();
        let glide = |window: &mut Window, cx: &mut Context<Self>, id: &'static str, target: f32| {
            if dragging { motion::snap(window, cx, id, target) } else { motion::animated(window, cx, id, target, motion::spec::PANEL) }
        };
        let sidebar_w = glide(window, cx, "sidebar-w", sidebar_target);
        // The panel eases open and closed by its own switch; the screen decides separately whether
        // it has a place at all, so a change of screen does not animate it.
        let panel_open = !self.shell.prefs.run_panel.collapsed && docked;
        let panel_anim = glide(window, cx, "run-panel-w", if panel_open { panel_w } else { 0. });
        let sheet_anim = motion::animated(window, cx, "run-sheet-w", if self.shell.sheet_open && !docked { SHEET_WIDTH } else { 0. }, motion::spec::PANEL);
        let panel_visible = route == Route::Master && panel_anim > 0.5;
        let panel_shown_w = if panel_visible { panel_anim } else { 0. };
        let sheet_shown = route == Route::Master && !docked && sheet_anim > 0.5;
        let centre_w = self.shell.window_width - sidebar_w - panel_shown_w;
        // The screens of the old window work out their layout from the window width, less the 520 pt of
        // its sidebar and chat. Hand them the width the centre has.
        let width_for_screens = centre_w + memory::SIDE_PANES;
        let height = f32::from(window.viewport_size().height);

        let body: AnyElement = match route {
            Route::Master => self.render_master_body(&needs, !docked, cx),
            Route::NeedsYou => self.render_needs_screen(&needs, cx),
            Route::Tasks | Route::Notes | Route::Code => self.render_memory(width_for_screens, height, cx),
            Route::Designs => self.render_designs(cx),
            Route::Screenshots => self.render_screenshots(cx),
            Route::Workflows => self.render_workflows(width_for_screens, height, cx),
            Route::Usage => self.render_usage(cx),
            Route::Roles => self.render_roles(width_for_screens, height, cx),
            Route::Servers => self.render_registry(width_for_screens, cx),
            Route::Settings => self.render_settings(cx),
            Route::Graph => self.render_graph(cx),
            Route::Timeline => self.render_timeline(cx),
            Route::Past => self.render_past_screen(cx),
            Route::Agent => self.render_agent_full(&needs, cx),
        };
        // The Master screen fills the height (composer at the bottom); the old screens lay themselves out.
        let body = div().flex().flex_1().min_w_0().min_h_0().when(route != Route::Master, |d| d.items_start()).when(!area.settled(), |d| d.opacity(area.opacity())).child(body);

        let stop = self.shell.stop_confirm.clone().and_then(|id| self.render_stop_confirmation(&id, cx));
        let new_session = self.render_new_session_confirmation(cx);
        let restart = self.render_restart_confirmation(cx);
        let sheet = sheet_shown.then(|| {
            // The sheet slides in from the right edge: its width eases open and its content fades in last.
            let fade = motion::panel_fade(sheet_anim / SHEET_WIDTH);
            div()
                .id("run-sheet")
                .absolute()
                .top(px(HEADER_HEIGHT))
                .right_0()
                .bottom_0()
                .w(px(sheet_anim))
                .overflow_hidden()
                .shadow(vec![gpui::BoxShadow { color: hsla(0., 0., 0., if cx.theme().is_dark() { 0.55 } else { 0.18 }), offset: point(px(0.), px(24.)), blur_radius: px(60.), spread_radius: px(0.), inset: false }])
                .occlude()
                .child(div().w(px(SHEET_WIDTH)).h_full().flex_none().when(fade < 1., |d| d.opacity(fade)).child(self.render_run_panel(SHEET_WIDTH, true, &needs, cx)))
                .into_any_element()
        });

        let centre = div()
            .id("centre")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_header(&needs, cx).into_any_element())
            .children(self.render_notices(cx))
            .child(body)
            .children(sheet)
            .children(stop)
            .children(new_session)
            .children(restart);

        // Collapsing or expanding the sidebar: the width eases, the content fades out first and the other
        // form fades in once the width has crossed the middle.
        let f = ((sidebar_w - 56.) / (full_w - 56.)).clamp(0., 1.);
        let (content_alpha, open_form) = motion::content_fade(f);
        let (shown_mode, body_w) = if open_form { (SidebarMode::Full, full_w) } else { (SidebarMode::Strip, 56.) };
        let sidebar = self.render_sidebar(shown_mode, sidebar_w, body_w, content_alpha, &needs, cx);
        let palette = self.render_palette(window, cx);
        // A palette that is fading out keeps asking for frames until the timer removes it.
        motion::Frames::while_moving(self.palette_closing.is_some(), window);
        let shortcuts = self.render_shortcuts(cx);
        div()
            .id("window")
            .relative()
            .key_context("MetalWindow")
            .track_focus(&self.shell.focus)
            .flex()
            .size_full()
            .bg(t.bg)
            .text_color(t.tx)
            .text_size(px(13.))
            .on_action(cx.listener(|this, action: &crate::windows::ShellAction, window, cx| this.run_command(action.0, window, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.drag_move(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.drag_end(cx)))
            .on_key_down({
                // Esc closes the dialog on top, else cancels a dragged task. Not a listener: the
                // dialogs' closures update the view themselves.
                let view = cx.entity();
                move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && !close_top(window, cx) {
                        view.update(cx, |this, cx| {
                            this.escape_idle(window, cx);
                        });
                    }
                }
            })
            .child(sidebar)
            .child(
                // The strip is always there, under the centre and the run panel together.
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(div().relative().flex().flex_1().min_w_0().min_h_0().child(centre).when(panel_visible, |row| {
                row.child(
                        // The panel's width eases; its content keeps its own width, is clipped, and fades with it.
                        div()
                            .id("run-panel-clip")
                            .flex_none()
                            .w(px(panel_shown_w))
                            .h_full()
                            .overflow_hidden()
                            .child(div().w(px(panel_w)).h_full().flex_none().when(panel_shown_w < panel_w, |d| d.opacity(motion::panel_fade(panel_shown_w / panel_w))).child(self.render_run_panel(panel_w, false, &needs, cx))),
                    )
                    // Over the panel's left border, which the centre now touches.
                    .child(resize_gutter("run-gutter", cx).right(px(panel_shown_w - 3.)).on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.gutter_down(false, event, cx))))
                    }))
                    .child(self.render_run_strip(panel_visible, cx)),
            )
            // Over the sidebar's right border, which the centre and the run strip now touch.
            .when(mode == SidebarMode::Full, |row| {
                row.child(resize_gutter("sidebar-gutter", cx).left(px(sidebar_w - 3.)).on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.gutter_down(true, event, cx))))
            })
            .children(shortcuts)
            .children(palette)
            .into_any_element()
    }
}

