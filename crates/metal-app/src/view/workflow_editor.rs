//! The editor of workflow files, a part of the Workflows screen: a draft of a library file that is
//! held in the app, the operations on it (the same rules as the edits of a run), and its
//! rendering. Nothing is sent before Save. The pure parts come first and are unit tested.

use super::workflow_graph::{self, CARD_H};
use super::workflow_library;
use super::*;
use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, Notice, NoticeKind, SaveScope, TagKind, confirmation, empty_state, mono_font, scope_switch, tag};
use crate::ui::feedback::{disk_changed_strip, modal, unsaved_strip};
use crate::ui::forms::{IconMenu, MenuEntry, MenuOption, TextField};
use crate::ui::glyph::glyph;
use crate::ui::icons::icon;
use crate::ui::layout::{HeaderSpec, declare_header};
use crate::ui::theme::tokens;
use gpui_kit::component::input::InputEvent;
use proto::{DefStep, RoleScope, WorkflowInput, WorkflowWriteResult};

// ---- the draft ------------------------------------------------------------------

/// The step of a library file as the draft holds it.
pub fn def_step_of(step: &StepDef) -> DefStep {
    DefStep {
        id: step.id.clone(),
        title: step.title.clone(),
        kind: step.kind,
        role: step.role.clone(),
        prompt: step.prompt.clone(),
        needs: step.needs.clone(),
        in_worktree_of: step.in_worktree_of.clone(),
        for_each: step.for_each.clone(),
        workflow: step.workflow.clone(),
    }
}

/// The draft of a library file: what the editor starts from.
pub fn draft_of(def: &WorkflowDef) -> WorkflowInput {
    WorkflowInput { description: def.description.clone(), steps: def.steps.iter().map(def_step_of).collect() }
}

/// The `workflow` of a `workflow.write` request: the description box and the steps of the draft.
pub fn request_input(description: &str, steps: &[DefStep]) -> WorkflowInput {
    WorkflowInput { description: description.trim().to_string(), steps: steps.to_vec() }
}

/// Whether the draft differs from what was loaded.
pub fn is_dirty(current: &WorkflowInput, base: &WorkflowInput) -> bool {
    current != base
}

/// The values of the step form for a step of the draft.
pub fn values_of_def(step: &DefStep) -> FormValues {
    FormValues {
        kind: step.kind,
        role: step.role.clone(),
        needs: step.needs.clone(),
        for_each: step.for_each.clone(),
        worktree: step.in_worktree_of.clone(),
        workflow: step.workflow.clone(),
    }
}

/// A step id made from a title, as the sidecar makes it: lowercase, other characters as "-", at
/// most 30 characters, "step" when nothing is left; "-2", "-3"... when taken.
pub fn slug_id(title: &str, taken: &[&str]) -> String {
    let mut base = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            base.push(c);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let base: String = base.trim_start_matches('-').chars().take(30).collect();
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "step" } else { base };
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken.contains(&id.as_str())).unwrap_or_default()
}

/// "Add approval gate before": a gate right before the step. It waits for what the step waited
/// for; the step then waits for the gate (and still for the step it repeats over). Returns the
/// id of the gate. Only an agent or workflow step has one.
pub fn gate_before(steps: &mut Vec<DefStep>, id: &str) -> Result<String, String> {
    let Some(at) = steps.iter().position(|s| s.id == id) else { return Err(format!("There is no step \"{id}\".")) };
    if steps[at].kind == StepKind::Gate {
        return Err(format!("{} is a gate already.", steps[at].title));
    }
    let title = format!("Approve before {}", steps[at].title);
    let taken: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    let gate_id = slug_id(&title, &taken);
    let gate = DefStep {
        id: gate_id.clone(),
        title,
        kind: StepKind::Gate,
        role: None,
        prompt: String::new(),
        needs: steps[at].needs.clone(),
        in_worktree_of: None,
        for_each: None,
        workflow: None,
    };
    let held = &mut steps[at];
    held.needs = match &held.for_each {
        Some(source) => vec![source.clone(), gate_id.clone()],
        None => vec![gate_id.clone()],
    };
    steps.insert(at, gate);
    Ok(gate_id)
}

/// "Remove": refused while another step repeats over the step or works in its worktree; the steps
/// that needed it get what it needed.
pub fn remove_step(steps: &mut Vec<DefStep>, id: &str) -> Result<(), String> {
    let Some(at) = steps.iter().position(|s| s.id == id) else { return Err(format!("There is no step \"{id}\".")) };
    if let Some(other) = steps.iter().find(|s| s.for_each.as_deref() == Some(id)) {
        return Err(format!("{} cannot be removed: {} repeats over it.", steps[at].title, other.title));
    }
    if let Some(other) = steps.iter().find(|s| s.in_worktree_of.as_deref() == Some(id)) {
        return Err(format!("{} cannot be removed: {} works in its worktree.", steps[at].title, other.title));
    }
    let gone = steps.remove(at);
    for step in steps.iter_mut().filter(|s| s.needs.contains(&gone.id)) {
        let mut needs: Vec<String> = Vec::new();
        for need in step.needs.iter().flat_map(|n| if *n == gone.id { gone.needs.clone() } else { vec![n.clone()] }) {
            if !needs.contains(&need) {
                needs.push(need);
            }
        }
        step.needs = needs;
    }
    Ok(())
}

/// The ids of the steps that depend on `id`, directly or through other steps: `needs` and
/// `for_each` both count. Such a step cannot be something `id` needs.
pub fn dependents(steps: &[DefStep], id: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    loop {
        let more: Vec<String> = steps
            .iter()
            .filter(|s| s.id != id && !found.contains(&s.id))
            .filter(|s| {
                let depends_on = |t: &str| t == id || found.iter().any(|f| f == t);
                s.needs.iter().any(|n| depends_on(n)) || s.for_each.as_deref().is_some_and(depends_on)
            })
            .map(|s| s.id.clone())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

// ---- names and scopes -------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameProblem {
    Empty,
    Start,
    Chars,
    TooLong,
    Taken,
}

/// The longest name of a new workflow.
pub const NAME_MAX: usize = 40;

impl NameProblem {
    /// The line under the name box; nothing is said about an empty name.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Empty => None,
            Self::Start => Some("The name starts with a letter or a digit."),
            Self::Chars => Some("Use lowercase letters, digits and dashes only."),
            Self::TooLong => Some("At most 40 characters."),
            Self::Taken => Some("A workflow with this name exists in this place already."),
        }
    }
}

/// The name pattern of the sidecar for a new file: `^[a-z0-9][a-z0-9-]{0,39}$`, and not a name
/// that `taken` (the files of that scope) has.
pub fn name_problem(name: &str, taken: &[&str]) -> Option<NameProblem> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return Some(NameProblem::Empty) };
    if first == '-' {
        return Some(NameProblem::Start);
    }
    if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Some(NameProblem::Chars);
    }
    if name.chars().count() > NAME_MAX {
        return Some(NameProblem::TooLong);
    }
    taken.contains(&name).then_some(NameProblem::Taken)
}

/// The name of a duplicate: "<name>-copy", cut so that it stays within the limit.
pub fn copy_name(name: &str) -> String {
    let keep: String = name.chars().take(NAME_MAX - "-copy".len()).collect();
    format!("{}-copy", keep.trim_end_matches('-'))
}

pub fn scope_of(source: WorkflowSource) -> RoleScope {
    match source {
        WorkflowSource::Project => RoleScope::Project,
        WorkflowSource::Global => RoleScope::Global,
    }
}

fn source_of(scope: RoleScope) -> WorkflowSource {
    match scope {
        RoleScope::Project => WorkflowSource::Project,
        RoleScope::Global => WorkflowSource::Global,
    }
}

/// The names that have a file in that scope.
pub fn taken_names(workflows: &[WorkflowDef], scope: RoleScope) -> Vec<&str> {
    let source = source_of(scope);
    workflows.iter().filter(|w| w.layers.contains(&source) || (w.layers.is_empty() && w.source == source)).map(|w| w.name.as_str()).collect()
}

/// What the confirm of "Remove this file" says remains.
pub fn remove_text(def: &WorkflowDef) -> String {
    let below = def.layers.iter().position(|l| *l == def.source).and_then(|ix| ix.checked_sub(1)).map(|ix| def.layers[ix]);
    match below {
        Some(WorkflowSource::Global) => format!("The global {} will be used again.", def.name),
        Some(WorkflowSource::Project) => format!("The project's {} will be used again.", def.name),
        None => "The workflow will no longer exist.".to_string(),
    }
}

/// Whether Save is enabled (apart from a request in flight and an open step form): the file
/// needs a step; an existing one needs a change, a new one a valid name.
pub fn can_save(is_new: bool, dirty: bool, steps: usize, name: &str, taken: &[&str]) -> bool {
    steps > 0 && if is_new { name_problem(name, taken).is_none() } else { dirty }
}

// ---- leaving --------------------------------------------------------------------

/// Something the user asked for that closes the editor.
#[derive(Clone, PartialEq, Debug)]
pub enum Leave {
    /// Another entry of the list was picked.
    Pick(Pick),
    /// "New workflow".
    New,
    /// Cancel.
    Close,
    /// Another screen was picked.
    Screen(Route),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Now,
    Ask,
    /// The target is what is shown already.
    Nothing,
}

/// `editing` is the name of the open editor and whether it is a new workflow.
pub fn decide_leave(leave: &Leave, editing: Option<(&str, bool)>, unsaved: bool) -> Decision {
    match (leave, editing) {
        (Leave::New, Some((_, true))) => Decision::Nothing,
        _ if unsaved => Decision::Ask,
        _ => Decision::Now,
    }
}

/// The question in the strip when there is something to lose.
pub fn discard_prompt(name: Option<&str>) -> String {
    format!("Discard your changes to {}?", name.unwrap_or("the new workflow"))
}

// ---- editing the draft ------------------------------------------------------------

/// Puts the choices of a step form into a step of the draft: a gate carries no role, worktree,
/// repeat or workflow; the step repeated over is always needed.
pub fn apply_values(step: &mut DefStep, values: &FormValues) {
    let fields = step_fields(values);
    step.kind = values.kind;
    step.role = fields.role;
    step.needs = fields.needs;
    step.in_worktree_of = fields.in_worktree_of;
    step.for_each = fields.for_each;
    step.workflow = fields.workflow;
}

/// A step added on the canvas: titled for its kind, with an id of its own, starting after `after`
/// when that is given. An agent step gets the first role, a workflow step the first workflow.
pub fn new_step(steps: &[DefStep], kind: StepKind, after: Option<&str>, first_role: Option<&str>, first_workflow: Option<&str>) -> DefStep {
    let title = match kind {
        StepKind::Agent => "New step",
        StepKind::Gate => "Approval gate",
        StepKind::Workflow => "Run a workflow",
    };
    let taken: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    DefStep {
        id: slug_id(title, &taken),
        title: title.to_string(),
        kind,
        role: first_role.filter(|_| kind == StepKind::Agent).map(str::to_string),
        prompt: String::new(),
        needs: after.filter(|id| steps.iter().any(|s| s.id == *id)).map(str::to_string).into_iter().collect(),
        in_worktree_of: None,
        for_each: None,
        workflow: first_workflow.filter(|_| kind == StepKind::Workflow).map(str::to_string),
    }
}

/// Makes step `to` depend on step `from`: what dragging from the right edge of `from` onto `to`
/// does. `Ok(true)` when it was added, `Ok(false)` when `to` depended on it already. Refused for a
/// step and itself, and when `from` depends on `to` already (that would make a circle).
pub fn add_need(steps: &mut [DefStep], to: &str, from: &str) -> Result<bool, String> {
    let title = |id: &str| steps.iter().find(|s| s.id == id).map(|s| s.title.clone());
    let (Some(to_title), Some(from_title)) = (title(to), title(from)) else { return Err("There is no such step.".into()) };
    if to == from {
        return Err("A step cannot depend on itself.".into());
    }
    if dependents(steps, to).iter().any(|d| d == from) {
        return Err(format!("{from_title} depends on {to_title} already, so {to_title} cannot wait for it."));
    }
    let Some(step) = steps.iter_mut().find(|s| s.id == to) else { return Ok(false) };
    if step.needs.iter().any(|n| n == from) {
        return Ok(false);
    }
    step.needs.push(from.to_string());
    Ok(true)
}

/// What is wrong with a draft that cannot be saved: the id of the first step that lacks something,
/// and a line about it. A step needs a title; an agent step a role and a prompt; a workflow step its
/// workflow.
pub fn validate_steps(steps: &[DefStep]) -> Result<(), (String, String)> {
    for step in steps {
        let problem = if step.title.trim().is_empty() {
            Some("A step needs a title.")
        } else {
            match step.kind {
                StepKind::Agent if step.role.is_none() => Some("Choose a role."),
                StepKind::Agent if step.prompt.trim().is_empty() => Some("An agent step needs a prompt."),
                StepKind::Workflow if step.workflow.is_none() => Some("Choose the workflow to run."),
                _ => None,
            }
        };
        if let Some(problem) = problem {
            return Err((step.id.clone(), problem.to_string()));
        }
    }
    Ok(())
}

/// The two lines of a card on the canvas: "Agent \u{b7} Reviewer \u{b7} \u{d7}n" and "after 1, 2" (or "for each item
/// from 1", or "starts first").
pub fn draft_card_lines(steps: &[DefStep], ix: usize) -> (String, String) {
    let step = &steps[ix];
    let mut kind = match step.kind {
        StepKind::Agent => format!("Agent \u{b7} {}", step.role.as_deref().unwrap_or("no role")),
        StepKind::Gate => "Gate \u{b7} you".to_string(),
        StepKind::Workflow => format!("Workflow \u{b7} {}", step.workflow.as_deref().unwrap_or("(none)")),
    };
    if step.for_each.is_some() {
        kind.push_str(" \u{b7} \u{d7}n");
    }
    let number = |id: &str| steps.iter().position(|s| s.id == id).map_or(id.to_string(), |i| (i + 1).to_string());
    let detail = match (&step.for_each, step.needs.is_empty()) {
        (Some(source), _) => format!("for each item from {}", number(source)),
        (None, true) => "starts first".to_string(),
        (None, false) => format!("after {}", step.needs.iter().map(|n| number(n)).collect::<Vec<_>>().join(", ")),
    };
    (kind, detail)
}

/// What differs between the file as loaded and the draft, for the unsaved strip: "The description,
/// 1 step added and 2 steps changed." `None` when nothing differs.
pub fn change_summary(base: &WorkflowInput, current: &WorkflowInput) -> Option<String> {
    let plural = |n: usize, what: &str| format!("{n} {}{}", if n == 1 { "step" } else { "steps" }, what);
    let added = current.steps.iter().filter(|s| !base.steps.iter().any(|b| b.id == s.id)).count();
    let removed = base.steps.iter().filter(|b| !current.steps.iter().any(|s| s.id == b.id)).count();
    let changed = current.steps.iter().filter(|s| base.steps.iter().any(|b| b.id == s.id && b != *s)).count();
    let mut parts: Vec<String> = Vec::new();
    if current.description != base.description {
        parts.push("the description".into());
    }
    if added > 0 {
        parts.push(plural(added, " added"));
    }
    if changed > 0 {
        parts.push(plural(changed, " changed"));
    }
    if removed > 0 {
        parts.push(plural(removed, " removed"));
    }
    let order_only = parts.is_empty() && current != base;
    if order_only {
        parts.push("the order of the steps".into());
    }
    let last = parts.pop()?;
    let mut text = if parts.is_empty() { last } else { format!("{} and {last}", parts.join(", ")) };
    if let Some(first) = text.get(..1) {
        text = format!("{}{}.", first.to_uppercase(), &text[1..]);
    }
    Some(text)
}

/// The version of the file now on disk, when it is not the one the editor started from.
pub fn disk_changed(base: Option<&str>, current: Option<&str>) -> Option<String> {
    match (base, current) {
        (Some(b), Some(c)) if b != c => Some(c.to_string()),
        _ => None,
    }
}

// ---- state ----------------------------------------------------------------------

/// The text boxes of the step shown in the aside. Dropping it drops the change handlers.
struct DraftForm {
    step_id: String,
    title: Entity<InputState>,
    prompt: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

struct Editor {
    /// The file's name; for a new workflow the box holds it until the first save.
    name: String,
    is_new: bool,
    scope: RoleScope,
    /// The name box of a new workflow starts with this (empty, or "<name>-copy").
    initial_name: String,
    /// The draft as it was loaded; the editor has unsaved changes when it differs.
    base: WorkflowInput,
    /// The version of the file the editor started from, sent as `baseUpdatedAt`.
    base_updated_at: Option<String>,
    /// Set when the file changed on disk: the version found (told by the sidecar when a save was
    /// refused, or seen in the library meanwhile).
    conflict: Option<String>,
    /// The user closed the strip about the conflict; it comes back when the file changes again.
    conflict_hidden: bool,
    name_box: Entity<InputState>,
    description: Entity<InputState>,
    steps: Vec<DefStep>,
    /// The step shown in the aside, by id.
    selected: Option<String>,
    form: Option<DraftForm>,
    _subs: Vec<Subscription>,
}

impl Editor {
    fn typed_name(&self, cx: &App) -> String {
        if self.is_new { self.name_box.read(cx).value().trim().to_string() } else { self.name.clone() }
    }

    fn current(&self, cx: &App) -> WorkflowInput {
        request_input(self.description.read(cx).value().as_ref(), &self.steps)
    }

    fn unsaved(&self, cx: &App) -> bool {
        is_dirty(&self.current(cx), &self.base) || (self.is_new && self.typed_name(cx) != self.initial_name)
    }
}

/// What the user was dragging from the right edge of a step.
#[derive(Clone)]
pub struct ConnectDrag {
    from: String,
    title: String,
}

/// What follows the pointer while a connection is dragged.
struct ConnectPreview {
    label: String,
}

impl Render for ConnectPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div().px(px(8.)).py(px(4.)).rounded(px(6.)).bg(t.ac).text_color(t.ac_on).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).child(self.label.clone())
    }
}

#[derive(Default)]
pub struct EditorState {
    editor: Option<Editor>,
    leave: Option<Leave>,
    /// The workflow whose "Remove\u{2026}" waits for its confirmation.
    pub(super) confirm_remove: Option<String>,
    /// The step of the draft whose "Remove step\u{2026}" waits for its confirmation.
    confirm_step: Option<String>,
    /// The last error of a request or of a refused operation.
    error: Option<String>,
    saving: bool,
}

impl EditorState {
    /// The editor is on show (a new workflow or an existing one).
    pub fn is_open(&self) -> bool {
        self.editor.is_some()
    }

    /// Drops the editor and everything that belongs to it.
    pub fn close(&mut self) {
        self.editor = None;
        self.leave = None;
        self.confirm_remove = None;
        self.confirm_step = None;
        self.error = None;
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// The question about leaving is answered "keep editing" (or cancelled).
    pub fn leave_dismiss(&mut self) {
        self.leave = None;
        self.confirm_step = None;
    }

    /// The library changed: the draft stays, unless the file it edits is gone. A file that changed
    /// meanwhile is reported (the draft stays as it is).
    pub fn library_changed(&mut self, workflows: &[WorkflowDef]) {
        let gone = self.editor.as_ref().filter(|e| !e.is_new).filter(|e| !workflows.iter().any(|w| w.name == e.name)).map(|e| e.name.clone());
        if let Some(name) = gone {
            self.close();
            self.error = Some(format!("{name} was removed while you were editing it."));
        }
        if let Some(editor) = self.editor.as_mut().filter(|e| !e.is_new) {
            let newer = workflows.iter().find(|w| w.name == editor.name).and_then(|w| disk_changed(editor.base_updated_at.as_deref(), w.updated_at.as_deref()));
            if let Some(newer) = newer.filter(|n| editor.conflict.as_deref() != Some(n.as_str())) {
                editor.conflict = Some(newer);
                editor.conflict_hidden = false;
            }
        }
        if self.confirm_remove.as_ref().is_some_and(|n| !workflows.iter().any(|w| w.name == *n)) {
            self.confirm_remove = None;
        }
    }
}

fn text_input_sub(entity: &Entity<InputState>, cx: &mut Context<AppView>) -> Subscription {
    cx.subscribe(entity, |_, _, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl AppView {
    // ---- opening ---------------------------------------------------------------

    fn build_wf_editor(
        &mut self,
        name: String,
        is_new: bool,
        scope: RoleScope,
        base: WorkflowInput,
        updated_at: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_box = cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes"));
        let description = cx.new(|cx| InputState::new(window, cx).placeholder("What the workflow is for"));
        description.update(cx, |input, cx| input.set_value(base.description.clone(), window, cx));
        name_box.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        let subs = vec![text_input_sub(&description, cx), text_input_sub(&name_box, cx)];
        self.workflows.ed.close();
        self.workflows.errors.clear();
        self.workflows.confirm = None;
        self.workflows.ed.editor = Some(Editor {
            initial_name: if is_new { name.clone() } else { String::new() },
            name,
            is_new,
            scope,
            selected: base.steps.first().map(|s| s.id.clone()),
            steps: base.steps.clone(),
            base,
            base_updated_at: updated_at,
            conflict: None,
            conflict_hidden: false,
            name_box,
            description,
            form: None,
            _subs: subs,
        });
    }

    fn default_scope(&self) -> RoleScope {
        if self.has_project { RoleScope::Project } else { RoleScope::Global }
    }

    /// "Edit" on a library card: the editor opens on that file.
    pub(in crate::view) fn edit_workflow(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = self.workflows.workflows.iter().find(|w| w.name == name && w.error.is_none()).cloned() else { return };
        self.build_wf_editor(def.name.clone(), false, scope_of(def.source), draft_of(&def), def.updated_at.clone(), window, cx);
        cx.notify();
    }

    /// "Duplicate": a new workflow with the description and steps of the file.
    pub(in crate::view) fn duplicate_workflow(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = self.workflows.workflows.iter().find(|w| w.name == name && w.error.is_none()).cloned() else { return };
        let scope = self.default_scope();
        self.build_wf_editor(copy_name(&def.name), true, scope, draft_of(&def), None, window, cx);
        cx.notify();
    }

    /// "New workflow": asks first when the open editor holds unsaved changes.
    pub(in crate::view) fn new_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wf_request_leave(Leave::New, window, cx);
    }

    fn open_new_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.default_scope();
        self.build_wf_editor(String::new(), true, scope, WorkflowInput { description: String::new(), steps: vec![] }, None, window, cx);
    }

    // ---- leaving ---------------------------------------------------------------

    /// \u{2318}S on the Workflows screen: saves the editor when it holds changes.
    pub(in crate::view) fn workflow_save_command(&mut self, cx: &mut Context<Self>) {
        if self.workflow_unsaved(cx) {
            self.save_workflow(cx);
        }
    }

    pub(in crate::view) fn workflow_unsaved(&self, cx: &App) -> bool {
        self.workflows.ed.editor.as_ref().is_some_and(|e| e.unsaved(cx))
    }

    pub(in crate::view) fn wf_request_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let ed = &self.workflows.ed;
        let editing = ed.editor.as_ref().map(|e| (e.name.as_str(), e.is_new));
        match decide_leave(&leave, editing, self.workflow_unsaved(cx)) {
            Decision::Nothing => {}
            Decision::Now => self.wf_perform_leave(leave, window, cx),
            Decision::Ask => {
                self.workflows.ed.error = None;
                self.workflows.ed.leave = Some(leave);
            }
        }
        cx.notify();
    }

    /// Asks before another screen replaces Workflows while the editor holds unsaved changes.
    /// Returns true when the screen may change at once.
    pub(in crate::view) fn workflows_may_leave_for(&mut self, screen: Route, cx: &App) -> bool {
        if self.route != Route::Workflows || screen == Route::Workflows || !self.workflow_unsaved(cx) {
            return true;
        }
        self.workflows.ed.error = None;
        self.workflows.ed.leave = Some(Leave::Screen(screen));
        false
    }

    fn wf_perform_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        self.workflows.ed.close();
        match leave {
            Leave::Pick(pick) => self.workflows.select(pick),
            Leave::New => self.open_new_workflow(window, cx),
            Leave::Close => {}
            Leave::Screen(screen) => {
                self.open_screen(screen, cx);
            }
        }
        cx.notify();
    }

    fn workflow_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(leave) = self.workflows.ed.leave.take() {
            self.wf_perform_leave(leave, window, cx);
        }
    }

    fn workflow_keep_editing(&mut self, cx: &mut Context<Self>) {
        self.workflows.ed.leave_dismiss();
        cx.notify();
    }

    // ---- the draft ---------------------------------------------------------------

    fn set_wf_scope(&mut self, scope: RoleScope, cx: &mut Context<Self>) {
        if let Some(editor) = self.workflows.ed.editor.as_mut().filter(|e| e.is_new) {
            editor.scope = scope;
        }
        cx.notify();
    }

    /// Shows a step of the draft in the aside.
    fn select_draft_step(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            editor.selected = id;
        }
        cx.notify();
    }

    /// Keeps the text boxes of the aside on the step that is selected. Called at every render, as
    /// the boxes need the window.
    pub(in crate::view) fn sync_draft_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_mut() else { return };
        let Some(id) = editor.selected.clone().filter(|id| editor.steps.iter().any(|s| s.id == *id)) else {
            editor.selected = None;
            editor.form = None;
            return;
        };
        if editor.form.as_ref().is_some_and(|f| f.step_id == id) {
            return;
        }
        let Some(step) = editor.steps.iter().find(|s| s.id == id) else { return };
        let (title, prompt) = (step.title.clone(), step.prompt.clone());
        let title_box = cx.new(|cx| InputState::new(window, cx).placeholder("What the step is called"));
        title_box.update(cx, |input, cx| input.set_value(title, window, cx));
        let prompt_box = cx.new(|cx| TextareaState::new(window, cx));
        prompt_box.update(cx, |input, cx| input.set_value(prompt, window, cx));
        let (a, b) = (id.clone(), id.clone());
        let subs = vec![
            cx.subscribe(&title_box, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.draft_text_changed(&a, cx);
                }
            }),
            cx.subscribe(&prompt_box, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.draft_text_changed(&b, cx);
                }
            }),
        ];
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            editor.form = Some(DraftForm { step_id: id, title: title_box, prompt: prompt_box, _subs: subs });
        }
    }

    /// The title or prompt box of the aside changed: the step of the draft follows.
    fn draft_text_changed(&mut self, step_id: &str, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_mut() else { return };
        let Some(form) = editor.form.as_ref().filter(|f| f.step_id == step_id) else { return };
        let (title, prompt) = (form.title.read(cx).value().to_string(), form.prompt.read(cx).value().to_string());
        if let Some(step) = editor.steps.iter_mut().find(|s| s.id == step_id) {
            // Setting the boxes to what the step holds is no change (white space at the ends is not kept).
            if title.trim() != step.title.trim() {
                step.title = title;
            }
            if prompt.trim() != step.prompt.trim() {
                step.prompt = prompt;
            }
        }
        self.workflows.ed.error = None;
        cx.notify();
    }

    /// A choice of the step form in the aside: the selected step of the draft takes it at once.
    pub(in crate::view) fn change_draft_form(&mut self, change: impl FnOnce(&mut FormValues)) {
        let Some(editor) = self.workflows.ed.editor.as_mut() else { return };
        let Some(id) = editor.selected.clone() else { return };
        if let Some(step) = editor.steps.iter_mut().find(|s| s.id == id) {
            let mut values = values_of_def(step);
            change(&mut values);
            apply_values(step, &values);
        }
        self.workflows.ed.error = None;
    }

    /// Runs an operation on the steps of the draft; its refusal is shown above the canvas.
    fn draft_op<T>(&mut self, op: impl FnOnce(&mut Vec<DefStep>) -> Result<T, String>, cx: &mut Context<Self>) -> Option<T> {
        self.workflows.ed.error = None;
        let mut out = None;
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            match op(&mut editor.steps) {
                Ok(value) => out = Some(value),
                Err(error) => self.workflows.ed.error = Some(error),
            }
        }
        cx.notify();
        out
    }

    /// "Add step", "Add gate", "Add workflow": a new step after the selected one, selected.
    fn add_draft_step(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        let (first_role, first_workflow) = {
            let own = self.workflows.ed.editor.as_ref().map(|e| e.name.clone()).unwrap_or_default();
            (self.workflows.roles.first().map(|r| r.name.clone()), workflow_choices(&self.workflows.workflows, &own, None).into_iter().next())
        };
        let after = self.workflows.ed.editor.as_ref().and_then(|e| e.selected.clone());
        let id = self.draft_op(
            |steps| {
                let step = new_step(steps, kind, after.as_deref(), first_role.as_deref(), first_workflow.as_deref());
                let id = step.id.clone();
                steps.push(step);
                Ok(id)
            },
            cx,
        );
        if let Some(id) = id {
            self.select_draft_step(Some(id), cx);
        }
    }

    /// "Add a gate before" on the selected step.
    fn gate_before_step(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(gate) = self.draft_op(|steps| gate_before(steps, &id), cx) {
            self.select_draft_step(Some(gate), cx);
        }
    }

    /// "Add step after" on the selected step.
    fn step_after(&mut self, id: String, cx: &mut Context<Self>) {
        let (first_role, first_workflow) = {
            let own = self.workflows.ed.editor.as_ref().map(|e| e.name.clone()).unwrap_or_default();
            (self.workflows.roles.first().map(|r| r.name.clone()), workflow_choices(&self.workflows.workflows, &own, None).into_iter().next())
        };
        let new = self.draft_op(
            |steps| {
                let step = new_step(steps, StepKind::Agent, Some(&id), first_role.as_deref(), first_workflow.as_deref());
                let new_id = step.id.clone();
                steps.push(step);
                Ok(new_id)
            },
            cx,
        );
        if let Some(new) = new {
            self.select_draft_step(Some(new), cx);
        }
    }

    /// "Remove step\u{2026}" asks first.
    fn ask_remove_draft_step(&mut self, id: String, cx: &mut Context<Self>) {
        self.workflows.ed.confirm_step = Some(id);
        cx.notify();
    }

    fn remove_draft_step(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.workflows.ed.confirm_step.take() else { return };
        if self.draft_op(|steps| remove_step(steps, &id), cx).is_some() {
            if let Some(editor) = self.workflows.ed.editor.as_mut().filter(|e| e.selected.as_deref() == Some(id.as_str())) {
                editor.selected = editor.steps.first().map(|s| s.id.clone());
            }
        }
    }

    /// A connection dropped on a step: `to` now depends on `from`.
    fn connect_steps(&mut self, from: String, to: String, cx: &mut Context<Self>) {
        self.draft_op(|steps| add_need(steps, &to, &from), cx);
        self.select_draft_step(Some(to), cx);
    }

    // ---- requests --------------------------------------------------------------

    fn send_workflow_write(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        if self.workflows.ed.saving {
            return;
        }
        let Some(editor) = self.workflows.ed.editor.as_ref() else { return };
        let (name, is_new) = (editor.typed_name(cx), editor.is_new);
        let command = Command::WorkflowWrite { name: name.clone(), scope: editor.scope, workflow: editor.current(cx), base_updated_at: base };
        self.workflows.ed.error = None;
        match self.request(command) {
            Some(id) => {
                self.workflows.pending.insert(id, Call::Write { name, is_new });
                self.workflows.ed.saving = true;
            }
            None => self.workflows.ed.error = Some("The sidecar is not running.".into()),
        }
        cx.notify();
    }

    pub(in crate::view) fn save_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_ref() else { return };
        if let Err((id, problem)) = validate_steps(&editor.steps) {
            let label = editor.steps.iter().position(|s| s.id == id).map_or(id.clone(), |ix| step_label(ix, &editor.steps[ix].title));
            self.workflows.ed.error = Some(format!("Step {label}: {problem}"));
            if let Some(editor) = self.workflows.ed.editor.as_mut() {
                editor.selected = Some(id);
            }
            cx.notify();
            return;
        }
        if editor.is_new {
            let name = editor.typed_name(cx);
            if let Some(problem) = name_problem(&name, &taken_names(&self.workflows.workflows, editor.scope)) {
                self.workflows.ed.error = Some(problem.message().unwrap_or("Enter a name for the workflow.").to_string());
                cx.notify();
                return;
            }
            self.send_workflow_write(None, cx);
        } else {
            let base = editor.base_updated_at.clone();
            self.send_workflow_write(base, cx);
        }
    }

    /// "Overwrite with mine": writes again, based on the version the other writer left.
    fn overwrite_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_mut() else { return };
        let Some(base) = editor.conflict.take() else { return };
        editor.base_updated_at = Some(base.clone());
        self.send_workflow_write(Some(base), cx);
    }

    /// "Load the file's version": the draft is dropped and the file is opened again as it is.
    fn load_workflow_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.workflows.ed.editor.as_ref().map(|e| e.typed_name(cx)) else { return };
        match self.workflows.workflows.iter().find(|w| w.name == name && w.error.is_none()).cloned() {
            Some(def) => self.build_wf_editor(def.name.clone(), false, scope_of(def.source), draft_of(&def), def.updated_at.clone(), window, cx),
            None => self.workflows.ed.close(),
        }
        cx.notify();
    }

    /// The user closed the strip about the file that changed.
    fn hide_conflict(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            editor.conflict_hidden = true;
        }
        cx.notify();
    }

    /// "Remove\u{2026}" on a library card: asks first.
    pub(in crate::view) fn ask_remove_workflow(&mut self, name: String, cx: &mut Context<Self>) {
        self.workflows.ed.confirm_remove = Some(name);
        cx.notify();
    }

    pub(in crate::view) fn remove_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.workflows.ed.confirm_remove.clone() else { return };
        let Some(scope) = self.workflows.workflows.iter().find(|w| w.name == name).map(|d| scope_of(d.source)) else { return };
        self.workflows.ed.error = None;
        self.workflows.ed.confirm_remove = None;
        match self.request(Command::WorkflowDelete { name: name.clone(), scope }) {
            Some(id) => {
                self.workflows.pending.insert(id, Call::Delete { name });
            }
            None => self.workflows.ed.error = Some("The sidecar is not running.".into()),
        }
        cx.notify();
    }

    pub(in crate::view) fn finish_write(&mut self, name: String, is_new: bool, error: Option<String>, result: serde_json::Value) {
        let ed = &mut self.workflows.ed;
        ed.saving = false;
        if let Some(error) = error {
            ed.error = Some(error);
            return;
        }
        // An answer that is not a result with a `conflict` field counts as saved.
        if let Some(conflict) = serde_json::from_value::<WorkflowWriteResult>(result).ok().and_then(|r| r.conflict) {
            if let Some(editor) = ed.editor.as_mut().filter(|e| e.is_new == is_new) {
                editor.conflict = Some(conflict.updated_at);
                editor.conflict_hidden = false;
                ed.error = None;
            }
            return;
        }
        // The saved workflow is shown again, in the library.
        if ed.editor.is_some() {
            ed.close();
            self.workflows.tab = WfTab::Library;
            self.workflows.errors.clear();
        }
        let _ = name;
    }

    pub(in crate::view) fn finish_delete(&mut self, name: String, error: Option<String>) {
        if let Some(error) = error {
            self.workflows.ed.error = Some(format!("{name}: {error}"));
        }
    }

    // ---- rendering -------------------------------------------------------------

    /// The question about leaving the editor with unsaved changes, or about removing a step.
    pub(in crate::view) fn render_leave_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = &self.workflows.ed;
        let editor = ed.editor.as_ref()?;
        let dialog = if let Some(id) = ed.confirm_step.clone() {
            let (ix, step) = editor.steps.iter().enumerate().find(|(_, s)| s.id == id)?;
            let dependants = editor.steps.iter().filter(|s| s.needs.contains(&id)).count();
            let body = if dependants == 0 {
                "The step and its prompt are lost from this draft. Nothing is saved until you press Save.".to_string()
            } else {
                format!(
                    "The step and its prompt are lost from this draft. The {dependants} {} that wait for it will wait for what it waited for instead. Nothing is saved until you press Save.",
                    if dependants == 1 { "step" } else { "steps" }
                )
            };
            confirmation(
                ConfirmTone::Destructive,
                format!("Remove step {}?", step_label(ix, &step.title)),
                body,
                vec![
                    Btn::new("wf-draft-remove-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.workflow_keep_editing(cx))).into_any_element(),
                    Btn::new("wf-draft-remove-confirm", "Remove step")
                        .kind(BtnKind::ConfirmDestructive)
                        .icon("trash-2")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.remove_draft_step(cx)))
                        .into_any_element(),
                ],
                cx,
            )
        } else if ed.leave.is_some() {
            let name = (!editor.is_new).then_some(editor.name.as_str());
            let summary = change_summary(&editor.base, &editor.current(cx)).unwrap_or_else(|| "The changes you made to the draft".to_string());
            confirmation(
                ConfirmTone::Unsaved,
                discard_prompt(name),
                format!("{summary} Nothing is saved until you press Save, so they are lost."),
                vec![
                    Btn::new("wf-keep-editing", "Keep editing").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.workflow_keep_editing(cx))).into_any_element(),
                    Btn::new("wf-discard", "Discard changes")
                        .kind(BtnKind::ConfirmDestructive)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.workflow_discard(window, cx)))
                        .into_any_element(),
                ],
                cx,
            )
        } else {
            return None;
        };
        Some(modal("wf-editor-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.workflow_keep_editing(cx)), cx).into_any_element())
    }

    /// One step as a card of the editor's canvas: number, title, kind and role, what it follows,
    /// and the handle to drag a connection from.
    fn render_draft_card(&self, steps: &[DefStep], ix: usize, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let step = &steps[ix];
        let (kind_line, detail) = draft_card_lines(steps, ix);
        let (select_id, drag_id, drop_id) = (step.id.clone(), step.id.clone(), step.id.clone());
        let drag = ConnectDrag { from: step.id.clone(), title: step.title.clone() };
        let ac = t.ac;
        div()
            .id(("wf-draft-step", ix))
            .relative()
            .flex()
            .flex_col()
            .gap(px(4.))
            .size_full()
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(if selected { t.ac } else { t.line2 })
            .bg(t.s1)
            .cursor_pointer()
            .hover(move |s| s.bg(t.s2))
            .drag_over::<ConnectDrag>(move |style, _, _, _| style.border_color(ac))
            .on_drop(cx.listener(move |this, drag: &ConnectDrag, _, cx| this.connect_steps(drag.from.clone(), drop_id.clone(), cx)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_draft_step(Some(select_id.clone()), cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_none().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child((ix + 1).to_string()))
                    .child(icon(workflow_library::kind_icon(step.kind), 13., t.mu))
                    .child(div().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(step.title.clone())),
            )
            .child(div().flex().items_center().gap(px(5.)).child(glyph(Glyph::NotStarted, 14., cx)).child(div().min_w_0().truncate().text_size(px(11.5)).text_color(t.tx2).child(kind_line)))
            .child(div().min_w_0().truncate().text_size(px(11.)).text_color(t.mu).child(detail))
            .child(
                div()
                    .id(("wf-draft-handle", ix))
                    .absolute()
                    .right(px(-7.))
                    .top(px(CARD_H / 2. - 7.))
                    .size(px(14.))
                    .rounded_full()
                    .border_2()
                    .border_color(t.line2)
                    .bg(t.s1)
                    .cursor_pointer()
                    .hover(move |s| s.border_color(ac))
                    .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Drag onto another step to make it depend on this one").build(window, cx))
                    .on_drag(drag, move |drag, _, _, cx| {
                        let _ = &drag_id;
                        let label = format!("{} \u{2192} \u{2026}", drag.title);
                        cx.new(|_| ConnectPreview { label })
                    }),
            )
            .into_any_element()
    }

    /// The editor in the place of the lists: title row, notices, name / scope / description, the
    /// canvas of steps and the aside with the form of the selected one.
    pub(in crate::view) fn render_workflow_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.workflows.ed.editor.as_ref() else { return div().into_any_element() };
        let editor_key = if editor.is_new { "new".to_string() } else { editor.name.clone() };
        let t = tokens(cx);
        let now = resume_time::now_epoch();
        let name = editor.typed_name(cx);
        let steps = &editor.steps;
        let taken = taken_names(&self.workflows.workflows, editor.scope);
        let current = editor.current(cx);
        let dirty = is_dirty(&current, &editor.base);
        let unsaved = editor.unsaved(cx);
        let save_enabled = !self.workflows.ed.saving && can_save(editor.is_new, dirty, steps.len(), &name, &taken);
        let problem = editor.is_new.then(|| name_problem(&name, &taken)).flatten().and_then(NameProblem::message);
        let existing = (!editor.is_new).then(|| self.workflows.workflows.iter().find(|w| w.name == editor.name)).flatten();
        let file = match existing {
            Some(def) if !def.path.is_empty() => def.path.rsplit('/').next().unwrap_or(&def.path).to_string(),
            _ => format!("{}.yaml", if name.is_empty() { "<name>" } else { name.as_str() }),
        };

        // The header: unsaved, Cancel, Save.
        let mut spec = HeaderSpec::new()
            .back("Back", cx.listener(|this, _: &ClickEvent, window, cx| this.wf_request_leave(Leave::Close, window, cx)))
            .title(if editor.is_new { "New workflow".to_string() } else { format!("Edit workflow \u{b7} {}", editor.name) })
            .subtitle("Steps are a graph: drag from a step\u{2019}s right edge to make another depend on it");
        if unsaved {
            spec = spec.action(tag("Unsaved", TagKind::Amber, None, cx));
        }
        let spec = spec.action(Btn::new("wf-cancel-edit", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.wf_request_leave(Leave::Close, window, cx))))
                .action(
                    Btn::new("wf-save", "Save")
                        .kind(BtnKind::Primary)
                        .key("\u{2318}S")
                        .disabled(!save_enabled)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_workflow(cx))),
                );
        declare_header(cx, spec);

        // Strips: the file changed on disk, else a refused operation, else unsaved changes.
        let conflict = editor.conflict.clone().filter(|_| !editor.conflict_hidden);
        let mut strips: Vec<AnyElement> = Vec::new();
        if let Some(version) = conflict {
            let detail = shell::time_label(&version, now).map(SharedString::from);
            strips.push(
                disk_changed_strip(
                    "wf-disk",
                    file.clone(),
                    detail,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_workflow(cx)),
                    cx.listener(|this, _: &ClickEvent, window, cx| this.load_workflow_file(window, cx)),
                    None,
                )
                .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| this.hide_conflict(cx)))
                .into_any_element(),
            );
        } else if let Some(error) = self.workflows.ed.error() {
            strips.push(
                Notice::new("wf-editor-error", NoticeKind::Error, error.to_string())
                    .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.workflows.ed.clear_error();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if unsaved {
            strips.push(
                unsaved_strip(
                    "wf-unsaved",
                    change_summary(&editor.base, &current).map(SharedString::from),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.save_workflow(cx)),
                    cx.listener(|this, _: &ClickEvent, window, cx| this.wf_request_leave(Leave::Close, window, cx)),
                )
                .into_any_element(),
            );
        }

        // Name, where it is saved, description.
        let scope_el = if editor.is_new {
            let me = cx.entity();
            let current = if editor.scope == RoleScope::Project { SaveScope::Project } else { SaveScope::Global };
            scope_switch(
                "wf-scope",
                current,
                self.has_project,
                move |scope, _, cx| {
                    let scope = if scope == SaveScope::Project { RoleScope::Project } else { RoleScope::Global };
                    me.update(cx, |this, cx| this.set_wf_scope(scope, cx));
                },
                cx,
            )
            .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().text_size(px(12.5)).text_color(t.tx).child("Saved in"))
                .child(Self::scope_tag(existing.map_or(WorkflowSource::Project, |d| d.source), cx))
                .into_any_element()
        };
        let meta = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(14.))
            .px(px(18.))
            .pt(px(12.))
            .child(div().w(px(220.)).flex_none().child({
                let field = TextField::new(&editor.name_box).label("Name").disabled(!editor.is_new);
                match problem {
                    Some(problem) => field.error(problem),
                    None => field,
                }
            }))
            .child(scope_el)
            .child(div().flex_1().min_w(px(240.)).max_w(px(420.)).child(TextField::new(&editor.description).label("Description")));

        // The canvas.
        let ids: Vec<(&str, &[String])> = steps.iter().map(|s| (s.id.as_str(), s.needs.as_slice())).collect();
        let graph = workflow_graph::layout(&ids);
        let cards: Vec<AnyElement> = (0..steps.len()).map(|ix| self.render_draft_card(steps, ix, editor.selected.as_deref() == Some(steps[ix].id.as_str()), cx)).collect();
        let shown = steps.len();
        let toolbar = div()
            .absolute()
            .left(px(14.))
            .bottom(px(12.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(Btn::new("wf-add-draft-step", "Add step").size(BtnSize::Small).icon("plus").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_draft_step(StepKind::Agent, cx))))
                    .child(Btn::new("wf-add-draft-gate", "Add gate").kind(BtnKind::Ghost).size(BtnSize::Small).icon("door-open").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_draft_step(StepKind::Gate, cx))))
                    .child(Btn::new("wf-add-draft-workflow", "Add workflow").kind(BtnKind::Ghost).size(BtnSize::Small).icon("workflow").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_draft_step(StepKind::Workflow, cx)))),
            )
            .child(div().text_size(px(11.)).text_color(t.fa).child(format!("{shown} {} \u{b7} scroll to pan", if shown == 1 { "step" } else { "steps" })));
        let canvas = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(10.))
            .border_1()
            .border_color(t.line)
            .overflow_hidden()
            .child(
                div()
                    .id("wf-editor-canvas")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&self.scrolls.handle(format!("wf-editor-canvas:{editor_key}")))
                    .child(if steps.is_empty() {
                        div()
                            .flex()
                            .justify_center()
                            .p(px(40.))
                            .child(empty_state(
                                "workflow",
                                "No steps yet",
                                "A workflow needs at least one step. Add one below; then drag from a step\u{2019}s right edge onto another step to make it wait for the first.",
                                None,
                                cx,
                            ))
                            .into_any_element()
                    } else {
                        workflow_graph::graph_canvas(&graph, t.line2, cards).into_any_element()
                    }),
            )
            .child(toolbar);

        // The aside: the form of the selected step.
        let aside_inner = match (editor.selected.as_deref().and_then(|id| steps.iter().position(|s| s.id == id)), editor.form.as_ref()) {
            (Some(ix), Some(form)) if form.step_id == steps[ix].id => {
                let step = &steps[ix];
                let later = dependents(steps, &step.id);
                let labelled = |list: Vec<&DefStep>| {
                    list.into_iter()
                        .filter(|s| !later.contains(&s.id))
                        .map(|s| (s.id.clone(), step_label(steps.iter().position(|o| o.id == s.id).unwrap_or(0), &s.title)))
                        .collect::<Vec<_>>()
                };
                let spec = FormSpec {
                    target: FormTarget::Draft,
                    heading: String::new(),
                    id_text: None,
                    kind_choice: true,
                    values: values_of_def(step),
                    title: &form.title,
                    prompt: &form.prompt,
                    roles: role_choices(&self.workflows.roles, step.role.as_deref()),
                    first_role: self.workflows.roles.first().map(|r| r.name.clone()),
                    workflows: workflow_choices(&self.workflows.workflows, &name, step.workflow.as_deref()),
                    first_workflow: workflow_choices(&self.workflows.workflows, &name, None).into_iter().next(),
                    needs: labelled(need_choices(steps, Some(&step.id))),
                    agents: labelled(agent_choices(steps, Some(&step.id))),
                    save: None,
                    error: None,
                };
                let me = cx.entity();
                let (gate_id, after_id, remove_id) = (step.id.clone(), step.id.clone(), step.id.clone());
                let can_gate = step.kind != StepKind::Gate;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(11.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(format!("Step {}", ix + 1)))
                            .child(div().min_w_0().truncate().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.fa).child(step.id.clone()))
                            .child(div().flex_1())
                            .child(IconMenu::new("wf-draft-more", "ellipsis", "More").menu(move || {
                                let (a, b) = (me.clone(), me.clone());
                                let (gate_id, after_id) = (gate_id.clone(), after_id.clone());
                                let mut entries = Vec::new();
                                if can_gate {
                                    entries.push(MenuEntry::item(MenuOption::new("Add a gate before").icon("door-open").on_click(move |_, _, cx| {
                                        let id = gate_id.clone();
                                        a.update(cx, |this, cx| this.gate_before_step(id, cx));
                                    })));
                                }
                                entries.push(MenuEntry::item(MenuOption::new("Add step after").icon("plus").on_click(move |_, _, cx| {
                                    let id = after_id.clone();
                                    b.update(cx, |this, cx| this.step_after(id, cx));
                                })));
                                entries
                            }))
                            .child(
                                Btn::new("wf-draft-remove", "Remove step\u{2026}")
                                    .kind(BtnKind::Destructive)
                                    .size(BtnSize::Small)
                                    .icon("trash-2")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_remove_draft_step(remove_id.clone(), cx))),
                            ),
                    )
                    .child(self.render_form_fields(spec, cx))
                    .into_any_element()
            }
            _ => div()
                .text_size(px(12.5))
                .line_height(relative(1.5))
                .text_color(t.mu)
                .child(if steps.is_empty() { "Add a step on the canvas, then edit it here." } else { "Select a step on the canvas to edit it here." })
                .into_any_element(),
        };
        let aside = div()
            .id("wf-editor-aside")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(380.))
            .h_full()
            .ml(px(18.))
            .px(px(16.))
            .py(px(14.))
            .bg(t.side)
            .border_l_1()
            .border_color(t.line)
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle(format!("wf-editor-aside:{editor_key}")))
            .child(aside_inner);

        div()
            .id("wf-editor")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(t.bg)
            .when(!strips.is_empty(), |page| page.child(div().flex().flex_col().flex_none().gap(px(8.)).px(px(18.)).pt(px(12.)).children(strips)))
            .child(meta)
            .child(div().flex().flex_1().min_h_0().pt(px(12.)).pl(px(18.)).child(canvas).child(aside))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        add_need, apply_values, can_save, change_summary, copy_name, decide_leave, dependents, discard_prompt, disk_changed, draft_card_lines, draft_of, gate_before, is_dirty, name_problem,
        new_step, remove_step, remove_text, request_input, scope_of, slug_id, taken_names, validate_steps, values_of_def, Decision, Leave, NameProblem,
    };
    use crate::view::workflows::Pick;
    use core::prelude::v1::test;
    use metal_protocol::{DefStep, RoleScope, StepDef, StepKind, WorkflowDef, WorkflowSource};

    fn step(id: &str, kind: StepKind, needs: &[&str]) -> DefStep {
        DefStep {
            id: id.into(),
            title: id.to_uppercase(),
            kind,
            role: (kind == StepKind::Agent).then(|| "developer".to_string()),
            prompt: if kind == StepKind::Gate { String::new() } else { "Do it.".into() },
            needs: needs.iter().map(|s| s.to_string()).collect(),
            in_worktree_of: None,
            for_each: None,
            workflow: None,
        }
    }

    fn ids(steps: &[DefStep]) -> Vec<&str> {
        steps.iter().map(|s| s.id.as_str()).collect()
    }

    fn needs_of<'a>(steps: &'a [DefStep], id: &str) -> Vec<&'a str> {
        steps.iter().find(|s| s.id == id).unwrap().needs.iter().map(String::as_str).collect()
    }

    fn def(name: &str, source: WorkflowSource, layers: &[WorkflowSource], steps: Vec<StepDef>) -> WorkflowDef {
        WorkflowDef {
            name: name.into(),
            source,
            description: "Finds and fixes.".into(),
            steps,
            error: None,
            review: None,
            updated_at: Some("t1".into()),
            path: format!(".metal/workflows/{name}.yaml"),
            layers: layers.to_vec(),
        }
    }

    fn step_def(id: &str, kind: StepKind, for_each: Option<&str>) -> StepDef {
        StepDef {
            id: id.into(),
            title: id.to_uppercase(),
            kind,
            role: (kind == StepKind::Agent).then(|| "developer".to_string()),
            prompt: "Do it.".into(),
            needs: for_each.map(|s| vec![s.to_string()]).unwrap_or_default(),
            in_worktree_of: None,
            for_each: for_each.map(str::to_string),
            workflow: None,
        }
    }

    #[test]
    fn a_draft_comes_from_a_definition_and_goes_back_to_the_request() {
        let library = def("fix-all", WorkflowSource::Project, &[WorkflowSource::Project], vec![step_def("find", StepKind::Agent, None), step_def("fix", StepKind::Agent, Some("find"))]);
        let draft = draft_of(&library);
        assert_eq!(draft.description, "Finds and fixes.");
        assert_eq!(ids(&draft.steps), ["find", "fix"]);
        assert_eq!(draft.steps[1].for_each.as_deref(), Some("find"));
        assert_eq!(draft.steps[1].needs, ["find"]);
        // The request carries the description trimmed and the steps as they are.
        let request = request_input("  Finds and fixes.  ", &draft.steps);
        assert_eq!(request, draft);
        assert_eq!(serde_json::to_value(&request).unwrap()["steps"][1]["forEach"], "find");
    }

    #[test]
    fn the_dirty_check_sees_text_and_steps() {
        let base = draft_of(&def("a", WorkflowSource::Global, &[WorkflowSource::Global], vec![step_def("find", StepKind::Agent, None)]));
        assert!(!is_dirty(&request_input("Finds and fixes.", &base.steps), &base));
        assert!(!is_dirty(&request_input(" Finds and fixes. ", &base.steps), &base));
        assert!(is_dirty(&request_input("Other.", &base.steps), &base));
        let mut steps = base.steps.clone();
        steps[0].prompt.push('!');
        assert!(is_dirty(&request_input("Finds and fixes.", &steps), &base));
        steps = base.steps.clone();
        steps.push(step("more", StepKind::Gate, &[]));
        assert!(is_dirty(&request_input("Finds and fixes.", &steps), &base));
    }

    #[test]
    fn ids_come_from_the_title_like_the_sidecars() {
        assert_eq!(slug_id("Find the files", &[]), "find-the-files");
        assert_eq!(slug_id("  Fix: it!  ", &[]), "fix-it");
        assert_eq!(slug_id("!!!", &[]), "step");
        assert_eq!(slug_id("Build", &["build"]), "build-2");
        assert_eq!(slug_id("Build", &["build", "build-2"]), "build-3");
        let long = slug_id("An extremely long title that goes on and on", &[]);
        assert_eq!(long, "an-extremely-long-title-that-g");
        assert_eq!(slug_id("Approve before A very long step title here", &[]), "approve-before-a-very-long-ste");
        assert!(slug_id("x-----------------------------y z", &[]).len() <= 30);
    }

    #[test]
    fn a_gate_before_a_step_takes_its_needs_and_the_step_waits_for_it() {
        let mut steps = vec![step("a", StepKind::Agent, &[]), step("b", StepKind::Agent, &["a"]), step("c", StepKind::Agent, &["b"])];
        let gate = gate_before(&mut steps, "b").unwrap();
        assert_eq!(gate, "approve-before-b");
        assert_eq!(ids(&steps), ["a", "approve-before-b", "b", "c"]);
        let g = &steps[1];
        assert_eq!((g.kind, g.title.as_str(), g.role.as_deref()), (StepKind::Gate, "Approve before B", None));
        assert_eq!(g.needs, ["a"]);
        assert_eq!(needs_of(&steps, "b"), ["approve-before-b"]);
        assert_eq!(needs_of(&steps, "c"), ["b"]);
        // A step that repeats keeps waiting for its source as well.
        let mut each = vec![step("find", StepKind::Agent, &[]), step("fix", StepKind::Agent, &["find", "other"])];
        each[1].for_each = Some("find".into());
        gate_before(&mut each, "fix").unwrap();
        assert_eq!(needs_of(&each, "fix"), ["find", "approve-before-fix"]);
        assert_eq!(needs_of(&each, "approve-before-fix"), ["find", "other"]);
        // A second gate gets a free id; a gate gets none.
        let mut twice = vec![step("a", StepKind::Agent, &[]), step("approve-before-a", StepKind::Agent, &[])];
        assert_eq!(gate_before(&mut twice, "a").unwrap(), "approve-before-a-2");
        let mut gates = vec![step("g", StepKind::Gate, &[])];
        assert!(gate_before(&mut gates, "g").is_err());
        assert!(gate_before(&mut gates, "missing").is_err());
    }

    #[test]
    fn removing_a_step_passes_its_needs_on_and_is_refused_while_others_use_it() {
        let mut steps = vec![step("a", StepKind::Agent, &[]), step("b", StepKind::Agent, &["a"]), step("c", StepKind::Agent, &["b", "a"]), step("d", StepKind::Agent, &["b"])];
        remove_step(&mut steps, "b").unwrap();
        assert_eq!(ids(&steps), ["a", "c", "d"]);
        assert_eq!(needs_of(&steps, "c"), ["a"]);
        assert_eq!(needs_of(&steps, "d"), ["a"]);
        let mut repeated = vec![step("find", StepKind::Agent, &[]), step("fix", StepKind::Agent, &["find"])];
        repeated[1].for_each = Some("find".into());
        assert_eq!(remove_step(&mut repeated, "find"), Err("FIND cannot be removed: FIX repeats over it.".to_string()));
        let mut tree = vec![step("build", StepKind::Agent, &[]), step("test", StepKind::Agent, &["build"])];
        tree[1].in_worktree_of = Some("build".into());
        assert_eq!(remove_step(&mut tree, "build"), Err("BUILD cannot be removed: TEST works in its worktree.".to_string()));
        assert_eq!(ids(&tree), ["build", "test"]);
        assert!(remove_step(&mut tree, "missing").is_err());
        // Removing the step that repeats is fine.
        remove_step(&mut repeated, "fix").unwrap();
        assert_eq!(ids(&repeated), ["find"]);
    }

    #[test]
    fn a_step_cannot_need_what_depends_on_it() {
        let mut fix = step("fix", StepKind::Agent, &[]);
        fix.for_each = Some("find".into());
        let steps = vec![
            step("find", StepKind::Agent, &[]),
            fix,
            step("check", StepKind::Agent, &["fix"]),
            step("other", StepKind::Agent, &[]),
            step("tail", StepKind::Gate, &["check", "other"]),
        ];
        assert_eq!(dependents(&steps, "find"), ["fix", "check", "tail"]);
        assert_eq!(dependents(&steps, "fix"), ["check", "tail"]);
        assert_eq!(dependents(&steps, "other"), ["tail"]);
        assert!(dependents(&steps, "tail").is_empty());
        assert!(dependents(&steps, "missing").is_empty());
    }

    #[test]
    fn names_follow_the_pattern_of_the_sidecar_and_must_be_free_in_the_scope() {
        assert_eq!(name_problem("", &[]), Some(NameProblem::Empty));
        assert_eq!(NameProblem::Empty.message(), None);
        assert_eq!(name_problem("fix-all", &["other"]), None);
        assert_eq!(name_problem("9lives", &[]), None);
        assert_eq!(name_problem("-x", &[]), Some(NameProblem::Start));
        assert_eq!(name_problem("Fix", &[]), Some(NameProblem::Chars));
        assert_eq!(name_problem("fix_all", &[]), Some(NameProblem::Chars));
        assert_eq!(name_problem(&"a".repeat(40), &[]), None);
        assert_eq!(name_problem(&"a".repeat(41), &[]), Some(NameProblem::TooLong));
        assert_eq!(name_problem("fix-all", &["fix-all"]), Some(NameProblem::Taken));
        assert!(NameProblem::Taken.message().is_some());
    }

    #[test]
    fn a_copy_gets_a_name_within_the_limit() {
        assert_eq!(copy_name("fix-all"), "fix-all-copy");
        let copy = copy_name(&"a".repeat(40));
        assert_eq!(copy.chars().count(), 40);
        assert!(name_problem(&copy, &[]).is_none());
        assert_eq!(copy_name(&format!("{}-b", "a".repeat(34))), format!("{}-copy", "a".repeat(34)));
    }

    #[test]
    fn taken_names_are_those_with_a_file_in_the_scope() {
        let library = vec![
            def("both", WorkflowSource::Project, &[WorkflowSource::Global, WorkflowSource::Project], vec![]),
            def("global-only", WorkflowSource::Global, &[WorkflowSource::Global], vec![]),
            def("old", WorkflowSource::Project, &[], vec![]),
        ];
        assert_eq!(taken_names(&library, RoleScope::Global), ["both", "global-only"]);
        assert_eq!(taken_names(&library, RoleScope::Project), ["both", "old"]);
        assert_eq!(scope_of(WorkflowSource::Global), RoleScope::Global);
    }

    #[test]
    fn the_remove_confirm_says_what_remains() {
        let layered = def("fix-all", WorkflowSource::Project, &[WorkflowSource::Global, WorkflowSource::Project], vec![]);
        assert_eq!(remove_text(&layered), "The global fix-all will be used again.");
        let global_only = def("fix-all", WorkflowSource::Global, &[WorkflowSource::Global], vec![]);
        assert_eq!(remove_text(&global_only), "The workflow will no longer exist.");
        let project_only = def("fix-all", WorkflowSource::Project, &[WorkflowSource::Project], vec![]);
        assert_eq!(remove_text(&project_only), "The workflow will no longer exist.");
        let unknown = def("fix-all", WorkflowSource::Project, &[], vec![]);
        assert_eq!(remove_text(&unknown), "The workflow will no longer exist.");
    }

    #[test]
    fn save_needs_a_step_and_a_change_or_a_valid_name() {
        assert!(can_save(false, true, 1, "x", &[]));
        assert!(!can_save(false, false, 1, "x", &[]));
        assert!(!can_save(false, true, 0, "x", &[]));
        assert!(can_save(true, false, 1, "fix-all", &["other"]));
        assert!(!can_save(true, false, 0, "fix-all", &[]));
        assert!(!can_save(true, false, 1, "", &[]));
        assert!(!can_save(true, false, 1, "taken", &["taken"]));
    }

    #[test]
    fn leaving_asks_only_when_something_would_be_lost() {
        let other = Leave::Pick(Pick::Run("b".into()));
        assert_eq!(decide_leave(&other, None, false), Decision::Now);
        assert_eq!(decide_leave(&other, Some(("a", false)), false), Decision::Now);
        assert_eq!(decide_leave(&other, Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Pick(Pick::Run("w1".into())), Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::New, Some(("", true)), true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::New, Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, Some(("", true)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, Some(("", true)), false), Decision::Now);
        assert_eq!(discard_prompt(Some("fix-all")), "Discard your changes to fix-all?");
        assert_eq!(discard_prompt(None), "Discard your changes to the new workflow?");
    }

    #[test]
    fn a_new_step_gets_its_own_id_role_and_the_step_before_it() {
        let steps = vec![step("new-step", StepKind::Agent, &[])];
        let added = new_step(&steps, StepKind::Agent, Some("new-step"), Some("developer"), None);
        assert_eq!((added.id.as_str(), added.role.as_deref(), added.needs.as_slice()), ("new-step-2", Some("developer"), ["new-step".to_string()].as_slice()));
        let gate = new_step(&steps, StepKind::Gate, None, Some("developer"), None);
        assert_eq!((gate.role, gate.needs.is_empty()), (None, true));
        let wf = new_step(&steps, StepKind::Workflow, Some("missing"), Some("developer"), Some("fix-one"));
        assert_eq!((wf.workflow.as_deref(), wf.role, wf.needs.is_empty()), (Some("fix-one"), None, true));
    }

    #[test]
    fn a_connection_adds_a_need_and_refuses_circles() {
        let mut steps = vec![step("a", StepKind::Agent, &[]), step("b", StepKind::Agent, &["a"]), step("c", StepKind::Agent, &[])];
        assert_eq!(add_need(&mut steps, "c", "b"), Ok(true));
        assert_eq!(needs_of(&steps, "c"), ["b"]);
        assert_eq!(add_need(&mut steps, "c", "b"), Ok(false));
        assert!(add_need(&mut steps, "a", "a").is_err());
        // c waits for b which waits for a: a cannot wait for c.
        assert!(add_need(&mut steps, "a", "c").is_err());
        assert!(add_need(&mut steps, "a", "zz").is_err());
        assert_eq!(needs_of(&steps, "a"), Vec::<&str>::new());
    }

    #[test]
    fn form_values_go_into_a_draft_step() {
        let mut s = step("a", StepKind::Agent, &[]);
        let mut values = values_of_def(&s);
        values.kind = StepKind::Gate;
        apply_values(&mut s, &values);
        assert_eq!((s.kind, s.role), (StepKind::Gate, None));
    }

    #[test]
    fn save_checks_every_step_and_names_the_first_that_lacks_something() {
        let ok = vec![step("a", StepKind::Agent, &[]), step("g", StepKind::Gate, &["a"])];
        assert_eq!(validate_steps(&ok), Ok(()));
        let mut bad = ok.clone();
        bad[0].prompt = "  ".into();
        assert_eq!(validate_steps(&bad), Err(("a".to_string(), "An agent step needs a prompt.".to_string())));
        bad[0].prompt = "x".into();
        bad[0].role = None;
        assert_eq!(validate_steps(&bad).unwrap_err().1, "Choose a role.");
        bad[0].role = Some("r".into());
        bad[1].title = " ".into();
        assert_eq!(validate_steps(&bad).unwrap_err().0, "g");
        let mut wf = vec![step("w", StepKind::Workflow, &[])];
        assert_eq!(validate_steps(&wf).unwrap_err().1, "Choose the workflow to run.");
        wf[0].workflow = Some("x".into());
        assert_eq!(validate_steps(&wf), Ok(()));
    }

    #[test]
    fn a_card_says_its_kind_and_what_it_follows() {
        let mut each = step("each", StepKind::Agent, &["a"]);
        each.for_each = Some("a".into());
        let steps = vec![step("a", StepKind::Agent, &[]), each, step("g", StepKind::Gate, &["a", "each"])];
        assert_eq!(draft_card_lines(&steps, 0), ("Agent \u{b7} developer".to_string(), "starts first".to_string()));
        assert_eq!(draft_card_lines(&steps, 1), ("Agent \u{b7} developer \u{b7} \u{d7}n".to_string(), "for each item from 1".to_string()));
        assert_eq!(draft_card_lines(&steps, 2), ("Gate \u{b7} you".to_string(), "after 1, 2".to_string()));
    }

    #[test]
    fn the_unsaved_strip_counts_what_changed() {
        let base = draft_of(&def("a", WorkflowSource::Global, &[WorkflowSource::Global], vec![step_def("find", StepKind::Agent, None), step_def("fix", StepKind::Agent, None)]));
        assert_eq!(change_summary(&base, &base), None);
        let mut cur = base.clone();
        cur.description = "New.".into();
        cur.steps[0].prompt.push('!');
        cur.steps.remove(1);
        cur.steps.push(step("more", StepKind::Gate, &[]));
        assert_eq!(change_summary(&base, &cur).as_deref(), Some("The description, 1 step added, 1 step changed and 1 step removed."));
        let mut moved = base.clone();
        moved.steps.reverse();
        assert_eq!(change_summary(&base, &moved).as_deref(), Some("The order of the steps."));
    }

    #[test]
    fn a_newer_file_on_disk_is_seen_only_when_the_version_differs() {
        assert_eq!(disk_changed(Some("t1"), Some("t2")), Some("t2".to_string()));
        assert_eq!(disk_changed(Some("t1"), Some("t1")), None);
        assert_eq!(disk_changed(None, Some("t1")), None);
        assert_eq!(disk_changed(Some("t1"), None), None);
    }
}
