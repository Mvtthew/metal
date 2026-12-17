//! The sidebar (screens.md 1.2) and its 56 pt strip (1.11): project switcher, search box, Master,
//! Needs you, Work, Crew, footer. The strip keeps the same places as icons.

use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol as proto;

use super::needs::{NeedItem, agent_waits, sidebar_cards};
use super::shell::{Route, RunTab, SidebarMode, TRAFFIC_LIGHTS_HEIGHT, crew_split, live_split, Guard, guard, names_list, time_label};
use super::figure_views::lines_span;
use super::figures;
use super::{AppView, resume_time, settings};
use crate::ui::components::{IconBtn, TagKind, key_hint, list_row, mono_font, section_label, tag};
use crate::ui::glyph::{Status, agent_word, glyph, glyph_for, glyph_tip};
use crate::ui::icons::icon;
use crate::ui::motion;
use crate::ui::theme::tokens;

impl AppView {
    /// The sidebar in the form the window width and the user's choice call for.
    pub(super) fn render_sidebar(&self, mode: SidebarMode, width: f32, body_w: f32, alpha: f32, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let body = match mode {
            SidebarMode::Full => self.render_sidebar_full(needs, cx).into_any_element(),
            SidebarMode::Strip => self.render_sidebar_strip(needs, cx).into_any_element(),
        };
        div()
            .id("sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .overflow_hidden()
            .bg(t.side)
            .border_r_1()
            .border_color(t.line)
            // The content keeps the width of its form while the sidebar eases between the two.
            .child(div().flex().flex_col().flex_none().w(px(body_w)).h_full().when(alpha < 1., |d| d.opacity(alpha)).child(body))
            .into_any_element()
    }

    /// One place of the sidebar: icon, label, right-hand content. The open place is lit.
    fn nav_row(&self, id: &'static str, route: Route, active: bool, right: Option<AnyElement>, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        let sel = t.sel;
        let hover = t.s2;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(7.))
            .text_size(px(12.5))
            .cursor_pointer()
            .when(active, move |d| d.bg(sel).font_weight(FontWeight::SEMIBOLD).text_color(t.tx))
            .when(!active, move |d| d.text_color(t.tx2).hover(move |s| s.bg(hover)))
            .child(icon(route.icon(), 15., if active { t.ac } else { t.mu }))
            .child(div().flex_1().min_w_0().truncate().child(route.title()))
            .children(right)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_screen(route, cx);
            }))
    }

    fn render_sidebar_full(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let route = self.route;
        let counts = [self.open_task_count(), self.worktrees_with_work(), self.workflows.reviews_waiting()];

        // Window row: room for the traffic lights, then the hide button.
        let window_row = self.window_drag(div().id("sidebar-window-row"), cx)
            .flex()
            .items_center()
            .h(px(28.))
            .pl(px(66.))
            .window_control_area(WindowControlArea::Drag)
            .child(div().flex_1())
            .child(IconBtn::new("hide-sidebar", "panel-left", "Hide sidebar (\u{2318}0)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_sidebar(cx))));

        // Project switcher: the name opens the recent projects, the line under it is the folder.
        let home = std::env::var("HOME").ok();
        let folder = settings::shorten_home(&self.project, home.as_deref());
        let recent = crate::recent::config_dir().map(|dir| crate::recent::load(&dir)).unwrap_or_default();
        let current = self.project.clone();
        let project = div()
            .flex()
            .flex_col()
            .items_start()
            .px(px(4.))
            .py(px(4.))
            .child(
                Button::new("project-switcher")
                    .ghost()
                    .label(format!("{} \u{25be}", self.project_name()))
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .dropdown_menu(move |mut menu, _, _| {
                        for path in recent.iter().filter(|p| **p != current) {
                            let open = path.clone();
                            menu = menu.item(PopupMenuItem::new(crate::windows::folder_name(path)).on_click(move |_, _, cx| crate::windows::open_project(&open, cx)));
                        }
                        menu.item(PopupMenuItem::new("Open Project\u{2026}").on_click(|_, _, cx| crate::windows::pick_project(cx)))
                    }),
            )
            .child({
                let (place, branch) = project_line_parts(&folder, self.git.as_ref());
                div()
                    .w_full()
                    .px(px(10.))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .font_family(mono.clone())
                    .text_size(px(11.))
                    .text_color(t.fa)
                    .child(div().min_w_0().truncate().child(place))
                    .child(div().flex_none().whitespace_nowrap().child(branch))
            });

        // The search box opens the palette (⌘K).
        let search = div()
            .id("search-box")
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_palette(window, cx)))
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(30.))
            .mx(px(0.))
            .px(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.inp)
            .bg(t.s1)
            .text_size(px(12.))
            .text_color(t.fa)
            .child(icon("search", 14., t.mu))
            .child(div().flex_1().child("Search or run\u{2026}"))
            .child(key_hint("\u{2318}K", cx));

        let master_status = Some(self.master().map(|m| Status::from(m.status)).unwrap_or(Status::Idle));
        let master_row = self.nav_row(
            "nav-master",
            Route::Master,
            route.is_master_side(),
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(master_status.map(|s| glyph_tip("master-glyph", s, 14., cx)))
                    .child(div().text_size(px(10.5)).font_weight(FontWeight::NORMAL).text_color(t.fa).child("\u{2318}1"))
                    .into_any_element(),
            ),
            cx,
        );

        let needs_block = self.render_needs_block(needs, cx);

        let badge = |text: String| div().flex_none().text_size(px(11.)).font_weight(FontWeight::NORMAL).text_color(t.fa).child(text).into_any_element();
        let pending_shots = super::screenshots::pending_count(&self.screenshots, super::screenshots::ReviewPage::Screenshots);
        let pending_designs = super::screenshots::pending_count(&self.screenshots, super::screenshots::ReviewPage::Designs);
        let work = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().px(px(6.)).pb(px(3.)).child(section_label("Work", cx)))
            .child(self.nav_row("nav-tasks", Route::Tasks, route == Route::Tasks, Some(badge(counts[0].to_string())), cx))
            .child(self.nav_row("nav-notes", Route::Notes, route == Route::Notes, None, cx))
            .child(self.nav_row(
                "nav-designs",
                Route::Designs,
                route == Route::Designs,
                (pending_designs > 0).then(|| tag(format!("{pending_designs} to review"), TagKind::Neutral, None, cx).into_any_element()),
                cx,
            ))
            .child(self.nav_row(
                "nav-screenshots",
                Route::Screenshots,
                route == Route::Screenshots,
                (pending_shots > 0).then(|| tag(format!("{pending_shots} to review"), TagKind::Neutral, None, cx).into_any_element()),
                cx,
            ))
            .child(self.nav_row(
                "nav-code",
                Route::Code,
                route == Route::Code,
                Some(match figures::code_badge(self.lines.as_ref(), counts[1], self.git.as_ref().map_or(0, |g| g.dirty)) {
                    figures::CodeBadge::Lines { added, removed, stale } => div()
                        .flex()
                        .flex_none()
                        .items_baseline()
                        .gap(px(2.))
                        .text_size(px(11.))
                        .font_family(mono.clone())
                        .when(stale, |row| row.child(div().text_color(t.fa).child(figures::STALE_MARK)))
                        .child(lines_span(added, removed, cx))
                        .into_any_element(),
                    other => badge(figures::code_badge_text(&other).unwrap_or_default()),
                }),
                cx,
            ))
            .child(self.nav_row(
                "nav-workflows",
                Route::Workflows,
                route == Route::Workflows,
                (counts[2] > 0).then(|| tag(format!("{} to review", counts[2]), TagKind::Neutral, None, cx).into_any_element()),
                cx,
            ))
            .child(self.nav_row("nav-usage", Route::Usage, route == Route::Usage, None, cx));

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .pb(px(10.))
            .px(px(10.))
            .gap(px(10.))
            .child(window_row)
            .child(project)
            .child(search)
            .child(master_row)
            .child(needs_block)
            .child(work)
            .child(self.render_crew(needs, cx))
            .child(self.render_sidebar_footer(cx))
    }

    /// The Needs you block: header link, up to three cards, the overflow line, or the empty form.
    fn render_needs_block(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let open = self.route == Route::NeedsYou;
        let cards = sidebar_cards(needs);
        let header = div()
            .id("needs-header")
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .py(px(2.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(if needs.is_empty() { t.fa } else { t.amb_tx })
            .when(open, |d| d.bg(t.amb_tint))
            .child(if needs.is_empty() { icon("check", 12., t.add).into_any_element() } else { glyph(Status::NeedsApproval, 10., cx).into_any_element() })
            .overflow_hidden()
            .child(div().flex_none().child("NEEDS YOU"))
            .child(div().flex_1())
            .child(if needs.is_empty() {
                div().min_w_0().truncate().text_size(px(11.)).font_weight(FontWeight::NORMAL).text_color(t.fa).child("nothing waiting").into_any_element()
            } else {
                // The count sits in a round chip; the amber ring around it breathes while anything waits, and
                // the count pops when a new item arrives.
                let pop = self.shell.pop.pop(motion::POP_PEAK);
                let chip = div().relative().flex().flex_none().items_center().justify_center().size(px(18.)).rounded_full().font_family(mono).text_size(px(11. * pop)).child(needs.len().to_string());
                motion::breathing(chip, 18., t.amb, cx)
            })
            .child(div().flex_none().text_size(px(10.5)).font_weight(FontWeight::NORMAL).text_color(t.fa).child("\u{2318}2"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.open_screen(Route::NeedsYou, cx);
            }));
        let now = motion::now_ms(cx);
        let rows: Vec<AnyElement> = self
            .needs_with_leaving(&cards.shown, true, now)
            .into_iter()
            .map(|(item, leaving)| {
                let card = div()
                    .id(SharedString::from(format!("need-card-{:?}-{}", item.kind, item.id)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.amb_line)
                    .bg(t.amb_tint)
                    .cursor_pointer()
                    .child(icon(item.icon(), 15., t.amb_tx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(item.card_title()))
                            .child(div().truncate().text_size(px(11.)).text_color(t.tx2).child(one_line(&item.text))),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_screen(Route::NeedsYou, cx);
                    }))
                    .into_any_element();
                self.card_slot(&item, "sidebar", leaving, card).into_any_element()
            })
            .collect();
        div().flex().flex_col().gap(px(4.)).child(header).children(rows).when(cards.more > 0, |col| {
            col.child(
                div()
                    .id("needs-more")
                    .px(px(8.))
                    .text_size(px(11.5))
                    .text_color(t.ac)
                    .cursor_pointer()
                    .child(format!("{} more in Needs you", cards.more))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_screen(Route::NeedsYou, cx);
                    })),
            )
        })
        .into_any_element()
    }

    /// The icon of an agent's role (the default icon when the role is unknown).
    pub(super) fn role_icon_of(&self, agent: &proto::AgentInfo) -> &'static str {
        crate::ui::icons::role_icon(self.role_list(), &agent.role)
    }

    /// One Crew row. `live` rows are indented below Master; past rows show when the agent started.
    fn crew_row(&self, agent: &proto::AgentInfo, live: bool, indent_to: Option<usize>, parent_role: Option<String>, needs: &[NeedItem], now: i64, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let id = agent.id.clone();
        let on_past = self.route == Route::Past;
        let selected = (on_past || (self.route == Route::Master && self.shell.run_tab == RunTab::Agent)) && self.selected.as_deref() == Some(agent.id.as_str());
        let indent = indent_to.map(|i| i as f32).unwrap_or(if live { agent.depth.saturating_sub(1) } else { agent.depth } as f32);
        let closed = !agent.status.is_open();
        let started = (!live).then(|| agent.created_at.as_deref().and_then(|c| time_label(c, now))).flatten();
        // The row the arrow keys are on, while the list has the focus.
        let cursor = self.shell.crew_active && self.shell.crew_cursor.as_deref() == Some(agent.id.as_str());
        let phase = self.shell.agent_phases.get(&agent.id).copied().unwrap_or(motion::Phase::DONE);
        let row = list_row(SharedString::from(format!("agent-{}", agent.id)), selected, cx)
            .when(cursor && !selected, |row| row.bg(t.s3))
            .pl(px(6. + 14. * indent))
            .child({
                // The tooltip of the glyph is the status word ("Waiting" for an idle agent that called `wait`).
                let word = agent_word(agent);
                div()
                    .id(SharedString::from(format!("crew-gt-{}", agent.id)))
                    .flex_none()
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(word).build(window, cx))
                    .child(glyph_for(SharedString::from(format!("crew-g-{}", agent.id)), Status::from(agent.status), 14.))
            })
            .child(div().flex_none().child(icon(self.role_icon_of(agent), 14., t.mu)))
            .child(div().min_w_0().truncate().text_color(if closed { t.fa } else if selected { t.tx } else { t.tx2 }).child(agent.name.clone()))
            .when(agent_waits(needs, &agent.id), |row| row.child(div().flex_none().size(px(6.)).rounded_full().bg(t.amb)))
            // The full "role changed" tag leaves the name too little room in this row: an amber icon with the tooltip instead.
            .when(agent.role_stale && !closed, |row| {
                row.child(
                    div()
                        .id(SharedString::from(format!("crew-stale-{}", agent.id)))
                        .flex_none()
                        .size(px(14.))
                        .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Role changed").build(window, cx))
                        .child(icon("refresh-cw", 14., t.amb_tx)),
                )
            })
            .children(parent_role.map(|role| div().flex_none().text_size(px(10.5)).text_color(t.fa).child(role)))
            .child(div().flex_1())
            .children(if live { model_tag(agent) } else { None }.map(|text| div().flex_none().text_size(px(10.5)).text_color(t.fa).child(text)))
            .children(started.map(|text| div().flex_none().text_size(px(10.5)).text_color(t.fa).child(text)))
            .children((live && self.usage.is_some()).then(|| div().flex_none().text_size(px(10.5)).text_color(t.fa).child(self.agent_tokens_text(&agent.id))))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                // On the Past screen a row picks the agent of its aside; elsewhere it opens the Agent tab.
                if on_past {
                    this.selected = Some(id.clone());
                    cx.notify();
                } else {
                    this.show_agent(id.clone(), cx);
                }
            }));
        motion::enter(row, phase, motion::ROW_RISE).into_any_element()
    }

    /// The agents of the Crew list in the order they are drawn.
    fn crew_ids(&self) -> Vec<String> {
        let crew = crew_split(&self.agents);
        if self.shell.crew_past {
            crew.past.iter().flat_map(|g| g.agents.iter().map(|a| a.id.clone())).collect()
        } else {
            let live: Vec<&proto::AgentInfo> = crew.live.iter().copied().filter(|a| a.parent_id.is_some()).collect();
            let split = live_split(&live);
            let open = crew.live.first().is_some_and(|m| self.shell.finished_open.contains(&m.id));
            let finished = split.finished.iter().filter(|_| open);
            split.active.iter().chain(finished).map(|a| a.id.clone()).collect()
        }
    }

    /// Where the row of an agent is among the children of the Crew list (Past has a label per group).
    fn crew_child_index(&self, id: &str) -> Option<usize> {
        if !self.shell.crew_past {
            let ids = self.crew_ids();
            let ix = ids.iter().position(|a| a == id)?;
            // The "Finished" header is one child between the active and the finished rows.
            let crew = crew_split(&self.agents);
            let live: Vec<&proto::AgentInfo> = crew.live.iter().copied().filter(|a| a.parent_id.is_some()).collect();
            let split = live_split(&live);
            return Some(if ix >= split.active.len() { ix + 1 } else { ix });
        }
        let crew = crew_split(&self.agents);
        let mut at = 0;
        for group in &crew.past {
            at += 1;
            for agent in &group.agents {
                if agent.id == id {
                    return Some(at);
                }
                at += 1;
            }
        }
        None
    }

    /// ↑ and ↓ move the cursor of the Crew list; Space (quick look) and Return open the agent as a click does.
    fn crew_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        if mods.platform || mods.control || mods.alt {
            return;
        }
        let ids = self.crew_ids();
        let at = self.shell.crew_cursor.as_ref().and_then(|c| ids.iter().position(|id| id == c));
        match event.keystroke.key.as_str() {
            "down" | "up" if !ids.is_empty() => {
                let next = match (at, event.keystroke.key.as_str()) {
                    (None, "down") => 0,
                    (None, _) => ids.len() - 1,
                    (Some(ix), "down") => (ix + 1).min(ids.len() - 1),
                    (Some(ix), _) => ix.saturating_sub(1),
                };
                self.shell.crew_cursor = Some(ids[next].clone());
                if let Some(child) = self.crew_child_index(&ids[next]) {
                    self.shell.crew_scroll.scroll_to_item(child);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "space" | "enter" => {
                let Some(id) = at.map(|ix| ids[ix].clone()) else { return };
                if self.route == Route::Past {
                    self.select_agent(id);
                } else {
                    self.show_agent(id, cx);
                }
                cx.stop_propagation();
                cx.notify();
            }
            _ => {}
        }
    }

    /// The Crew block: Live (the tree of the current run, below Master) or Past (earlier runs, by outcome).
    fn render_crew(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mono = mono_font(cx);
        let now = resume_time::now_epoch();
        let crew = crew_split(&self.agents);
        let past = self.shell.crew_past;
        // Master has its own row at the top, so the Live list starts below it.
        let live: Vec<&proto::AgentInfo> = crew.live.iter().copied().filter(|a| a.parent_id.is_some()).collect();
        let count = if past { crew.past_count() } else { live.len() };

        let mode_word = |id: &'static str, label: &'static str, active: bool, to_past: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .cursor_pointer()
                .text_size(px(11.))
                .when(active, |d| d.text_color(t.tx).font_weight(FontWeight::SEMIBOLD))
                .when(!active, |d| d.text_color(t.fa))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    // Past opens the Crew screen of past agents; Live leaves it for Master.
                    this.shell.crew_past = to_past;
                    if to_past {
                        this.open_screen(Route::Past, cx);
                    } else if this.route == Route::Past {
                        this.open_screen(Route::Master, cx);
                    }
                    cx.notify();
                }))
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .pb(px(2.))
            .child(section_label("Crew", cx))
            .child(div().font_family(mono).text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child(count.to_string()))
            .child(div().flex_1())
            .child(mode_word("crew-live", "Live", !past, false, cx))
            .child(div().text_size(px(11.)).text_color(t.fa).child("\u{b7}"))
            .child(mode_word("crew-past", "Past", past, true, cx));

        let rows: Vec<AnyElement> = if past {
            crew.past
                .iter()
                .flat_map(|group| {
                    let runs = group.agents.iter().filter(|a| a.parent_id.is_none()).count();
                    let label = div().px(px(6.)).pt(px(5.)).pb(px(1.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(format!("{} \u{b7} {runs}", group.title)).into_any_element();
                    std::iter::once(label).chain(group.agents.iter().map(|a| self.crew_row(a, false, None, None, needs, now, cx)).collect::<Vec<_>>())
                })
                .collect()
        } else {
            let split = live_split(&live);
            let mut rows: Vec<AnyElement> = split.active.iter().map(|a| self.crew_row(a, true, None, None, needs, now, cx)).collect();
            if !split.finished.is_empty() {
                let master = crew.live.first().map(|m| m.id.clone()).unwrap_or_default();
                let open = self.shell.finished_open.contains(&master);
                let mut label = div().flex().items_center().gap(px(6.)).child(format!("Finished \u{b7} {}", split.finished.len()));
                if split.failed > 0 {
                    label = label.child(div().text_color(t.red).child(format!("\u{b7} {} failed", split.failed)));
                }
                rows.push(
                    div()
                        .id("crew-finished-toggle")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.s1))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.tx2)
                        .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.fa))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if !this.shell.finished_open.remove(&master) {
                                this.shell.finished_open.insert(master.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if open {
                    for a in &split.finished {
                        let parent = a.parent_id.as_ref().and_then(|p| self.agents.iter().find(|x| &x.id == p)).map(|p| p.role.clone());
                        rows.push(self.crew_row(a, true, Some(0), parent, needs, now, cx));
                    }
                }
            }
            rows
        };
        let empty = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(60.))
            .gap(px(1.))
            .child(header)
            .child(
                div()
                    .id("crew-list")
                    .key_context("Crew")
                    .track_focus(&self.shell.crew_focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.crew_key(event, cx)))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(1.))
                    .overflow_y_scroll()
                    .track_scroll(&self.shell.crew_scroll)
                    .children(rows)
                    .when(empty, |col| {
                        col.child(
                            div()
                                .mx(px(2.))
                                .p(px(10.))
                                .rounded(px(8.))
                                .border_1()
                                .border_dashed()
                                .border_color(t.line2)
                                .text_size(px(11.5))
                                .line_height(relative(1.45))
                                .text_color(t.fa)
                                .child(if past { "Agents of earlier runs are listed here, by how they ended." } else { "Agents Master starts line up here, nested under whoever started them." }),
                        )
                    }),
            )
    }

    /// Roles, Tool servers, Settings, and the billing guard.
    fn render_sidebar_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let route = self.route;
        let foot = |id: &'static str, target: Route, tip: String, cx: &mut Context<Self>| {
            let active = route == target;
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(32.))
                .h(px(30.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(active, |d| d.bg(t.sel))
                .when(!active, |d| d.hover(|s| s.bg(t.s2)))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(icon(target.icon(), 15., if active { t.ac } else { t.mu }))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.open_screen(target, cx);
                }))
        };
        let (word_color, tip, shield) = match guard(&self.accounts) {
            Guard::Passed(names) => (t.add, format!("Billing guard: passed on {}", names_list(&names)), "shield-check"),
            Guard::Failed(failed) => (t.red, format!("Billing guard failed: {}", failed.iter().map(|(n, why)| format!("{n}: {why}")).collect::<Vec<_>>().join("; ")), "shield-alert"),
            Guard::Checking => (t.fa, "Billing guard: checking the accounts\u{2026}".to_string(), "shield-check"),
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            // The line runs the full width of the sidebar, through the 10 pt side padding of the column.
            .mx(px(-10.))
            .px(px(10.))
            .pt(px(8.))
            .border_t_1()
            .border_color(t.line)
            .child(foot("foot-roles", Route::Roles, "Roles (\u{2318}8)".into(), cx))
            .child(foot("foot-servers", Route::Servers, "Tool servers (\u{2318}9)".into(), cx))
            .child(foot("foot-settings", Route::Settings, "Settings (\u{2318},)".into(), cx))
            .child(div().flex_1())
            .child(
                div()
                    .id("billing-guard")
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(word_color)
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                    .child(icon(shield, 13., word_color))
                    .child("Billing guard"),
            )
    }

    /// The 56 pt strip: the count, the places as icons, one glyph per agent.
    fn render_sidebar_strip(&self, needs: &[NeedItem], cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let route = self.route;
        let wide_enough = super::shell::run_panel_docked(self.shell.window_width);
        let icon_btn = |id: &'static str, target: Route, height: f32, cx: &mut Context<Self>| {
            let active = match target {
                Route::Master => route.is_master_side(),
                other => route == other,
            };
            let tip = format!("{} ({})", target.title(), target.key_hint());
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(36.))
                .h(px(height))
                .rounded(px(7.))
                .cursor_pointer()
                .when(active, |d| d.bg(t.sel))
                .when(!active, |d| d.hover(|s| s.bg(t.s2)))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(icon(target.icon(), 16., if active { t.ac } else { t.mu }))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.open_screen(target, cx);
                }))
        };
        let count = needs.len();
        let waiting = if count > 0 {
            let pop = self.shell.pop.pop(motion::POP_PEAK);
            let chip = div()
                .id("strip-needs")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded_full()
                .bg(t.amb)
                .text_color(t.on_amb)
                .text_size(px(13. * pop))
                .font_weight(FontWeight::EXTRA_BOLD)
                .cursor_pointer()
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(format!("{count} {} (\u{2318}2)", if count == 1 { "item needs you" } else { "items need you" })).build(window, cx))
                .child(count.to_string())
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_screen(Route::NeedsYou, cx);
                }));
            // The ring around the chip breathes while anything waits.
            motion::breathing(chip, 32., t.amb, cx)
        } else {
            icon_btn("strip-needs", Route::NeedsYou, 32., cx).into_any_element()
        };
        let crew = crew_split(&self.agents);
        let glyphs: Vec<AnyElement> = crew
            .live
            .iter()
            .filter(|a| a.parent_id.is_some())
            .map(|a| {
                let id = a.id.clone();
                let tip = a.name.clone();
                div()
                    .id(SharedString::from(format!("strip-agent-{}", a.id)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(36.))
                    .h(px(16.))
                    .cursor_pointer()
                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                    .child(glyph_for(SharedString::from(format!("strip-g-{}", a.id)), Status::from(a.status), 12.))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_agent(id.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .min_h_0()
            .gap(px(6.))
            .pb(px(10.))
            .child(self.window_drag(div().id("strip-window-row"), cx).w_full().h(px(TRAFFIC_LIGHTS_HEIGHT)).flex_none().window_control_area(WindowControlArea::Drag))
            .when(wide_enough, |col| col.child(IconBtn::new("show-sidebar", "panel-left", "Show sidebar (\u{2318}0)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_sidebar(cx)))))
            .child(IconBtn::new("strip-search", "search", "Search or run (\u{2318}K)").on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_palette(window, cx))))
            .child(waiting)
            .child(icon_btn("strip-master", Route::Master, 32., cx))
            .child(icon_btn("strip-tasks", Route::Tasks, 32., cx))
            .child(icon_btn("strip-notes", Route::Notes, 32., cx))
            .child(icon_btn("strip-designs", Route::Designs, 32., cx))
            .child(icon_btn("strip-screenshots", Route::Screenshots, 32., cx))
            .child(icon_btn("strip-code", Route::Code, 32., cx))
            .child(icon_btn("strip-workflows", Route::Workflows, 32., cx))
            .child(icon_btn("strip-usage", Route::Usage, 32., cx))
            .child(div().w(px(24.)).h(px(1.)).flex_none().bg(t.line))
            .child(
                div()
                    .id("strip-crew")
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scrolls.handle("strip-crew"))
                    .children(glyphs),
            )
            .child(icon_btn("strip-roles", Route::Roles, 30., cx))
            .child(icon_btn("strip-servers", Route::Servers, 30., cx))
            .child(icon_btn("strip-settings", Route::Settings, 30., cx))
    }
}

/// `~/code/harbor · main ↑2`: the folder, then the branch and how far it is ahead of or behind its
/// remote. Detached: the short commit. No repository, or no summary yet: the folder alone.
#[cfg(test)]
pub fn project_line(folder: &str, git: Option<&proto::GitSummary>) -> String {
    let (folder, branch) = project_line_parts(folder, git);
    format!("{folder}{branch}")
}

/// The same line in two parts: the folder, and ` · main ↑2` (empty without a branch). The sidebar
/// shortens the folder when the line is too long, never the branch.
pub fn project_line_parts(folder: &str, git: Option<&proto::GitSummary>) -> (String, String) {
    let none = || (folder.to_string(), String::new());
    let Some(git) = git.filter(|g| g.repo) else { return none() };
    let place = match (&git.branch, &git.head) {
        (Some(branch), _) => branch.clone(),
        (None, Some(head)) if git.detached => head.clone(),
        _ => return none(),
    };
    let mut line = format!(" \u{b7} {place}");
    if git.ahead > 0 {
        line.push_str(&format!(" \u{2191}{}", git.ahead));
    }
    if git.behind > 0 {
        line.push_str(&format!(" \u{2193}{}", git.behind));
    }
    (folder.to_string(), line)
}

/// Puts a text on one line.
pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The model of a live Crew row: the family name in `model` and the tier when it is not the usual one.
fn model_tag(agent: &proto::AgentInfo) -> Option<String> {
    model_tag_of(&agent.model, agent.tier)
}

fn model_tag_of(model: &str, tier: Option<proto::Tier>) -> Option<String> {
    let lower = model.to_lowercase();
    let family = ["haiku", "sonnet", "opus", "fable"].into_iter().find(|f| lower.contains(f))?;
    Some(match tier {
        Some(proto::Tier::Mechanical) => format!("{family} \u{b7} mechanical"),
        Some(proto::Tier::Hard) => format!("{family} \u{b7} hard"),
        _ => family.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::model_tag_of;
    use metal_protocol::Tier;

    #[test]
    fn model_tag_names_family_and_tier() {
        assert_eq!(model_tag_of("claude-sonnet-5-5", Some(Tier::Normal)).as_deref(), Some("sonnet"));
        assert_eq!(model_tag_of("claude-sonnet-5-5", None).as_deref(), Some("sonnet"));
        assert_eq!(model_tag_of("claude-haiku-4-5", Some(Tier::Mechanical)).as_deref(), Some("haiku \u{b7} mechanical"));
        assert_eq!(model_tag_of("claude-sonnet-5-5", Some(Tier::Hard)).as_deref(), Some("sonnet \u{b7} hard"));
        assert_eq!(model_tag_of("gpt-x", Some(Tier::Hard)), None);
    }

    use super::project_line;
    use metal_protocol::GitSummary;

    fn summary(branch: Option<&str>, ahead: u32, behind: u32) -> GitSummary {
        GitSummary {
            repo: true,
            reason: None,
            branch: branch.map(String::from),
            detached: branch.is_none(),
            head: Some("a1b2c3d".into()),
            upstream: Some("origin/main".into()),
            ahead,
            behind,
            remote: Some("origin".into()),
            dirty: 0,
            staged: 0,
            operation: None,
            fetched_at: None,
            gh_installed: true,
        }
    }

    #[test]
    fn the_project_line_names_the_branch_and_how_far_it_is_from_the_remote() {
        let folder = "~/code/harbor";
        assert_eq!(project_line(folder, None), folder);
        assert_eq!(project_line(folder, Some(&summary(Some("main"), 2, 0))), "~/code/harbor \u{b7} main \u{2191}2");
        assert_eq!(project_line(folder, Some(&summary(Some("main"), 2, 1))), "~/code/harbor \u{b7} main \u{2191}2 \u{2193}1");
        assert_eq!(project_line(folder, Some(&summary(Some("main"), 0, 0))), "~/code/harbor \u{b7} main");
        assert_eq!(project_line(folder, Some(&summary(None, 0, 0))), "~/code/harbor \u{b7} a1b2c3d");
        let no_repo = GitSummary { repo: false, branch: None, head: None, ..summary(None, 0, 0) };
        assert_eq!(project_line(folder, Some(&no_repo)), folder);
    }
}
