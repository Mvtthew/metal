//! The fields of a step form (screens.md 3.24, the step aside): kind, title, role and worktree,
//! prompt, the steps it depends on, and what it repeats over. The same fields serve a step added to
//! a run (with Save and Cancel) and a step of the editor's draft (every change is the draft).

use std::rc::Rc;

use super::*;
use crate::ui::components::{mono_font, Btn, BtnKind, Notice, NoticeKind, seg_group, seg_item};
use crate::ui::forms::{IconMenu, MenuEntry, MenuOption, Select, TextArea, TextField};
use crate::ui::icons::icon;
use crate::ui::theme::tokens;

/// How a choice of a select changes the values of the form.
type Pick1 = Rc<dyn Fn(&mut FormValues, Option<String>)>;

/// The label a select shows for the current choice among `options` (id, label); `none` when nothing is chosen.
pub fn choice_label(current: Option<&str>, options: &[(String, String)], none: &str) -> String {
    match current {
        None => none.to_string(),
        Some(id) => options.iter().find(|(o, _)| o == id).map_or_else(|| id.to_string(), |(_, label)| label.clone()),
    }
}

/// The steps "Depends on" can still add: the offered ones that are not needed yet.
pub fn addable_needs<'a>(offered: &'a [(String, String)], needed: &[String]) -> Vec<&'a (String, String)> {
    offered.iter().filter(|(id, _)| !needed.contains(id)).collect()
}

/// What the prompt box is called for a kind of step.
pub fn prompt_label(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Agent => "Prompt",
        StepKind::Gate => "Text shown at the gate",
        StepKind::Workflow => "Extra input for the workflow (optional)",
    }
}

impl AppView {
    /// The form of a step of a run, in the lower area of its page: a new step, or the edit of a
    /// pending one, with Add step or Save and Cancel.
    pub(in crate::view) fn render_run_step_form(&self, run: &WorkflowRun, form: &Form, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let editing = match &form.mode {
            FormMode::Add => None,
            FormMode::Edit(id) => Some(id.as_str()),
        };
        let labelled = |steps: Vec<&StepRun>| {
            steps
                .into_iter()
                .map(|s| {
                    let ix = run.steps.iter().position(|o| o.id == s.id).unwrap_or(0);
                    (s.id.clone(), step_label(ix, &s.title))
                })
                .collect::<Vec<_>>()
        };
        let busy = self.workflows.busy(|c| matches!(c, Call::EditForm { run_id, .. } if *run_id == run.id));
        let spec = FormSpec {
            target: FormTarget::Run,
            heading: if editing.is_some() { "Edit step".into() } else { "Add step".into() },
            id_text: editing.map(str::to_string),
            kind_choice: editing.is_none(),
            values: form.values.clone(),
            title: &form.title,
            prompt: &form.prompt,
            roles: role_choices(&self.workflows.roles, form.values.role.as_deref()),
            first_role: self.workflows.roles.first().map(|r| r.name.clone()),
            workflows: workflow_choices(&self.workflows.workflows, &run.name, form.values.workflow.as_deref()),
            first_workflow: workflow_choices(&self.workflows.workflows, &run.name, None).into_iter().next(),
            needs: labelled(need_choices(&run.steps, editing)),
            agents: labelled(agent_choices(&run.steps, editing)),
            save: Some((if editing.is_some() { "Save" } else { "Add step" }, busy)),
            error: self.workflows.errors.get(&ErrorKey::Form(run.id.clone())).cloned(),
        };
        div()
            .flex()
            .px(px(18.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(11.))
                    .w_full()
                    .max_w(px(560.))
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.s1)
                    .child(self.render_form_fields(spec, cx)),
            )
            .into_any_element()
    }

    /// The fields of a step form.
    pub(in crate::view) fn render_form_fields(&self, spec: FormSpec, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let me = cx.entity();
        let target = spec.target;
        let values = spec.values.clone();
        let agent = values.kind == StepKind::Agent;
        let workflow = values.kind == StepKind::Workflow;

        // A select over (id, label) options; None is offered first when `none` is given.
        let select = |id: &'static str, label: &'static str, current: String, options: Vec<(Option<String>, String)>, checked: Option<String>, pick: Pick1| {
            let me = me.clone();
            Select::new(id, current).label(label).menu(move || {
                options
                    .iter()
                    .map(|(value, text)| {
                        let (me, pick, value) = (me.clone(), pick.clone(), value.clone());
                        MenuEntry::item(MenuOption::new(text.clone()).checked(value == checked).on_click(move |_, _, cx| {
                            let (pick, value) = (pick.clone(), value.clone());
                            me.update(cx, |this, cx| this.change_form_values(target, cx, move |v| pick(v, value)));
                        }))
                    })
                    .collect()
            })
        };

        let kinds = spec.kind_choice.then(|| {
            let items = [("Agent", StepKind::Agent), ("Gate", StepKind::Gate), ("Workflow", StepKind::Workflow)]
                .into_iter()
                .enumerate()
                .map(|(ix, (label, kind))| {
                    let (first_role, first_workflow) = (spec.first_role.clone(), spec.first_workflow.clone());
                    seg_item(("wf-form-kind", ix), label.to_string(), values.kind == kind, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let (first_role, first_workflow) = (first_role.clone(), first_workflow.clone());
                            this.change_form_values(target, cx, move |v| {
                                v.kind = kind;
                                if kind == StepKind::Agent && v.role.is_none() {
                                    v.role = first_role;
                                }
                                if kind == StepKind::Workflow && v.workflow.is_none() {
                                    v.workflow = first_workflow;
                                }
                            });
                        }))
                        .into_any_element()
                })
                .collect();
            div().flex().flex_col().gap(px(4.)).child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child("Kind")).child(div().flex().child(seg_group(items, cx)))
        });

        let role_options: Vec<(String, String)> = spec.roles.iter().map(|r| (r.clone(), r.clone())).collect();
        let role_select = agent.then(|| {
            let options = role_options.iter().map(|(id, label)| (Some(id.clone()), label.clone())).collect();
            div().flex_1().min_w(px(120.)).child(select(
                "wf-form-role",
                "Role",
                values.role.clone().unwrap_or_else(|| "Choose\u{2026}".into()),
                options,
                values.role.clone(),
                Rc::new(|v: &mut FormValues, value| v.role = value),
            ))
        });
        let worktree_select = agent.then(|| {
            let options = std::iter::once((None, "None".to_string())).chain(spec.agents.iter().map(|(id, label)| (Some(id.clone()), label.clone()))).collect();
            div().flex_1().min_w(px(120.)).child(select(
                "wf-form-tree",
                "Works in the worktree of",
                choice_label(values.worktree.as_deref(), &spec.agents, "None"),
                options,
                values.worktree.clone(),
                Rc::new(|v: &mut FormValues, value| v.worktree = value),
            ))
        });
        let workflow_select = workflow.then(|| {
            let names: Vec<(String, String)> = spec.workflows.iter().map(|w| (w.clone(), w.clone())).collect();
            let options = names.iter().map(|(id, label)| (Some(id.clone()), label.clone())).collect();
            div().child(select(
                "wf-form-workflow",
                "Workflow",
                values.workflow.clone().unwrap_or_else(|| if names.is_empty() { "No other valid workflow".into() } else { "Choose\u{2026}".into() }),
                options,
                values.workflow.clone(),
                Rc::new(|v: &mut FormValues, value| v.workflow = value),
            ))
        });
        let for_each_select = (agent || workflow).then(|| {
            let options = std::iter::once((None, "None".to_string())).chain(spec.agents.iter().map(|(id, label)| (Some(id.clone()), label.clone()))).collect();
            div().child(select(
                "wf-form-each",
                "For each item from",
                choice_label(values.for_each.as_deref(), &spec.agents, "None"),
                options,
                values.for_each.clone(),
                Rc::new(|v: &mut FormValues, value| v.choose_for_each(value.as_deref())),
            ))
        });

        // Depends on: one chip per step needed (x takes it away), and a menu to add another.
        let chips: Vec<AnyElement> = values
            .needs
            .iter()
            .enumerate()
            .map(|(ix, id)| {
                let picked = id.clone();
                div()
                    .id(("wf-form-need", ix))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(20.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(t.line2)
                    .bg(t.s2)
                    .text_size(px(11.))
                    .text_color(t.tx2)
                    .cursor_pointer()
                    .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Stop depending on this step").build(window, cx))
                    .child(icon("x", 12., t.mu))
                    .child(choice_label(Some(id), &spec.needs, id))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let picked = picked.clone();
                        this.change_form_values(target, cx, move |v| v.toggle_need(&picked));
                    }))
                    .into_any_element()
            })
            .collect();
        let addable: Vec<(String, String)> = addable_needs(&spec.needs, &values.needs).into_iter().cloned().collect();
        let depends = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child("Depends on"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(chips)
                    .when(values.needs.is_empty(), |row| row.child(div().text_size(px(12.)).text_color(t.mu).child(if spec.needs.is_empty() { "There is no other step." } else { "Nothing: it starts first." })))
                    .when(!addable.is_empty(), |row| {
                        let me = me.clone();
                        row.child(IconMenu::new("wf-form-need-add", "plus", "Add a step it depends on").menu(move || {
                            addable
                                .iter()
                                .map(|(id, label)| {
                                    let (me, id) = (me.clone(), id.clone());
                                    MenuEntry::item(MenuOption::new(label.clone()).on_click(move |_, _, cx| {
                                        let id = id.clone();
                                        me.update(cx, |this, cx| this.change_form_values(target, cx, move |v| v.toggle_need(&id)));
                                    }))
                                })
                                .collect::<Vec<MenuEntry>>()
                        }))
                    }),
            );

        let save = spec.save.map(|(label, busy)| {
            div()
                .flex()
                .gap(px(8.))
                .child(Btn::new("wf-form-save", label).kind(BtnKind::Primary).disabled(busy).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.save_form_target(target, cx))))
                .child(Btn::new("wf-form-cancel", "Cancel").kind(BtnKind::Ghost).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.close_form_target(target, cx))))
        });

        div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(spec.heading))
                    .when_some(spec.id_text, |row, id| row.child(div().min_w_0().truncate().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(id))),
            )
            .children(kinds)
            .child(TextField::new(spec.title).label("Title"))
            .when(agent, |col| col.child(div().flex().flex_wrap().gap(px(10.)).children(role_select).children(worktree_select)))
            .children(workflow_select)
            .child(TextArea::new(spec.prompt).label(prompt_label(values.kind)).rows(4))
            .child(depends)
            .children(for_each_select)
            .when_some(spec.error, |col, error| col.child(Notice::new("wf-form-error", NoticeKind::Error, error)))
            .children(save)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{addable_needs, choice_label, prompt_label};
    use core::prelude::v1::test;
    use metal_protocol::StepKind;

    fn options() -> Vec<(String, String)> {
        vec![("a".into(), "1 \u{b7} Collect".into()), ("b".into(), "2 \u{b7} Write".into())]
    }

    #[test]
    fn a_select_shows_the_label_of_the_choice_or_the_word_for_none() {
        assert_eq!(choice_label(None, &options(), "None"), "None");
        assert_eq!(choice_label(Some("b"), &options(), "None"), "2 \u{b7} Write");
        // A step that is gone shows its id rather than nothing.
        assert_eq!(choice_label(Some("zz"), &options(), "None"), "zz");
    }

    #[test]
    fn depends_on_offers_only_the_steps_not_needed_yet() {
        let offered = options();
        let left = addable_needs(&offered, &["a".to_string()]);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, "b");
        assert!(addable_needs(&offered, &["a".to_string(), "b".to_string()]).is_empty());
    }

    #[test]
    fn the_prompt_is_named_after_the_kind() {
        assert_eq!(prompt_label(StepKind::Agent), "Prompt");
        assert_eq!(prompt_label(StepKind::Gate), "Text shown at the gate");
        assert!(prompt_label(StepKind::Workflow).starts_with("Extra input"));
    }
}
