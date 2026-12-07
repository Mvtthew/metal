//! The editor of workflow files, a part of the Workflows screen: a draft of a library file that is
//! held in the app, the operations on it (the same rules as the edits of a run), and its
//! rendering. Nothing is sent before Save. The pure parts come first and are unit tested.

use super::*;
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

/// The line of a step card under its title: its role, "Gate · you", or "Runs workflow <name>".
pub fn draft_step_what(step: &DefStep) -> String {
    match (step.kind, step.role.as_deref()) {
        (StepKind::Workflow, _) => runs_workflow_text(step.workflow.as_deref()),
        (StepKind::Gate, _) | (_, None) => "Gate \u{b7} you".to_string(),
        (StepKind::Agent, Some(role)) => role.to_string(),
    }
}

fn title_in<'a>(steps: &'a [DefStep], id: &'a str) -> &'a str {
    steps.iter().find(|s| s.id == id).map_or(id, |s| s.title.as_str())
}

/// "Needs: Find files, Approve", or "Needs: Nothing".
pub fn draft_needs_text(steps: &[DefStep], step: &DefStep) -> String {
    if step.needs.is_empty() {
        return "Needs: Nothing".into();
    }
    format!("Needs: {}", step.needs.iter().map(|id| title_in(steps, id)).collect::<Vec<_>>().join(", "))
}

/// "For each item from Find files" on the card of a step that repeats.
pub fn draft_for_each_text(steps: &[DefStep], step: &DefStep) -> Option<String> {
    step.for_each.as_deref().map(|id| format!("For each item from {}", title_in(steps, id)))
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

/// What is wrong with an id typed for a new step; an empty id is fine (it is derived).
pub fn id_problem(id: &str, taken: &[&str]) -> Option<&'static str> {
    if id.is_empty() {
        return None;
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Some("Use letters, digits, - and _ only.");
    }
    taken.contains(&id).then_some("Another step has this id.")
}

/// The step the form describes, to add to the draft or to put in the place of the edited one.
/// `typed_id` is the id box of a new step. An error is one line for the form.
pub fn draft_step(mode: &FormMode, steps: &[DefStep], title: &str, prompt: &str, typed_id: &str, values: &FormValues) -> Result<DefStep, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A step needs a title.".into());
    }
    let taken: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    let id = match mode {
        FormMode::Edit(id) => id.clone(),
        FormMode::Add => {
            let typed = typed_id.trim();
            if let Some(problem) = id_problem(typed, &taken) {
                return Err(problem.into());
            }
            if typed.is_empty() { slug_id(title, &taken) } else { typed.to_string() }
        }
    };
    let prompt = prompt.trim();
    let fields = step_fields(values);
    match values.kind {
        StepKind::Agent if fields.role.is_none() => return Err("Choose a role.".into()),
        StepKind::Agent if prompt.is_empty() => return Err("An agent step needs a prompt.".into()),
        StepKind::Workflow if fields.workflow.is_none() => return Err("Choose the workflow to run.".into()),
        _ => {}
    }
    Ok(DefStep {
        id,
        title: title.to_string(),
        kind: values.kind,
        role: fields.role,
        prompt: prompt.to_string(),
        needs: fields.needs,
        in_worktree_of: fields.in_worktree_of,
        for_each: fields.for_each,
        workflow: fields.workflow,
    })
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

/// Whether the step at `ix` can move one place left or right.
pub fn can_move(ix: usize, len: usize, left: bool) -> bool {
    if left { ix > 0 } else { ix + 1 < len }
}

/// Moves a step one place left or right in the order of the file.
pub fn move_step(steps: &mut [DefStep], ix: usize, left: bool) -> bool {
    if !can_move(ix, steps.len(), left) {
        return false;
    }
    steps.swap(ix, if left { ix - 1 } else { ix + 1 });
    true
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

/// Where a new file goes, for the preview under the name.
pub fn new_path(name: &str, scope: RoleScope) -> String {
    let name = if name.is_empty() { "<name>" } else { name };
    match scope {
        RoleScope::Global => format!("~/.config/metal/workflows/{name}.yaml"),
        RoleScope::Project => format!(".metal/workflows/{name}.yaml"),
    }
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
    Screen(Screen),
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
        (Leave::Pick(Pick::Library(name)), Some((open, false))) if name == open => Decision::Nothing,
        (Leave::New, Some((_, true))) => Decision::Nothing,
        _ if unsaved => Decision::Ask,
        _ => Decision::Now,
    }
}

/// The question in the strip when there is something to lose.
pub fn discard_prompt(name: Option<&str>) -> String {
    format!("Discard your changes to {}?", name.unwrap_or("the new workflow"))
}

// ---- state ----------------------------------------------------------------------

/// The form of a step of the draft.
struct DraftForm {
    mode: FormMode,
    values: FormValues,
    /// The box of the id of a new step.
    id: Option<Entity<InputState>>,
    title: Entity<InputState>,
    prompt: Entity<TextareaState>,
    error: Option<String>,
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
    /// Set when the sidecar refused the save because the file changed: the version it found.
    conflict: Option<String>,
    name_box: Option<Entity<InputState>>,
    description: Entity<InputState>,
    steps: Vec<DefStep>,
    form: Option<DraftForm>,
    _subs: Vec<Subscription>,
}

impl Editor {
    fn typed_name(&self, cx: &App) -> String {
        self.name_box.as_ref().map(|b| b.read(cx).value().trim().to_string()).unwrap_or_else(|| self.name.clone())
    }

    fn current(&self, cx: &App) -> WorkflowInput {
        request_input(self.description.read(cx).value().as_ref(), &self.steps)
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.form.is_some() || is_dirty(&self.current(cx), &self.base) || (self.is_new && self.typed_name(cx) != self.initial_name)
    }
}

#[derive(Default)]
pub struct EditorState {
    editor: Option<Editor>,
    leave: Option<Leave>,
    /// The workflow whose "Remove this file" waits for its confirm.
    pub(super) confirm_remove: Option<String>,
    /// The last error of a request, shown under the toolbar.
    error: Option<String>,
    saving: bool,
}

impl EditorState {
    /// A new workflow is being drafted.
    pub fn creating(&self) -> bool {
        self.editor.as_ref().is_some_and(|e| e.is_new)
    }

    /// The file `name` is being edited.
    pub fn is_editing(&self, name: &str) -> bool {
        self.editor.as_ref().is_some_and(|e| !e.is_new && e.name == name)
    }

    /// Drops the editor and everything that belongs to it.
    pub fn close(&mut self) {
        self.editor = None;
        self.leave = None;
        self.confirm_remove = None;
        self.error = None;
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// The library changed: the draft stays, unless the file it edits is gone.
    pub fn library_changed(&mut self, workflows: &[WorkflowDef]) {
        let gone = self.editor.as_ref().filter(|e| !e.is_new).filter(|e| !workflows.iter().any(|w| w.name == e.name)).map(|e| e.name.clone());
        if let Some(name) = gone {
            self.close();
            self.error = Some(format!("{name} was removed while you were editing it."));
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

fn field(label: &'static str, muted: Hsla, content: impl IntoElement) -> Div {
    v_flex().gap_1().min_w_0().child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label)).child(content)
}

impl AppView {
    // ---- opening ---------------------------------------------------------------

    /// The library entry the right pane shows, when it is a file of the library.
    fn shown_library(&self) -> Option<&WorkflowDef> {
        let state = &self.workflows;
        let Some(Pick::Library(name)) = selected_pick(&groups(&state.workflows, &state.runs), state.chosen.as_ref()) else { return None };
        state.workflows.iter().find(|w| w.name == name)
    }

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
        let name_box = is_new.then(|| cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes")));
        let description = cx.new(|cx| InputState::new(window, cx).placeholder("What the workflow is for"));
        description.update(cx, |input, cx| input.set_value(base.description.clone(), window, cx));
        if let Some(name_box) = &name_box {
            name_box.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
        }
        let mut subs = vec![text_input_sub(&description, cx)];
        subs.extend(name_box.as_ref().map(|b| text_input_sub(b, cx)));
        self.workflows.ed.close();
        self.workflows.ed.editor = Some(Editor {
            initial_name: if is_new { name.clone() } else { String::new() },
            name,
            is_new,
            scope,
            steps: base.steps.clone(),
            base,
            base_updated_at: updated_at,
            conflict: None,
            name_box,
            description,
            form: None,
            _subs: subs,
        });
    }

    fn default_scope(&self) -> RoleScope {
        if self.has_project { RoleScope::Project } else { RoleScope::Global }
    }

    /// "Edit" of the file shown.
    pub(super) fn edit_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = self.shown_library().filter(|d| d.error.is_none()).cloned() else { return };
        self.build_wf_editor(def.name.clone(), false, scope_of(def.source), draft_of(&def), def.updated_at.clone(), window, cx);
        cx.notify();
    }

    /// "Duplicate" of the file shown: a new workflow with its description and steps.
    pub(super) fn duplicate_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = self.shown_library().filter(|d| d.error.is_none()).cloned() else { return };
        let scope = self.default_scope();
        self.build_wf_editor(copy_name(&def.name), true, scope, draft_of(&def), None, window, cx);
        cx.notify();
    }

    /// "New workflow": asks first when the open editor holds unsaved changes.
    pub(super) fn new_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wf_request_leave(Leave::New, window, cx);
    }

    fn open_new_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.default_scope();
        self.build_wf_editor(String::new(), true, scope, WorkflowInput { description: String::new(), steps: vec![] }, None, window, cx);
    }

    // ---- leaving ---------------------------------------------------------------

    fn workflow_unsaved(&self, cx: &App) -> bool {
        self.workflows.ed.editor.as_ref().is_some_and(|e| e.unsaved(cx))
    }

    pub(super) fn wf_request_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(in crate::view) fn workflows_may_leave_for(&mut self, screen: Screen, cx: &App) -> bool {
        if self.screen != Screen::Workflows || screen == Screen::Workflows || !self.workflow_unsaved(cx) {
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
            Leave::Screen(screen) => self.open_screen(screen, cx),
        }
        cx.notify();
    }

    fn workflow_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(leave) = self.workflows.ed.leave.take() {
            self.wf_perform_leave(leave, window, cx);
        }
    }

    fn workflow_keep_editing(&mut self, cx: &mut Context<Self>) {
        self.workflows.ed.leave = None;
        cx.notify();
    }

    // ---- the draft ---------------------------------------------------------------

    fn set_wf_scope(&mut self, scope: RoleScope, cx: &mut Context<Self>) {
        if let Some(editor) = self.workflows.ed.editor.as_mut().filter(|e| e.is_new) {
            editor.scope = scope;
        }
        cx.notify();
    }

    /// Runs an operation on the steps of the draft; its refusal is shown in the strip.
    fn draft_op(&mut self, op: impl FnOnce(&mut Vec<DefStep>) -> Result<(), String>, cx: &mut Context<Self>) {
        self.workflows.ed.error = None;
        if let Some(editor) = self.workflows.ed.editor.as_mut().filter(|e| e.form.is_none()) {
            self.workflows.ed.error = op(&mut editor.steps).err();
        }
        cx.notify();
    }

    fn gate_before_step(&mut self, id: String, cx: &mut Context<Self>) {
        self.draft_op(|steps| gate_before(steps, &id).map(drop), cx);
    }

    fn remove_draft_step(&mut self, id: String, cx: &mut Context<Self>) {
        self.draft_op(|steps| remove_step(steps, &id), cx);
    }

    fn move_draft_step(&mut self, ix: usize, left: bool, cx: &mut Context<Self>) {
        self.draft_op(|steps| move_step(steps, ix, left).then_some(()).ok_or_else(|| "The step cannot move further.".to_string()), cx);
    }

    /// Opens the step form on the draft: empty for a new step, filled for an existing one.
    fn open_draft_form(&mut self, mode: FormMode, window: &mut Window, cx: &mut Context<Self>) {
        let first_role = self.workflows.roles.first().map(|r| r.name.clone());
        let Some(editor) = self.workflows.ed.editor.as_mut().filter(|e| e.form.is_none()) else { return };
        let (values, title, prompt) = match &mode {
            FormMode::Add => (
                FormValues { kind: StepKind::Agent, role: first_role, needs: vec![], for_each: None, worktree: None, workflow: None },
                String::new(),
                String::new(),
            ),
            FormMode::Edit(id) => match editor.steps.iter().find(|s| s.id == *id) {
                Some(step) => (values_of_def(step), step.title.clone(), step.prompt.clone()),
                None => return,
            },
        };
        let id_box = matches!(mode, FormMode::Add).then(|| cx.new(|cx| InputState::new(window, cx).placeholder("Made from the title when empty")));
        let title_box = cx.new(|cx| InputState::new(window, cx).placeholder("What the step is called"));
        title_box.update(cx, |input, cx| input.set_value(title, window, cx));
        let prompt_box = cx.new(|cx| TextareaState::new(window, cx));
        prompt_box.update(cx, |input, cx| input.set_value(prompt, window, cx));
        let mut subs = vec![];
        let edited = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(form) = this.workflows.ed.editor.as_mut().and_then(|e| e.form.as_mut()) {
                form.error = None;
            }
            cx.notify();
        };
        for input in id_box.iter().chain(Some(&title_box)) {
            subs.push(cx.subscribe(input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    edited(this, cx);
                }
            }));
        }
        subs.push(cx.subscribe(&prompt_box, move |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                edited(this, cx);
            }
        }));
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            editor.form = Some(DraftForm { mode, values, id: id_box, title: title_box, prompt: prompt_box, error: None, _subs: subs });
        }
        cx.notify();
    }

    pub(super) fn change_draft_form(&mut self, change: impl FnOnce(&mut FormValues)) {
        if let Some(form) = self.workflows.ed.editor.as_mut().and_then(|e| e.form.as_mut()) {
            change(&mut form.values);
            form.error = None;
        }
    }

    pub(super) fn close_draft_form(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.workflows.ed.editor.as_mut() {
            editor.form = None;
        }
        cx.notify();
    }

    /// "Add step" / "Update step" of the form: puts the step in the draft.
    pub(super) fn apply_draft_form(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_mut() else { return };
        let Some(form) = editor.form.as_mut() else { return };
        let (title, prompt) = (form.title.read(cx).value().to_string(), form.prompt.read(cx).value().to_string());
        let typed_id = form.id.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        match draft_step(&form.mode, &editor.steps, &title, &prompt, &typed_id, &form.values) {
            Err(error) => form.error = Some(error),
            Ok(step) => {
                match &form.mode {
                    FormMode::Add => editor.steps.push(step),
                    FormMode::Edit(id) => {
                        if let Some(old) = editor.steps.iter_mut().find(|s| s.id == *id) {
                            *old = step;
                        }
                    }
                }
                editor.form = None;
            }
        }
        cx.notify();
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

    pub(super) fn save_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.workflows.ed.editor.as_ref().filter(|e| e.form.is_none()) else { return };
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

    /// "Overwrite": writes again, based on the version the other writer left.
    fn overwrite_workflow(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.workflows.ed.editor.as_mut().and_then(|e| e.conflict.take()) else { return };
        self.send_workflow_write(Some(base), cx);
    }

    /// "Load the file's version": the draft is dropped and the file is shown again.
    fn load_workflow_file(&mut self, cx: &mut Context<Self>) {
        let name = self.workflows.ed.editor.as_ref().map(|e| e.typed_name(cx));
        self.workflows.ed.close();
        if let Some(name) = name.filter(|n| self.workflows.workflows.iter().any(|w| w.name == *n)) {
            self.workflows.chosen = Some(Pick::Library(name));
        }
        cx.notify();
    }

    pub(super) fn ask_remove_workflow(&mut self, cx: &mut Context<Self>) {
        self.workflows.ed.confirm_remove = self.shown_library().map(|d| d.name.clone());
        cx.notify();
    }

    pub(super) fn cancel_remove_workflow(&mut self, cx: &mut Context<Self>) {
        self.workflows.ed.confirm_remove = None;
        cx.notify();
    }

    pub(super) fn remove_workflow(&mut self, cx: &mut Context<Self>) {
        let Some((name, scope)) = self.shown_library().map(|d| (d.name.clone(), scope_of(d.source))) else { return };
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

    pub(super) fn finish_write(&mut self, name: String, is_new: bool, error: Option<String>, result: serde_json::Value) {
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
                ed.error = None;
            }
            return;
        }
        // The saved workflow is shown again, in read mode.
        if ed.editor.is_some() {
            ed.close();
            self.workflows.chosen = Some(Pick::Library(name));
            self.workflows.errors.clear();
        }
    }

    pub(super) fn finish_delete(&mut self, name: String, error: Option<String>) {
        if let Some(error) = error {
            self.workflows.ed.error = Some(format!("{name}: {error}"));
        }
    }

    // ---- rendering -------------------------------------------------------------

    /// The strip between the toolbar and the scrolling pane: the error, the discard prompt and the
    /// conflict. `None` when there is nothing to say.
    pub(super) fn render_editor_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let theme = cx.theme();
        let (danger, warning, border) = (theme.danger, theme.warning, theme.border);
        let ed = &self.workflows.ed;
        let discard_row = ed.leave.as_ref().map(|_| {
            let name = ed.editor.as_ref().filter(|e| !e.is_new).map(|e| e.name.as_str());
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .child(div().min_w_0().text_sm().text_color(warning).child(discard_prompt(name)))
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(
                            Button::new("workflow-discard")
                                .xsmall()
                                .danger()
                                .label("Discard")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.workflow_discard(window, cx))),
                        )
                        .child(
                            Button::new("workflow-keep-editing")
                                .xsmall()
                                .label("Keep editing")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.workflow_keep_editing(cx))),
                        ),
                )
        });
        let conflict_row = ed.editor.as_ref().and_then(|e| e.conflict.as_ref()).map(|_| {
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .child(div().min_w_0().text_sm().text_color(warning).child("The file changed on disk while you were editing."))
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(
                            Button::new("workflow-overwrite")
                                .xsmall()
                                .danger()
                                .label("Overwrite")
                                .disabled(ed.saving)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_workflow(cx))),
                        )
                        .child(
                            Button::new("workflow-load-file")
                                .xsmall()
                                .label("Load the file's version")
                                .disabled(ed.saving)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_workflow_file(cx))),
                        ),
                )
        });
        // One thing at a time: the conflict, else the discard prompt, else the error.
        let (conflict_row, discard_row, error) = match (conflict_row, discard_row) {
            (Some(conflict), _) => (Some(conflict), None, None),
            (None, Some(discard)) => (None, Some(discard), None),
            (None, None) => (None, None, ed.error.clone()),
        };
        if error.is_none() && discard_row.is_none() && conflict_row.is_none() {
            return None;
        }
        Some(
            v_flex()
                .w_full()
                .flex_none()
                .px_4()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(border)
                .when_some(error, |col, error| col.child(div().w_full().text_sm().text_color(danger).child(error)))
                .when_some(discard_row, |col, row| col.child(div().w_full().child(row)))
                .when_some(conflict_row, |col, row| col.child(div().w_full().child(row))),
        )
    }

    /// The editor in the place of the library detail: header with Save and Cancel, the description,
    /// the step cards with their buttons, and the step form.
    pub(super) fn render_workflow_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.workflows.ed.editor.as_ref() else { return div().into_any_element() };
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let mono = theme.mono_font_family.clone();
        let name = editor.typed_name(cx);
        let steps = &editor.steps;
        let form_open = editor.form.is_some();
        let taken = taken_names(&self.workflows.workflows, editor.scope);
        let dirty = is_dirty(&editor.current(cx), &editor.base);
        let save_enabled = !self.workflows.ed.saving && !form_open && can_save(editor.is_new, dirty, steps.len(), &name, &taken);
        let problem = editor.is_new.then(|| name_problem(&name, &taken)).flatten().and_then(NameProblem::message);
        let existing = (!editor.is_new).then(|| self.workflows.workflows.iter().find(|w| w.name == editor.name)).flatten();
        let path = match existing {
            Some(def) if !def.path.is_empty() => def.path.clone(),
            _ => new_path(&name, editor.scope),
        };

        let last = steps.len().saturating_sub(1);
        let cards: Vec<AnyElement> = steps
            .iter()
            .enumerate()
            .map(|(ix, step)| {
                let (gate_id, remove_id, edit_id) = (step.id.clone(), step.id.clone(), step.id.clone());
                v_flex()
                    .id(("wf-draft-step", ix))
                    .flex_1()
                    .min_w(px(210.))
                    .max_w(px(280.))
                    .gap_0p5()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(step.title.clone()))
                    .child(div().min_w_0().text_xs().text_color(muted).font_family(mono.clone()).child(step.id.clone()))
                    .child(div().min_w_0().text_xs().child(draft_step_what(step)))
                    .child(div().min_w_0().text_xs().text_color(muted).child(draft_needs_text(steps, step)))
                    .when_some(draft_for_each_text(steps, step), |card, text| card.child(div().min_w_0().text_xs().text_color(muted).child(text)))
                    .when(!step.prompt.trim().is_empty(), |card| {
                        card.child(div().w_full().min_w_0().text_xs().text_color(muted).line_clamp(3).text_ellipsis().child(step.prompt.clone()))
                    })
                    .child(
                        v_flex()
                            .pt_1()
                            .gap_1()
                            .items_start()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(
                                        Button::new(("wf-draft-edit", ix))
                                            .xsmall()
                                            .label("Edit")
                                            .disabled(form_open)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                                this.open_draft_form(FormMode::Edit(edit_id.clone()), window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new(("wf-draft-left", ix))
                                            .xsmall()
                                            .label("Move left")
                                            .disabled(form_open || ix == 0)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.move_draft_step(ix, true, cx))),
                                    )
                                    .child(
                                        Button::new(("wf-draft-right", ix))
                                            .xsmall()
                                            .label("Move right")
                                            .disabled(form_open || ix == last)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.move_draft_step(ix, false, cx))),
                                    )
                                    .child(
                                        Button::new(("wf-draft-remove", ix))
                                            .xsmall()
                                            .label("Remove")
                                            .disabled(form_open)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_draft_step(remove_id.clone(), cx))),
                                    ),
                            )
                            .when(step.kind != StepKind::Gate, |col| {
                                col.child(
                                    Button::new(("wf-draft-gate", ix))
                                        .xsmall()
                                        .label("Add approval gate before")
                                        .disabled(form_open)
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.gate_before_step(gate_id.clone(), cx))),
                                )
                            }),
                    )
                    .into_any_element()
            })
            .collect();

        let scope_control = editor.is_new.then(|| {
            let items = [("Only this project", RoleScope::Project, !self.has_project), ("Global", RoleScope::Global, false)]
                .into_iter()
                .enumerate()
                .map(|(ix, (label, scope, disabled))| {
                    let item = seg_item(("wf-new-scope", ix), label.to_string(), editor.scope == scope, disabled, cx);
                    if disabled {
                        item.into_any_element()
                    } else {
                        item.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_wf_scope(scope, cx))).into_any_element()
                    }
                })
                .collect();
            seg_group(items, cx).flex_wrap()
        });

        let form = editor.form.as_ref().map(|form| -> AnyElement {
            let editing = match &form.mode {
                FormMode::Add => None,
                FormMode::Edit(id) => Some(id.as_str()),
            };
            // A step that depends on the edited one cannot be needed by it: that would be a circle.
            let later = editing.map(|id| dependents(steps, id)).unwrap_or_default();
            let titled = |steps: Vec<&DefStep>| {
                steps.into_iter().filter(|s| !later.contains(&s.id)).map(|s| (s.id.clone(), s.title.clone())).collect::<Vec<_>>()
            };
            let typed_id = form.id.as_ref().map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
            let taken_ids: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
            self.render_form_fields(
                FormSpec {
                    target: FormTarget::Draft,
                    heading: if editing.is_some() { "Edit step" } else { "Add step" },
                    save_label: if editing.is_some() { "Update step" } else { "Add step" },
                    kind_choice: editing.is_none(),
                    values: &form.values,
                    title: &form.title,
                    prompt: &form.prompt,
                    id_box: form.id.as_ref(),
                    id_problem: id_problem(&typed_id, &taken_ids),
                    id_text: editing.map(str::to_string),
                    roles: role_choices(&self.workflows.roles, form.values.role.as_deref()),
                    first_role: self.workflows.roles.first().map(|r| r.name.clone()),
                    workflows: workflow_choices(&self.workflows.workflows, &name, form.values.workflow.as_deref()),
                    first_workflow: workflow_choices(&self.workflows.workflows, &name, None).into_iter().next(),
                    needs: titled(need_choices(steps, editing)),
                    agents: titled(agent_choices(steps, editing)),
                    no_needs: "This workflow has no other steps.",
                    busy: false,
                    error: form.error.clone(),
                },
                cx,
            )
            .into_any_element()
        });

        v_flex()
            .flex_1()
            .min_w(px(260.))
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().min_w_0().text_lg().font_weight(FontWeight::SEMIBOLD).child(if editor.is_new {
                        "New workflow".to_string()
                    } else {
                        editor.name.clone()
                    }))
                    .when_some(existing, |row, def| {
                        row.child(Tag::secondary().small().child(match def.source {
                            WorkflowSource::Project => "This project",
                            WorkflowSource::Global => "Global",
                        }))
                    })
                    .child(div().flex_1())
                    // The buttons stay together: they wrap below the title as one group.
                    .child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("workflow-save")
                                    .small()
                                    .primary()
                                    .label("Save")
                                    .disabled(!save_enabled)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_workflow(cx))),
                            )
                            .child(
                                Button::new("workflow-cancel-edit")
                                    .small()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.wf_request_leave(Leave::Close, window, cx))),
                            ),
                    ),
            )
            .child(div().min_w_0().text_xs().text_color(muted).font_family(mono).child(path))
            .when_some(editor.name_box.as_ref(), |col, name_box| {
                col.child(field("Name", muted, Input::new(name_box)))
                    .when_some(problem, |col, problem| col.child(div().text_xs().text_color(danger).child(problem)))
            })
            .when_some(scope_control, |col, control| col.child(field("Where", muted, control)))
            .child(field("Description", muted, Input::new(&editor.description)))
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Steps"))
                    .child(if cards.is_empty() {
                        div().text_sm().text_color(muted).child("No steps yet. A workflow needs at least one.").into_any_element()
                    } else {
                        h_flex().flex_wrap().items_stretch().gap_2().children(cards).into_any_element()
                    }),
            )
            .child(
                h_flex().child(
                    Button::new("workflow-add-draft-step")
                        .small()
                        .label("Add step")
                        .disabled(form_open)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_draft_form(FormMode::Add, window, cx))),
                ),
            )
            .children(form)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        can_move, can_save, copy_name, dependents, decide_leave, discard_prompt, draft_needs_text, draft_of, draft_step, draft_step_what, gate_before, id_problem, is_dirty, move_step,
        name_problem, new_path, remove_step, remove_text, request_input, scope_of, slug_id, taken_names, values_of_def, Decision, Leave, NameProblem,
    };
    use crate::view::workflows::{agent_choices, need_choices, step_fields, workflow_choices, FormMode, Pick};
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
    fn a_typed_id_has_letters_digits_dashes_and_underscores_and_is_unique() {
        assert_eq!(id_problem("", &["a"]), None);
        assert_eq!(id_problem("find_files-2", &["a"]), None);
        assert!(id_problem("find files", &[]).is_some());
        assert!(id_problem("f\u{e4}", &[]).is_some());
        assert_eq!(id_problem("a", &["a"]), Some("Another step has this id."));
    }

    #[test]
    fn the_step_form_builds_a_step_for_the_draft() {
        let steps = vec![step("find", StepKind::Agent, &[])];
        let mut values = crate::view::workflows::blank_values(&[]);
        values.role = Some("developer".into());
        values.needs = vec!["find".into()];
        // The id is derived from the title when the box is empty, and made unique.
        let added = draft_step(&FormMode::Add, &steps, "Find", " Fix it ", "", &values).unwrap();
        assert_eq!((added.id.as_str(), added.title.as_str(), added.prompt.as_str()), ("find-2", "Find", "Fix it"));
        assert_eq!(added.needs, ["find"]);
        let typed = draft_step(&FormMode::Add, &steps, "Fix", "p", "my_fix", &values).unwrap();
        assert_eq!(typed.id, "my_fix");
        assert_eq!(draft_step(&FormMode::Add, &steps, "Fix", "p", "find", &values), Err("Another step has this id.".to_string()));
        // An edited step keeps its id whatever the box says.
        let edited = draft_step(&FormMode::Edit("find".into()), &steps, "Search", "p", "ignored", &values).unwrap();
        assert_eq!(edited.id, "find");
        assert_eq!(draft_step(&FormMode::Add, &steps, "  ", "p", "", &values), Err("A step needs a title.".to_string()));
        assert_eq!(draft_step(&FormMode::Add, &steps, "T", "  ", "", &values), Err("An agent step needs a prompt.".to_string()));
        values.role = None;
        assert_eq!(draft_step(&FormMode::Add, &steps, "T", "p", "", &values), Err("Choose a role.".to_string()));
        // A gate carries no role, worktree, repeat or workflow, and needs no prompt.
        values.kind = StepKind::Gate;
        values.for_each = Some("find".into());
        values.worktree = Some("find".into());
        let gate = draft_step(&FormMode::Add, &steps, "Approve", "", "", &values).unwrap();
        assert_eq!((gate.kind, gate.role, gate.for_each, gate.in_worktree_of, gate.workflow), (StepKind::Gate, None, None, None, None));
        // A workflow step needs its workflow; the repeat brings its source into the needs.
        values.kind = StepKind::Workflow;
        assert_eq!(draft_step(&FormMode::Add, &steps, "Run", "", "", &values), Err("Choose the workflow to run.".to_string()));
        values.workflow = Some("fix-one".into());
        values.needs.clear();
        let run = draft_step(&FormMode::Add, &steps, "Run", "", "", &values).unwrap();
        assert_eq!((run.workflow.as_deref(), run.for_each.as_deref(), run.in_worktree_of.as_deref()), (Some("fix-one"), Some("find"), None));
        assert_eq!(run.needs, ["find"]);
        assert_eq!(values_of_def(&run).kind, StepKind::Workflow);
        assert_eq!(step_fields(&values_of_def(&run)).needs, ["find"]);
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
    fn steps_move_one_place_within_the_list() {
        let mut steps = vec![step("a", StepKind::Agent, &[]), step("b", StepKind::Agent, &[]), step("c", StepKind::Agent, &[])];
        assert!(!move_step(&mut steps, 0, true));
        assert!(!move_step(&mut steps, 2, false));
        assert!(move_step(&mut steps, 1, true));
        assert_eq!(ids(&steps), ["b", "a", "c"]);
        assert!(move_step(&mut steps, 1, false));
        assert_eq!(ids(&steps), ["b", "c", "a"]);
        assert!(can_move(1, 3, true) && can_move(1, 3, false) && !can_move(0, 3, true) && !can_move(2, 3, false) && !can_move(0, 1, false));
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
        assert_eq!(new_path("", RoleScope::Project), ".metal/workflows/<name>.yaml");
        assert_eq!(new_path("x", RoleScope::Global), "~/.config/metal/workflows/x.yaml");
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
        let other = Leave::Pick(Pick::Library("b".into()));
        assert_eq!(decide_leave(&other, None, false), Decision::Now);
        assert_eq!(decide_leave(&other, Some(("a", false)), false), Decision::Now);
        assert_eq!(decide_leave(&other, Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Pick(Pick::Library("a".into())), Some(("a", false)), true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::Pick(Pick::Run("w1".into())), Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::New, Some(("", true)), true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::New, Some(("a", false)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, Some(("", true)), true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, Some(("", true)), false), Decision::Now);
        assert_eq!(discard_prompt(Some("fix-all")), "Discard your changes to fix-all?");
        assert_eq!(discard_prompt(None), "Discard your changes to the new workflow?");
    }

    #[test]
    fn the_pickers_work_on_the_steps_of_a_draft() {
        let mut find = step("find", StepKind::Agent, &[]);
        find.title = "Find".into();
        let mut each = step("each", StepKind::Agent, &["find"]);
        each.for_each = Some("find".into());
        let steps = vec![find, step("approve", StepKind::Gate, &[]), each, step("build", StepKind::Agent, &[])];
        let listed = |v: Vec<&DefStep>| v.into_iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(listed(need_choices(&steps, None)), ["find", "approve", "each", "build"]);
        assert_eq!(listed(need_choices(&steps, Some("build"))), ["find", "approve", "each"]);
        assert_eq!(listed(agent_choices(&steps, None)), ["find", "build"]);
        assert_eq!(listed(agent_choices(&steps, Some("find"))), ["build"]);
        assert_eq!(draft_needs_text(&steps, &steps[2]), "Needs: Find");
        assert_eq!(draft_needs_text(&steps, &steps[0]), "Needs: Nothing");
        assert_eq!(draft_step_what(&steps[1]), "Gate \u{b7} you");
        assert_eq!(draft_step_what(&steps[3]), "developer");
        // The same pickers work on the steps of a library definition.
        let defs = vec![step_def("a", StepKind::Agent, None), step_def("b", StepKind::Gate, None)];
        assert_eq!(need_choices(&defs, Some("a")).len(), 1);
        assert_eq!(agent_choices(&defs, None).len(), 1);
        // The workflow row leaves out the one being edited and the invalid ones.
        let mut broken = def("broken", WorkflowSource::Global, &[WorkflowSource::Global], vec![]);
        broken.error = Some("bad".into());
        let library = vec![def("one", WorkflowSource::Global, &[WorkflowSource::Global], vec![]), def("two", WorkflowSource::Global, &[WorkflowSource::Global], vec![]), broken];
        assert_eq!(workflow_choices(&library, "one", None), ["two"]);
        assert_eq!(workflow_choices(&library, "new-name", None), ["one", "two"]);
    }
}
