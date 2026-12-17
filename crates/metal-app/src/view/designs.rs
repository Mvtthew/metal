//! The Designs screen: mockups the Designer made, to approve before the work starts. It is the
//! review page of `screenshots.rs` for items of kind Mockup; this file holds what mockups add: the
//! HTML button, the version stepper, the task tags and Approve all.

use gpui_kit::prelude::*;
use gpui_kit::*;
use metal_protocol::{Command, Screenshot, ScreenshotDecision, ScreenshotKind, ScreenshotStatus, Task, TaskDesign};

use super::screenshots::{ReviewPage, ScreenshotFilter, filtered};
use super::{AppView, resume_time, screen_state};
use crate::ui::components::{Btn, BtnKind, BtnSize, TagKind, card, tag};
use crate::ui::theme::tokens;

/// The mockups of the same screen as `s`, oldest first: the versions the stepper walks through.
pub fn versions_of<'a>(all: &'a [Screenshot], s: &Screenshot) -> Vec<&'a Screenshot> {
    let mut list: Vec<&Screenshot> = all.iter().filter(|x| x.kind == ScreenshotKind::Mockup && x.screen == s.screen).collect();
    list.sort_by_key(|x| resume_time::parse_iso(&x.created_at).map_or(0, |t| t.epoch));
    list
}

/// A task that waits for its design, with the state of its mockups.
#[derive(Debug, PartialEq, Eq)]
pub struct BlockedTask {
    pub id: u64,
    pub title: String,
    pub pending: usize,
    pub rejected: usize,
    /// No mockup is linked to the task yet.
    pub unsubmitted: bool,
}

/// The tasks with `design == Required`, with how many of their mockups wait, were rejected (and not
/// redone) or do not exist yet.
pub fn blocked_tasks(tasks: &[Task], all: &[Screenshot]) -> Vec<BlockedTask> {
    tasks
        .iter()
        .filter(|t| t.design == TaskDesign::Required)
        .map(|t| {
            let linked: Vec<&Screenshot> = all.iter().filter(|s| s.kind == ScreenshotKind::Mockup && s.task_ids.contains(&t.id)).collect();
            let pending = linked.iter().filter(|s| s.status == ScreenshotStatus::Pending).count();
            // A rejected version that has a newer one is not counted: the Designer already redid it.
            let rejected = linked
                .iter()
                .filter(|s| s.status == ScreenshotStatus::Rejected && versions_of(all, s).last().is_some_and(|l| l.id == s.id))
                .count();
            BlockedTask { id: t.id, title: t.title.clone(), pending, rejected, unsubmitted: linked.is_empty() }
        })
        .collect()
}

/// "2 to review · 1 rejected", or "no mockups yet".
pub fn blocked_line(b: &BlockedTask) -> String {
    if b.unsubmitted {
        return "no mockups submitted yet".into();
    }
    let mut parts = Vec::new();
    if b.pending > 0 {
        parts.push(format!("{} to review", b.pending));
    }
    if b.rejected > 0 {
        parts.push(format!("{} rejected", b.rejected));
    }
    if parts.is_empty() {
        parts.push("waiting for the Designer".into());
    }
    parts.join(" \u{b7} ")
}

/// The tag a task shows for its design state; nothing for `None`.
pub fn design_tag(design: TaskDesign) -> Option<(&'static str, TagKind)> {
    match design {
        TaskDesign::None => None,
        TaskDesign::Required => Some(("needs design", TagKind::Amber)),
        TaskDesign::Approved => Some(("design approved", TagKind::Success)),
        TaskDesign::Skipped => Some(("design skipped", TagKind::Neutral)),
    }
}

/// The ids of the mockups that wait for a decision.
pub fn pending_ids(all: &[Screenshot]) -> Vec<String> {
    all.iter().filter(|s| s.kind == ScreenshotKind::Mockup && s.status == ScreenshotStatus::Pending).map(|s| s.id.clone()).collect()
}

impl AppView {
    /// The Designs page.
    pub(super) fn render_designs(&self, cx: &mut Context<AppView>) -> AnyElement {
        let pending = pending_ids(&self.screenshots);
        let approve_all = Btn::new("designs-approve-all", "Approve all")
            .kind(BtnKind::NeedsYou)
            .size(BtnSize::Small)
            .icon("check-check")
            .disabled(pending.is_empty())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.approve_all_designs(cx)))
            .into_any_element();
        let blocked = blocked_tasks(self.memory_tasks(), &self.screenshots);
        let review = self.render_review(ReviewPage::Designs, vec![approve_all], cx);
        if blocked.is_empty() {
            return review;
        }
        let band = self.render_blocked_band(&blocked, cx);
        div().flex().flex_col().size_full().min_h_0().child(band).child(div().flex().flex_col().flex_1().min_h_0().child(review)).into_any_element()
    }

    /// The tasks that wait for design, each with Skip design (two steps: it cannot be undone here).
    fn render_blocked_band(&self, blocked: &[BlockedTask], cx: &mut Context<AppView>) -> AnyElement {
        let t = tokens(cx);
        let armed = screen_state::with(cx, |s| s.designs_skip_armed);
        let mut col = div().flex().flex_col().gap(px(6.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Waiting for design"));
        for b in blocked {
            let id = b.id;
            let is_armed = armed == Some(id);
            let button = if is_armed {
                Btn::new(("design-skip", id as usize), "Skip, build without mockups?").kind(BtnKind::ConfirmDestructive).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    screen_state::with(cx, |s| s.designs_skip_armed = None);
                    this.skip_design(id, cx);
                }))
            } else {
                Btn::new(("design-skip", id as usize), "Skip design").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    screen_state::with(cx, |s| s.designs_skip_armed = Some(id));
                    cx.notify();
                }))
            };
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.tx).child(format!("#{} {}", b.id, b.title)))
                    .child(div().flex_none().text_size(px(11.5)).text_color(t.tx2).child(blocked_line(b)))
                    .child(button),
            );
        }
        div().flex_none().px(px(16.)).pt(px(12.)).child(card(cx).child(col)).into_any_element()
    }

    fn skip_design(&mut self, task_id: u64, cx: &mut Context<Self>) {
        if self.request(Command::DesignSkip { task_id }).is_none() {
            self.screenshot_error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    /// Approves every mockup that waits, with no note and no regions.
    fn approve_all_designs(&mut self, cx: &mut Context<Self>) {
        for id in pending_ids(&self.screenshots) {
            if self.screenshot_pending.values().any(|v| *v == id) {
                continue;
            }
            self.send_screenshot(id.clone(), Command::ScreenshotReview { id, decision: ScreenshotDecision::Approve, note: None, regions: Vec::new() }, cx);
        }
    }

    /// The version stepper and the task tags under the title of a mockup.
    pub(super) fn design_header_extras(&self, s: &Screenshot, cx: &mut Context<AppView>) -> AnyElement {
        let t = tokens(cx);
        let versions = versions_of(&self.screenshots, s);
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
        if versions.len() > 1 {
            row = row.child(div().text_size(px(11.5)).text_color(t.tx2).child("Version"));
            for (i, v) in versions.iter().enumerate() {
                let id = v.id.clone();
                row = row.child(
                    Btn::new(("design-version", i), format!("v{}", i + 1)).kind(if v.id == s.id { BtnKind::Outline } else { BtnKind::Ghost }).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        // An older version is usually decided: make sure the tab lists it.
                        let filter = screen_state::with(cx, |st| st.screenshots_filter);
                        if !filtered(&this.screenshots, filter, ReviewPage::Designs).iter().any(|x| x.id == id) {
                            screen_state::with(cx, |st| st.screenshots_filter = ScreenshotFilter::All);
                        }
                        this.screenshot_selected = Some(id.clone());
                        cx.notify();
                    })),
                );
            }
        }
        if !s.task_ids.is_empty() {
            row = row.child(div().text_size(px(11.5)).text_color(t.tx2).child("For"));
            for id in &s.task_ids {
                row = row.child(tag(format!("#{id}"), TagKind::Neutral, None, cx));
            }
        }
        row.into_any_element()
    }

    /// The Open HTML button of a mockup that has a live HTML file.
    pub(super) fn design_open_html(&self, path: String) -> Btn {
        Btn::new("design-open-html", "Open HTML").kind(BtnKind::Ghost).size(BtnSize::Small).icon("globe").on_click(move |_, _, cx| cx.open_with_system(std::path::Path::new(&path)))
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockedTask, blocked_line, blocked_tasks, design_tag, pending_ids, versions_of};
    use metal_protocol::{Task, TaskDesign, TaskStatus};
    use metal_protocol::{Screenshot, ScreenshotKind, ScreenshotSource, ScreenshotStatus};

    fn mock(id: &str, screen: &str, status: ScreenshotStatus, time: &str) -> Screenshot {
        Screenshot {
            id: id.into(),
            run_id: "r".into(),
            agent_id: "a".into(),
            agent: "Designer".into(),
            screen: screen.into(),
            title: "T".into(),
            note: String::new(),
            path: "/tmp/x.png".into(),
            reference_path: None,
            width: 0,
            height: 0,
            source: ScreenshotSource::File,
            status,
            verdict_note: String::new(),
            regions: vec![],
            waiting: false,
            created_at: format!("2026-12-07T{time}:00.000+01:00"),
            decided_at: None,
            kind: ScreenshotKind::Mockup,
            html_path: None,
            task_ids: vec![],
        }
    }

    #[test]
    fn versions_are_the_mockups_of_one_screen_oldest_first() {
        let mut shot = mock("s", "home", ScreenshotStatus::Pending, "09:30");
        shot.kind = ScreenshotKind::Screenshot;
        let list = [mock("c", "home", ScreenshotStatus::Pending, "11:00"), mock("a", "home", ScreenshotStatus::Rejected, "09:00"), mock("o", "other", ScreenshotStatus::Pending, "10:00"), shot];
        let ids: Vec<&str> = versions_of(&list, &list[0]).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
    }

    #[test]
    fn approve_all_takes_only_pending_mockups() {
        let mut shot = mock("s", "home", ScreenshotStatus::Pending, "09:30");
        shot.kind = ScreenshotKind::Screenshot;
        let list = [mock("a", "home", ScreenshotStatus::Pending, "09:00"), mock("b", "home", ScreenshotStatus::Approved, "10:00"), shot];
        assert_eq!(pending_ids(&list), ["a"]);
    }

    fn task(id: u64, design: TaskDesign) -> Task {
        Task { design, needs_design: false, id, title: format!("T{id}"), detail: None, status: TaskStatus::Todo, owner_id: None, owner: None, created_by: "x".into(), note: None, created_at: "t".into(), updated_at: "t".into(), needs: vec![], files: vec![], tier: None }
    }

    #[test]
    fn blocked_tasks_count_their_mockups() {
        let mut p = mock("p", "home", ScreenshotStatus::Pending, "11:00");
        p.task_ids = vec![1];
        let mut old = mock("o", "home", ScreenshotStatus::Rejected, "09:00");
        old.task_ids = vec![1];
        let mut rej = mock("r", "other", ScreenshotStatus::Rejected, "10:00");
        rej.task_ids = vec![2];
        let tasks = [task(1, TaskDesign::Required), task(2, TaskDesign::Required), task(3, TaskDesign::Required), task(4, TaskDesign::Approved)];
        let b = blocked_tasks(&tasks, &[p, old, rej]);
        assert_eq!(b.len(), 3);
        assert_eq!((b[0].pending, b[0].rejected, b[0].unsubmitted), (1, 0, false));
        assert_eq!((b[1].pending, b[1].rejected), (0, 1));
        assert!(b[2].unsubmitted);
        assert_eq!(blocked_line(&b[0]), "1 to review");
        assert_eq!(blocked_line(&b[1]), "1 rejected");
        assert_eq!(blocked_line(&BlockedTask { id: 3, title: "x".into(), pending: 0, rejected: 0, unsubmitted: true }), "no mockups submitted yet");
    }

    #[test]
    fn design_tag_text() {
        assert!(design_tag(TaskDesign::None).is_none());
        assert_eq!(design_tag(TaskDesign::Required).unwrap().0, "needs design");
        assert_eq!(design_tag(TaskDesign::Approved).unwrap().0, "design approved");
        assert_eq!(design_tag(TaskDesign::Skipped).unwrap().0, "design skipped");
    }
}
