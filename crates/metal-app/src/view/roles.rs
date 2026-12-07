//! The Roles screen: the catalogue of roles, an editor for one role and the matrix of which role
//! has which tool. The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::*;
use gpui_kit::component::{
    IndexPath,
    input::{Textarea, TextareaState},
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
};
use proto::{RoleError, RoleInput, RoleMcpServer, RoleOptions, RoleScope, RoleSummary};

// ---- labels ---------------------------------------------------------------------

/// Where a role's file lives, as the list says it.
pub fn source_label(source: &str) -> &'static str {
    match source {
        "builtin" => "Built-in",
        "global" => "Global",
        "project" => "This project",
        _ => "Other",
    }
}

/// The effort of a role: its value, or "default" when the file sets none.
pub fn effort_label(effort: Option<&str>) -> &str {
    effort.unwrap_or("default")
}

/// A model id as the list shows it: without the "claude-" prefix.
pub fn list_model(model: &str) -> &str {
    model.strip_prefix("claude-").unwrap_or(model)
}

/// The second line of a list row: the model, which gives way when the row is narrow, and the rest.
pub fn role_meta(role: &RoleSummary) -> (String, String) {
    (list_model(&role.model).to_string(), format!(" \u{b7} {} \u{b7} {}", effort_label(role.effort.as_deref()), source_label(&role.source)))
}

pub fn list_heading(count: usize) -> String {
    format!("Roles \u{b7} {count}")
}

/// The toolbar subtitle: the count of roles and, when there are any, of files that failed to load.
pub fn roles_subtitle(roles: usize, errors: usize) -> String {
    let base = format!("{roles} {}", if roles == 1 { "role" } else { "roles" });
    if errors == 0 { base } else { format!("{base} \u{b7} {errors} {} with errors", if errors == 1 { "file" } else { "files" }) }
}

/// The note under the title of a built-in role.
pub fn builtin_note(name: &str) -> String {
    format!("Built-in role. Saving writes your own copy to ~/.config/metal/roles/{name}.md.")
}

/// Where a new role's file goes, for the preview under the name.
pub fn new_path(name: &str, scope: RoleScope) -> String {
    let name = if name.is_empty() { "<name>" } else { name };
    match scope {
        RoleScope::Global => format!("~/.config/metal/roles/{name}.md"),
        RoleScope::Project => format!(".metal/roles/{name}.md"),
    }
}

/// What the confirm under "Remove this file" says remains.
pub fn remove_text(role: &RoleSummary) -> String {
    let below = role.layers.iter().position(|l| *l == role.source).and_then(|ix| ix.checked_sub(1)).map(|ix| role.layers[ix].as_str());
    match below {
        Some("builtin") => format!("The built-in {} role will be used again.", role.title),
        Some("global") => format!("Your global {} role will be used again.", role.title),
        _ => "The role will no longer exist.".to_string(),
    }
}

/// The scope a remove acts on; `None` for a built-in role, whose file cannot be removed.
pub fn remove_scope(source: &str) -> Option<RoleScope> {
    match source {
        "global" => Some(RoleScope::Global),
        "project" => Some(RoleScope::Project),
        _ => None,
    }
}

/// Where Save writes a role that comes from `source`, and whether the write carries the version
/// the editor loaded (a built-in role has no file in the global folder yet).
pub fn save_target(source: &str) -> (RoleScope, bool) {
    match source {
        "project" => (RoleScope::Project, true),
        "global" => (RoleScope::Global, true),
        _ => (RoleScope::Global, false),
    }
}

/// The question above the editor when there is something to lose.
pub fn discard_prompt(name: &str) -> String {
    format!("Discard your changes to {name}?")
}

// ---- name validation ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameProblem {
    Empty,
    Start,
    Chars,
    Taken,
}

impl NameProblem {
    /// The line under the name box; nothing is said about an empty name.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Empty => None,
            Self::Start => Some("The name starts with a lowercase letter."),
            Self::Chars => Some("Use lowercase letters, digits and dashes only."),
            Self::Taken => Some("A role with this name exists already."),
        }
    }
}

/// The role-name pattern of the sidecar: a lowercase letter, then lowercase letters, digits and dashes.
pub fn name_problem(name: &str, taken: &[&str]) -> Option<NameProblem> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return Some(NameProblem::Empty) };
    if !first.is_ascii_lowercase() {
        return Some(if first.is_ascii_digit() || first == '-' { NameProblem::Start } else { NameProblem::Chars });
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Some(NameProblem::Chars);
    }
    taken.contains(&name).then_some(NameProblem::Taken)
}

// ---- the form -------------------------------------------------------------------

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// One entry of a dropdown: the value that is stored and the words shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

impl SearchableListItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone().into()
    }

    fn value(&self) -> &String {
        &self.value
    }
}

fn choice(value: &str, label: &str) -> Choice {
    Choice { value: value.to_string(), label: label.to_string() }
}

/// The offered values, plus `current` when the role has one that is not offered.
fn with_current(offered: &[String], current: &str) -> Vec<Choice> {
    let mut list: Vec<Choice> = offered.iter().map(|v| Choice { value: v.clone(), label: v.clone() }).collect();
    if !current.is_empty() && !offered.iter().any(|v| v == current) {
        list.push(Choice { value: current.to_string(), label: current.to_string() });
    }
    list
}

pub fn model_choices(models: &[String], current: &str) -> Vec<Choice> {
    with_current(models, current)
}

pub fn effort_choices() -> Vec<Choice> {
    let mut list = vec![choice("default", "Default")];
    list.extend(EFFORTS.iter().map(|e| choice(e, e)));
    list
}

/// The value of the Effort dropdown for a role.
pub fn effort_value(effort: Option<&str>) -> String {
    effort.unwrap_or("default").to_string()
}

pub fn effort_from_value(value: &str) -> Option<String> {
    (value != "default" && !value.is_empty()).then(|| value.to_string())
}

pub fn account_choices(accounts: &[String], current: &str) -> Vec<Choice> {
    let mut list = vec![choice("inherit", "Project default")];
    list.extend(with_current(accounts, if current == "inherit" { "" } else { current }));
    list
}

pub fn files_choices() -> Vec<Choice> {
    vec![choice("shared", "Shared checkout"), choice("worktree", "Own worktree"), choice("none", "No files")]
}

/// The value of the "Settings loaded" dropdown: other stored combinations are `other`.
pub fn sources_value(sources: &[String]) -> &'static str {
    match sources {
        [] => "none",
        [one] if one == "project" => "project",
        _ => "other",
    }
}

pub fn sources_choices(sources: &[String]) -> Vec<Choice> {
    let mut list = vec![choice("none", "None"), choice("project", "Project")];
    if sources_value(sources) == "other" {
        list.push(choice("other", &sources.join(", ")));
    }
    list
}

/// What a dropdown value stores; `other` keeps what the file had.
pub fn sources_from_value(value: &str, kept: &[String]) -> Vec<String> {
    match value {
        "none" => Vec::new(),
        "project" => vec!["project".to_string()],
        _ => kept.to_vec(),
    }
}

/// One pattern per line; blank lines and the space around a pattern go.
pub fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

pub fn lines_text(list: &[String]) -> String {
    list.join("\n")
}

/// `list` with `name` added at the end, or removed when it is there.
pub fn toggled(list: &[String], name: &str) -> Vec<String> {
    if list.iter().any(|v| v == name) {
        list.iter().filter(|v| *v != name).cloned().collect()
    } else {
        let mut next = list.to_vec();
        next.push(name.to_string());
        next
    }
}

pub fn toggled_mcp(list: &[RoleMcpServer], name: &str) -> Vec<RoleMcpServer> {
    if list.iter().any(|s| s.name == name) {
        list.iter().filter(|s| s.name != name).cloned().collect()
    } else {
        let mut next = list.to_vec();
        next.push(RoleMcpServer { name: name.to_string(), optional: false });
        next
    }
}

pub fn toggled_optional(list: &[RoleMcpServer], name: &str) -> Vec<RoleMcpServer> {
    list.iter().map(|s| if s.name == name { RoleMcpServer { name: s.name.clone(), optional: !s.optional } } else { s.clone() }).collect()
}

/// The chips of a group: everything offered, then what the role has that is not offered.
pub fn chips_with_extras(offered: &[String], have: &[String]) -> Vec<String> {
    let mut list = offered.to_vec();
    list.extend(have.iter().filter(|h| !offered.contains(h)).cloned());
    list
}

/// The MCP chips: the registry's servers, then servers the role names that the registry lacks
/// (marked with `false`).
pub fn mcp_chips(registry: &[String], have: &[RoleMcpServer]) -> Vec<(String, bool)> {
    let mut list: Vec<(String, bool)> = registry.iter().map(|n| (n.clone(), true)).collect();
    list.extend(have.iter().filter(|s| !registry.contains(&s.name)).map(|s| (s.name.clone(), false)));
    list
}

/// The model a new role starts with: the first offered one with "sonnet" in it.
pub fn default_model(models: &[String]) -> String {
    models.iter().find(|m| m.contains("sonnet")).or_else(|| models.first()).cloned().unwrap_or_else(|| "claude-sonnet-5-5".to_string())
}

/// The form of a new role.
pub fn new_input(options: &RoleOptions) -> RoleInput {
    RoleInput {
        title: String::new(),
        description: String::new(),
        model: default_model(&options.models),
        effort: None,
        account: "inherit".into(),
        tools: vec!["Read".into(), "Grep".into(), "Glob".into()],
        allowed_tools: Vec::new(),
        metal_tools: vec!["report_result".into()],
        mcp_servers: Vec::new(),
        setting_sources: Vec::new(),
        can_spawn: Vec::new(),
        isolation: "shared".into(),
        prompt_mode: "append".into(),
        prompt: String::new(),
    }
}

/// The editor's starting point for a role: its summary and the prompt of its file.
pub fn input_from(role: &RoleSummary, prompt: &str) -> RoleInput {
    RoleInput {
        title: role.title.clone(),
        description: role.description.clone(),
        model: role.model.clone(),
        effort: role.effort.clone(),
        account: if role.account.is_empty() { "inherit".into() } else { role.account.clone() },
        tools: role.tools.clone(),
        allowed_tools: role.allowed_tools.clone(),
        metal_tools: role.metal_tools.clone(),
        mcp_servers: role.mcp_servers.clone(),
        setting_sources: role.setting_sources.clone(),
        can_spawn: role.can_spawn.clone(),
        isolation: if role.isolation.is_empty() { "shared".into() } else { role.isolation.clone() },
        prompt_mode: if role.prompt_mode.is_empty() { "append".into() } else { role.prompt_mode.clone() },
        prompt: prompt.to_string(),
    }
}

/// What the text boxes and dropdowns hold.
pub struct Fields<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub allowed: &'a str,
    pub prompt: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub account: &'a str,
    pub files: &'a str,
    pub sources: &'a str,
}

/// The `RoleInput` of the edited form: the chips and the prompt mode come from `draft`, the text
/// boxes and dropdowns from `fields`; `base` supplies what an "other" settings choice keeps.
pub fn build_input(draft: &RoleInput, base: &RoleInput, fields: &Fields) -> RoleInput {
    RoleInput {
        title: fields.title.to_string(),
        description: fields.description.to_string(),
        model: fields.model.to_string(),
        effort: effort_from_value(fields.effort),
        account: fields.account.to_string(),
        allowed_tools: lines(fields.allowed),
        setting_sources: sources_from_value(fields.sources, &base.setting_sources),
        isolation: fields.files.to_string(),
        prompt: fields.prompt.to_string(),
        ..draft.clone()
    }
}

/// Whether the form holds changes that are not saved.
pub fn is_dirty(current: &RoleInput, base: &RoleInput) -> bool {
    current != base
}

/// Whether Save is enabled: an existing role needs a change; a new one a valid name.
pub fn can_save(is_new: bool, dirty: bool, name: &str, taken: &[&str]) -> bool {
    if is_new { name_problem(name, taken).is_none() } else { dirty }
}

// ---- leaving --------------------------------------------------------------------

/// Something the user asked for that closes the editor.
#[derive(Clone, PartialEq, Debug)]
pub enum Leave {
    /// Another role was picked.
    Select(String),
    /// "New role".
    NewRole,
    /// Cancel of the new-role form.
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

pub fn decide_leave(leave: &Leave, shown: Option<&str>, creating: bool, unsaved: bool) -> Decision {
    match leave {
        Leave::Select(name) if !creating && Some(name.as_str()) == shown => Decision::Nothing,
        Leave::NewRole if creating => Decision::Nothing,
        _ if unsaved => Decision::Ask,
        _ => Decision::Now,
    }
}

// ---- the matrix -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cell {
    Blank,
    /// Available, asks first.
    Asks,
    /// Bash with some commands pre-approved.
    Some,
    /// Available and pre-approved.
    Approved,
}

impl Cell {
    pub fn mark(self) -> &'static str {
        match self {
            Self::Blank => "",
            Self::Asks => "\u{25cb}",
            Self::Some => "\u{25d0}",
            Self::Approved => "\u{25cf}",
        }
    }
}

pub const MATRIX_LEGEND: &str = "\u{25cf} pre-approved \u{b7} \u{25cb} asks you first \u{b7} \u{25d0} some commands pre-approved \u{b7} blank: not available";

#[derive(Clone, Debug, PartialEq)]
pub struct MatrixRow {
    pub label: String,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Approval {
    No,
    /// Only patterns of the tool, like `Bash(git *)`.
    Some,
    /// The tool by name.
    All,
}

fn approval(tool: &str, allowed: &[String]) -> Approval {
    if allowed.iter().any(|a| a == tool) {
        Approval::All
    } else if allowed.iter().any(|a| a.strip_prefix(tool).is_some_and(|rest| rest.starts_with('('))) {
        Approval::Some
    } else {
        Approval::No
    }
}

/// The cell of a group of SDK tools for one role: blank when it has none of them, otherwise
/// pre-approved when every tool of the group it has is.
fn sdk_cell(role: &RoleSummary, group: &[&str]) -> Cell {
    let have: Vec<&&str> = group.iter().filter(|t| role.tools.iter().any(|r| r == **t)).collect();
    if have.is_empty() {
        return Cell::Blank;
    }
    let mut cell = Cell::Approved;
    for tool in have {
        match approval(tool, &role.allowed_tools) {
            Approval::No => return Cell::Asks,
            // Patterns of Bash cover some commands only; for any other tool they count as approved.
            Approval::Some if **tool == *"Bash" => cell = Cell::Some,
            Approval::Some | Approval::All => {}
        }
    }
    cell
}

/// Rows of the matrix, one cell per role in the order of `roles`.
pub fn matrix(roles: &[RoleSummary]) -> Vec<MatrixRow> {
    let sdk: [(&str, &[&str]); 4] = [
        ("Read, Grep, Glob", &["Read", "Grep", "Glob"]),
        ("Edit, Write", &["Edit", "Write"]),
        ("Bash", &["Bash"]),
        ("WebSearch, WebFetch", &["WebSearch", "WebFetch"]),
    ];
    let mut rows: Vec<MatrixRow> =
        sdk.iter().map(|(label, group)| MatrixRow { label: (*label).to_string(), cells: roles.iter().map(|r| sdk_cell(r, group)).collect() }).collect();
    let mut servers: Vec<&str> = Vec::new();
    for role in roles {
        for server in &role.mcp_servers {
            if !servers.contains(&server.name.as_str()) {
                servers.push(&server.name);
            }
        }
    }
    for server in servers {
        let cells = roles.iter().map(|r| if r.mcp_servers.iter().any(|s| s.name == server) { Cell::Approved } else { Cell::Blank }).collect();
        rows.push(MatrixRow { label: format!("{server} (MCP)"), cells });
    }
    for tool in ["spawn_agent", "ask_user", "memory_write"] {
        let cells = roles.iter().map(|r| if r.metal_tools.iter().any(|t| t == tool) { Cell::Approved } else { Cell::Blank }).collect();
        rows.push(MatrixRow { label: tool.to_string(), cells });
    }
    rows
}

const MATRIX_ROLE_WIDTH: f32 = 96.;
const MATRIX_ROW_HEIGHT: f32 = 26.;
/// Least width of one tool column of the matrix; narrower, the matrix scrolls sideways.
const MATRIX_COLUMN_WIDTH: f32 = 72.;

/// The least width of the scrolling part of the matrix with this many tool columns; the role column is fixed beside it.
pub fn matrix_min_width(columns: usize) -> f32 {
    MATRIX_COLUMN_WIDTH * columns as f32
}

/// Width of the role list on the left.
const LIST_WIDTH: f32 = 230.;
/// The editor is not worth less than this beside the list; narrower, the list goes above it.
const MIN_EDITOR_WIDTH: f32 = 520.;

/// Whether the role list stacks above the editor, in a window of this width: the pane left of
/// Master's chat and right of the source list would give the editor less than [`MIN_EDITOR_WIDTH`].
pub fn roles_is_stacked(window_width: f32) -> bool {
    window_width - memory::SIDE_PANES - LIST_WIDTH < MIN_EDITOR_WIDTH
}

/// The heading of a matrix column: the tool group in one short word.
pub fn short_header(label: &str) -> String {
    match label {
        "Read, Grep, Glob" => "Read".to_string(),
        "Edit, Write" => "Edit".to_string(),
        "WebSearch, WebFetch" => "Web".to_string(),
        "spawn_agent" => "spawn".to_string(),
        "memory_write" => "memory".to_string(),
        other => other.strip_suffix(" (MCP)").unwrap_or(other).to_string(),
    }
}

// ---- state and requests ---------------------------------------------------------

/// A request to the sidecar whose answer the screen waits for.
#[derive(Clone, Debug)]
pub enum Call {
    Read { name: String },
    Write { name: String, input: RoleInput, is_new: bool },
    Delete { name: String },
    Reload,
}

struct Loaded {
    name: String,
    prompt: String,
    updated_at: String,
}

type Select1 = Entity<SelectState<Vec<Choice>>>;

struct Editor {
    /// The role being edited; the name box of a new role holds it until the first save.
    name: String,
    is_new: bool,
    /// The form as it was loaded; the editor has unsaved changes when the form differs.
    base: RoleInput,
    /// The chips and the prompt mode; the other values live in the boxes and dropdowns.
    draft: RoleInput,
    /// The version of the file the editor loaded, sent as `baseUpdatedAt`.
    base_updated_at: Option<String>,
    /// Set when the sidecar refused the save because the file changed.
    conflict: Option<String>,
    name_box: Option<Entity<InputState>>,
    title: Entity<InputState>,
    description: Entity<InputState>,
    allowed: Entity<TextareaState>,
    prompt: Entity<TextareaState>,
    model: Select1,
    effort: Select1,
    account: Select1,
    files: Select1,
    sources: Select1,
    _subs: Vec<Subscription>,
}

impl Editor {
    fn selected(select: &Select1, cx: &App, fallback: &str) -> String {
        select.read(cx).selected_value().cloned().unwrap_or_else(|| fallback.to_string())
    }

    /// The form as the boxes, dropdowns and chips hold it now.
    fn current(&self, cx: &App) -> RoleInput {
        let (title, description, allowed, prompt) =
            (self.title.read(cx).value(), self.description.read(cx).value(), self.allowed.read(cx).value(), self.prompt.read(cx).value());
        let fields = Fields {
            title: title.as_ref(),
            description: description.as_ref(),
            allowed: allowed.as_ref(),
            prompt: prompt.as_ref(),
            model: &Self::selected(&self.model, cx, &self.base.model),
            effort: &Self::selected(&self.effort, cx, &effort_value(self.base.effort.as_deref())),
            account: &Self::selected(&self.account, cx, &self.base.account),
            files: &Self::selected(&self.files, cx, &self.base.isolation),
            sources: &Self::selected(&self.sources, cx, sources_value(&self.base.setting_sources)),
        };
        build_input(&self.draft, &self.base, &fields)
    }

    fn typed_name(&self, cx: &App) -> String {
        self.name_box.as_ref().map(|b| b.read(cx).value().trim().to_string()).unwrap_or_else(|| self.name.clone())
    }
}

pub struct State {
    roles: Vec<RoleSummary>,
    errors: Vec<RoleError>,
    options: RoleOptions,
    /// The role the user picked; the first one when `None` or gone.
    selected: Option<String>,
    /// Set while the new-role form is open: the scope chosen there.
    new_scope: Option<RoleScope>,
    editor: Option<Editor>,
    /// The prompt that arrived and waits for the next render to become an editor.
    loaded: Option<Loaded>,
    /// The role whose `role.read` is on its way.
    reading: Option<String>,
    read_error: Option<String>,
    /// The roles changed on disk; the editor reads again when it holds no unsaved changes.
    stale: bool,
    saving: bool,
    leave: Option<Leave>,
    confirm_remove: bool,
    /// The last error of a request, shown under the toolbar.
    error: Option<String>,
    pending: HashMap<u64, Call>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            roles: Vec::new(),
            errors: Vec::new(),
            options: RoleOptions::default(),
            selected: None,
            new_scope: None,
            editor: None,
            loaded: None,
            reading: None,
            read_error: None,
            stale: false,
            saving: false,
            leave: None,
            confirm_remove: false,
            error: None,
            pending: HashMap::new(),
        }
    }
}

impl State {
    /// The role the right pane shows: the picked one, else the first.
    fn shown_name(&self) -> Option<String> {
        self.selected.as_ref().filter(|s| self.roles.iter().any(|r| r.name == **s)).or_else(|| self.roles.first().map(|r| &r.name)).cloned()
    }

    fn shown(&self) -> Option<&RoleSummary> {
        let name = self.shown_name()?;
        self.roles.iter().find(|r| r.name == name)
    }

    fn taken(&self) -> Vec<&str> {
        self.roles.iter().map(|r| r.name.as_str()).collect()
    }

    /// Drops the editor and everything that belongs to it.
    fn close_editor(&mut self) {
        self.editor = None;
        self.loaded = None;
        self.reading = None;
        self.read_error = None;
        self.leave = None;
        self.confirm_remove = false;
        self.stale = false;
    }
}

/// A control in a box as tall as an input, centred, so controls of different heights share one line.
pub(super) fn control(content: impl IntoElement) -> Div {
    div().h(px(32.)).flex().items_center().child(content)
}

pub(super) fn field(label: &'static str, muted: Hsla, content: impl IntoElement) -> Div {
    v_flex().gap_1().min_w_0().child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label)).child(content)
}

/// A toggle chip: filled when on.
fn chip(id: impl Into<ElementId>, label: String, on: bool, mono: Option<SharedString>, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (accent, hover, secondary, muted) = (accent(cx), theme.list_hover, theme.secondary, theme.muted_foreground);
    div()
        .id(id)
        .flex_none()
        .whitespace_nowrap()
        .px_2()
        .py_0p5()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .when_some(mono, |d, family| d.font_family(family))
        .when(on, |d| d.bg(accent.opacity(0.16)).border_color(accent.opacity(0.5)).text_color(accent))
        .when(!on, |d| d.bg(secondary).border_color(secondary).text_color(muted).hover(move |s| s.bg(hover)))
        .child(label)
}

pub(super) fn text_input_sub(entity: &Entity<InputState>, cx: &mut Context<AppView>) -> Subscription {
    cx.subscribe(entity, |_, _, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            cx.notify();
        }
    })
}

pub(super) fn textarea_sub(entity: &Entity<TextareaState>, cx: &mut Context<AppView>) -> Subscription {
    cx.subscribe(entity, |_, _, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            cx.notify();
        }
    })
}

fn select_sub(entity: &Select1, cx: &mut Context<AppView>) -> Subscription {
    cx.subscribe(entity, |_, _, _: &SelectEvent<Vec<Choice>>, cx| cx.notify())
}

fn make_select(choices: Vec<Choice>, current: &str, window: &mut Window, cx: &mut Context<AppView>) -> Select1 {
    let ix = choices.iter().position(|c| c.value == current);
    cx.new(|cx| SelectState::new(choices, ix.map(|i| IndexPath::default().row(i)), window, cx))
}

impl AppView {
    // ---- data from the sidecar ---------------------------------------------------

    pub(super) fn apply_roles(&mut self, roles: Vec<RoleSummary>, errors: Vec<RoleError>) {
        self.roles.roles = roles;
        self.roles.errors = errors;
        self.roles.stale = true;
    }

    pub(super) fn apply_role_options(&mut self, options: RoleOptions) {
        self.roles.options = options;
    }

    pub(super) fn roles_subtitle(&self) -> String {
        roles_subtitle(self.roles.roles.len(), self.roles.errors.len())
    }

    /// Whether the editor holds changes that are not saved.
    pub(super) fn roles_unsaved(&self, cx: &App) -> bool {
        let Some(editor) = self.roles.editor.as_ref() else { return false };
        if editor.is_new {
            return !editor.typed_name(cx).is_empty() || is_dirty(&editor.current(cx), &editor.base);
        }
        is_dirty(&editor.current(cx), &editor.base)
    }

    fn roles_request(&mut self, command: Command, call: Call) -> bool {
        match self.request(command) {
            Some(id) => {
                self.roles.pending.insert(id, call);
                true
            }
            None => false,
        }
    }

    fn ask_role_read(&mut self, name: String) {
        self.roles.read_error = None;
        if self.roles_request(Command::RoleRead { name: name.clone() }, Call::Read { name: name.clone() }) {
            self.roles.reading = Some(name);
        } else {
            self.roles.read_error = Some("The sidecar is not running.".into());
        }
    }

    /// Makes what the pane shows belong to the role on screen: builds the editor from an arrived
    /// prompt, opens the new-role form and asks for the prompt of the role shown.
    pub(super) fn sync_roles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != Screen::Roles {
            return;
        }
        if let Some(loaded) = self.roles.loaded.take() {
            self.apply_loaded(loaded, window, cx);
        }
        if self.roles.new_scope.is_some() {
            if self.roles.editor.as_ref().is_none_or(|e| !e.is_new) {
                let base = new_input(&self.roles.options);
                let editor = self.build_editor(String::new(), base, None, true, window, cx);
                self.roles.editor = Some(editor);
            }
            return;
        }
        let Some(shown) = self.roles.shown_name() else { return };
        if self.roles.editor.as_ref().is_some_and(|e| e.is_new || e.name != shown) {
            self.roles.editor = None;
        }
        let have_editor = self.roles.editor.is_some();
        if !have_editor {
            if self.roles.reading.is_none() && self.roles.read_error.is_none() && self.roles.loaded.is_none() {
                self.roles.stale = false;
                self.ask_role_read(shown);
            }
        } else if std::mem::take(&mut self.roles.stale) && self.roles.reading.is_none() && !self.roles_unsaved(cx) {
            self.ask_role_read(shown);
        }
    }

    fn apply_loaded(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let Some(role) = self.roles.roles.iter().find(|r| r.name == loaded.name).cloned() else { return };
        let base = input_from(&role, &loaded.prompt);
        if self.roles.editor.as_ref().is_some_and(|e| e.name == loaded.name && !e.is_new) {
            if self.roles_unsaved(cx) {
                return;
            }
            if let Some(editor) = self.roles.editor.as_mut().filter(|e| e.base == base) {
                editor.base_updated_at = Some(loaded.updated_at);
                return;
            }
        }
        let editor = self.build_editor(loaded.name, base, Some(loaded.updated_at), false, window, cx);
        self.roles.editor = Some(editor);
    }

    fn build_editor(&mut self, name: String, base: RoleInput, updated_at: Option<String>, is_new: bool, window: &mut Window, cx: &mut Context<Self>) -> Editor {
        let accounts: Vec<String> = self.accounts.iter().map(|a| a.name.clone()).collect();
        let name_box = is_new.then(|| cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes")));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("What the role is called"));
        let description = cx.new(|cx| InputState::new(window, cx).placeholder("When another agent should choose this role"));
        let allowed = cx.new(|cx| TextareaState::new(window, cx).placeholder("Bash(git log *)"));
        let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("What the agent should do and how"));
        title.update(cx, |input, cx| input.set_value(base.title.clone(), window, cx));
        description.update(cx, |input, cx| input.set_value(base.description.clone(), window, cx));
        allowed.update(cx, |input, cx| input.set_value(lines_text(&base.allowed_tools), window, cx));
        prompt.update(cx, |input, cx| input.set_value(base.prompt.clone(), window, cx));
        let model = make_select(model_choices(&self.roles.options.models, &base.model), &base.model, window, cx);
        let effort = make_select(effort_choices(), &effort_value(base.effort.as_deref()), window, cx);
        let account = make_select(account_choices(&accounts, &base.account), &base.account, window, cx);
        let files = make_select(files_choices(), &base.isolation, window, cx);
        let sources = make_select(sources_choices(&base.setting_sources), sources_value(&base.setting_sources), window, cx);
        let mut subs = vec![text_input_sub(&title, cx), text_input_sub(&description, cx), textarea_sub(&allowed, cx), textarea_sub(&prompt, cx)];
        subs.extend([&model, &effort, &account, &files, &sources].map(|s| select_sub(s, cx)));
        if let Some(name_box) = name_box.as_ref() {
            subs.push(text_input_sub(name_box, cx));
        }
        Editor {
            name,
            is_new,
            draft: base.clone(),
            base,
            base_updated_at: updated_at,
            conflict: None,
            name_box,
            title,
            description,
            allowed,
            prompt,
            model,
            effort,
            account,
            files,
            sources,
            _subs: subs,
        }
    }

    // ---- actions -------------------------------------------------------------------

    fn roles_request_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        let shown = self.roles.shown_name();
        let creating = self.roles.new_scope.is_some();
        match decide_leave(&leave, shown.as_deref(), creating, self.roles_unsaved(cx)) {
            Decision::Nothing => {}
            Decision::Now => self.roles_perform_leave(leave, cx),
            Decision::Ask => self.roles.leave = Some(leave),
        }
        cx.notify();
    }

    /// Asks before another screen replaces Roles while the editor holds unsaved changes. Returns
    /// true when the screen may change at once.
    pub(super) fn roles_may_leave_for(&mut self, screen: Screen, cx: &App) -> bool {
        if self.screen != Screen::Roles || screen == Screen::Roles || !self.roles_unsaved(cx) {
            return true;
        }
        self.roles.leave = Some(Leave::Screen(screen));
        false
    }

    fn roles_perform_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        self.roles.close_editor();
        self.roles.error = None;
        match leave {
            Leave::Select(name) => {
                self.roles.selected = Some(name);
                self.roles.new_scope = None;
            }
            Leave::NewRole => self.roles.new_scope = Some(RoleScope::Global),
            Leave::Close => self.roles.new_scope = None,
            Leave::Screen(screen) => {
                self.roles.new_scope = None;
                self.open_screen(screen, cx);
            }
        }
        cx.notify();
    }

    fn roles_discard(&mut self, cx: &mut Context<Self>) {
        if let Some(leave) = self.roles.leave.take() {
            self.roles_perform_leave(leave, cx);
        }
    }

    fn roles_keep_editing(&mut self, cx: &mut Context<Self>) {
        self.roles.leave = None;
        cx.notify();
    }

    fn select_role(&mut self, name: String, cx: &mut Context<Self>) {
        self.roles_request_leave(Leave::Select(name), cx);
    }

    fn open_role_registry(&mut self, cx: &mut Context<Self>) {
        self.open_screen(Screen::Registry, cx);
    }

    fn set_new_scope(&mut self, scope: RoleScope, cx: &mut Context<Self>) {
        if self.roles.new_scope.is_some() {
            self.roles.new_scope = Some(scope);
        }
        cx.notify();
    }

    fn edit_draft(&mut self, change: impl FnOnce(&mut RoleInput), cx: &mut Context<Self>) {
        if let Some(editor) = self.roles.editor.as_mut() {
            change(&mut editor.draft);
        }
        cx.notify();
    }

    fn toggle_role_tool(&mut self, tool: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.tools = toggled(&d.tools, &tool), cx);
    }

    fn toggle_role_metal_tool(&mut self, tool: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.metal_tools = toggled(&d.metal_tools, &tool), cx);
    }

    fn toggle_role_spawn(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.can_spawn = toggled(&d.can_spawn, &name), cx);
    }

    fn toggle_role_mcp(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.mcp_servers = toggled_mcp(&d.mcp_servers, &name), cx);
    }

    fn toggle_role_mcp_optional(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.mcp_servers = toggled_optional(&d.mcp_servers, &name), cx);
    }

    fn set_prompt_mode(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.prompt_mode = mode.to_string(), cx);
    }

    /// Sends the form as `role.write`. `scope` and `base` say where it goes and which version it
    /// starts from.
    fn send_role_write(&mut self, name: String, scope: RoleScope, base: Option<String>, cx: &mut Context<Self>) {
        let Some(editor) = self.roles.editor.as_ref().filter(|_| !self.roles.saving) else { return };
        let (input, is_new) = (editor.current(cx), editor.is_new);
        self.roles.error = None;
        let command = Command::RoleWrite { name: name.clone(), scope, role: input.clone(), base_updated_at: base };
        if self.roles_request(command, Call::Write { name, input, is_new }) {
            self.roles.saving = true;
        } else {
            self.roles.error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    fn save_role(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.roles.editor.as_ref() else { return };
        if editor.is_new {
            let name = editor.typed_name(cx);
            if let Some(problem) = name_problem(&name, &self.roles.taken()) {
                self.roles.error = Some(problem.message().unwrap_or("Enter a name for the role.").to_string());
                cx.notify();
                return;
            }
            let scope = self.roles.new_scope.unwrap_or(RoleScope::Global);
            self.send_role_write(name, scope, None, cx);
            return;
        }
        let (name, base) = (editor.name.clone(), editor.base_updated_at.clone());
        let Some(source) = self.roles.shown().map(|r| r.source.clone()) else { return };
        let (scope, with_base) = save_target(&source);
        self.send_role_write(name, scope, with_base.then_some(base).flatten(), cx);
    }

    /// "Override in this project": writes the form to the project folder as a new file.
    fn override_role(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.roles.editor.as_ref().filter(|e| !e.is_new).map(|e| e.name.clone()) else { return };
        self.send_role_write(name, RoleScope::Project, None, cx);
    }

    /// "Overwrite": writes again, based on the version the other writer left.
    fn overwrite_role(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.roles.editor.as_mut() else { return };
        let (name, base) = (editor.name.clone(), editor.conflict.take());
        let Some(source) = self.roles.shown().map(|r| r.source.clone()) else { return };
        self.send_role_write(name, save_target(&source).0, base, cx);
    }

    /// "Load the file's version": the form is dropped and the file is read again.
    fn load_role_file(&mut self, cx: &mut Context<Self>) {
        self.roles.close_editor();
        self.roles.error = None;
        cx.notify();
    }

    fn ask_remove_role(&mut self, cx: &mut Context<Self>) {
        self.roles.confirm_remove = true;
        cx.notify();
    }

    fn cancel_remove_role(&mut self, cx: &mut Context<Self>) {
        self.roles.confirm_remove = false;
        cx.notify();
    }

    fn remove_role(&mut self, cx: &mut Context<Self>) {
        let Some(role) = self.roles.shown() else { return };
        let (name, scope) = (role.name.clone(), remove_scope(&role.source));
        let Some(scope) = scope else { return };
        self.roles.error = None;
        self.roles.confirm_remove = false;
        if !self.roles_request(Command::RoleDelete { name: name.clone(), scope }, Call::Delete { name }) {
            self.roles.error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    fn reload_roles(&mut self, cx: &mut Context<Self>) {
        self.roles.error = None;
        if !self.roles_request(Command::RolesReload {}, Call::Reload) {
            self.roles.error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    pub(super) fn take_roles_call(&mut self, id: i64) -> Option<Call> {
        u64::try_from(id).ok().and_then(|id| self.roles.pending.remove(&id))
    }

    pub(super) fn finish_roles_call(&mut self, call: Call, response: proto::Response) {
        let error = (!response.ok).then(|| response.error.clone().unwrap_or_else(|| "The request failed.".into()));
        match call {
            Call::Read { name } => {
                if self.roles.reading.as_deref() == Some(name.as_str()) {
                    self.roles.reading = None;
                }
                match error {
                    Some(error) => self.roles.read_error = Some(error),
                    None => match serde_json::from_value::<proto::RoleBody>(response.result) {
                        Ok(body) => {
                            let wanted = self.roles.new_scope.is_none()
                                && (self.roles.shown_name().as_deref() == Some(name.as_str()) || self.roles.editor.as_ref().is_some_and(|e| e.name == name));
                            if wanted {
                                self.roles.loaded = Some(Loaded { name, prompt: body.prompt, updated_at: body.updated_at });
                            }
                        }
                        Err(_) => self.roles.read_error = Some("The sidecar answered without the prompt of the role.".into()),
                    },
                }
            }
            Call::Write { name, input, is_new } => {
                self.roles.saving = false;
                if let Some(error) = error {
                    self.roles.error = Some(error);
                    return;
                }
                // An answer that is not a result with a `conflict` field counts as saved.
                let conflict = serde_json::from_value::<proto::RoleWriteResult>(response.result).ok().and_then(|r| r.conflict);
                if let Some(conflict) = conflict {
                    if let Some(editor) = self.roles.editor.as_mut().filter(|e| e.name == name) {
                        editor.conflict = Some(conflict.updated_at);
                    }
                    return;
                }
                if is_new {
                    self.roles.close_editor();
                    self.roles.new_scope = None;
                    self.roles.selected = Some(name);
                } else if let Some(editor) = self.roles.editor.as_mut().filter(|e| e.name == name) {
                    editor.base = input;
                    editor.conflict = None;
                    // The new version of the file is read again, so the next save starts from it.
                    self.roles.stale = true;
                }
            }
            Call::Delete { name } => {
                if let Some(error) = error {
                    self.roles.error = Some(error);
                    return;
                }
                if self.roles.shown_name().as_deref() == Some(name.as_str()) {
                    self.roles.close_editor();
                }
            }
            Call::Reload => {
                if let Some(error) = error {
                    self.roles.error = Some(error);
                }
            }
        }
    }

    // ---- rendering -----------------------------------------------------------------

    /// The buttons of the toolbar.
    pub(super) fn render_roles_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.roles.editor.as_ref();
        let dirty = self.roles_unsaved(cx);
        let name = editor.map(|e| e.typed_name(cx)).unwrap_or_default();
        let creating = self.roles.new_scope.is_some();
        let save_enabled = editor.is_some() && !self.roles.saving && can_save(creating, dirty, &name, &self.roles.taken());
        let can_override = !creating && editor.is_some() && self.roles.shown().is_some_and(|r| r.source != "project");
        h_flex()
            .flex_none()
            .gap_2()
            .whitespace_nowrap()
            .child(
                Button::new("role-new")
                    .small()
                    .label("New role")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::NewRole, cx))),
            )
            .when(can_override, |row| {
                row.child(
                    Button::new("role-override")
                        .small()
                        .label("Override in this project")
                        .disabled(!self.has_project || self.roles.saving)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.override_role(cx))),
                )
            })
            .child(
                Button::new("role-save")
                    .small()
                    .primary()
                    .label("Save")
                    .disabled(!save_enabled)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_role(cx))),
            )
    }

    pub(super) fn render_roles(&self, window_width: f32, window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (danger, warning, border) = (theme.danger, theme.warning, theme.border);
        let creating = self.roles.new_scope.is_some();
        let role = self.roles.shown().filter(|_| !creating);
        let error = self.roles.error.clone();
        // The strip between the toolbar and the scrolling pane: the error, the discard prompt and the conflict.
        let discard_row = self.roles.leave.as_ref().map(|_| {
            let title = role.map(|r| r.title.clone()).unwrap_or_else(|| "the new role".to_string());
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .child(div().min_w_0().text_sm().text_color(warning).child(discard_prompt(&title)))
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(Button::new("role-discard").xsmall().danger().label("Discard").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_discard(cx))))
                        .child(
                            Button::new("role-keep-editing")
                                .xsmall()
                                .label("Keep editing")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_keep_editing(cx))),
                        ),
                )
        });
        let conflict_row = self.roles.editor.as_ref().and_then(|e| e.conflict.as_ref()).map(|_| {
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
                            Button::new("role-overwrite")
                                .xsmall()
                                .danger()
                                .label("Overwrite")
                                .disabled(self.roles.saving)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_role(cx))),
                        )
                        .child(
                            Button::new("role-load-file")
                                .xsmall()
                                .label("Load the file's version")
                                .disabled(self.roles.saving)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_role_file(cx))),
                        ),
                )
        });
        let strip = error.is_some() || discard_row.is_some() || conflict_row.is_some();
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .w_full()
            .when(strip, |col| {
                col.child(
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
            })
            .child(if roles_is_stacked(window_width) {
                // The list is a short scrolling card above the editor, which takes the full width.
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_roles_list(Some(workflows::stacked_list_max_height(window_height)), cx))
                    .child(self.render_roles_main(cx))
                    .into_any_element()
            } else {
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.render_roles_list(None, cx))
                    .child(self.render_roles_main(cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    /// The list of roles; `stacked_max_height` is set when it sits above the editor.
    fn render_roles_list(&self, stacked_max_height: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, danger, active, hover) = (theme.border, theme.muted_foreground, theme.danger, theme.list_active, theme.list_hover);
        let mono = theme.mono_font_family.clone();
        let shown = self.roles.shown_name().filter(|_| self.roles.new_scope.is_none());
        let rows: Vec<AnyElement> = self
            .roles
            .roles
            .iter()
            .enumerate()
            .map(|(ix, role)| {
                let name = role.name.clone();
                div()
                    .id(("role-row", ix))
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(shown.as_deref() == Some(role.name.as_str()), |d| d.bg(active))
                    .hover(move |s| s.bg(hover))
                    .child(div().font_weight(FontWeight::MEDIUM).child(role.title.clone()))
                    .child({
                        let (model, rest) = role_meta(role);
                        h_flex()
                            .text_xs()
                            .text_color(muted)
                            .child(div().min_w_0().truncate().child(model))
                            .child(div().flex_none().whitespace_nowrap().child(rest))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_role(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let errors: Vec<AnyElement> = self
            .roles
            .errors
            .iter()
            .map(|e| {
                v_flex()
                    .gap_0p5()
                    .child(div().text_xs().font_family(mono.clone()).child(e.path.clone()))
                    .child(div().text_xs().text_color(danger).child(e.error.clone()))
                    .into_any_element()
            })
            .collect();
        let has_errors = !errors.is_empty();
        v_flex()
            .id("roles-list")
            .flex_none()
            .overflow_y_scroll()
            .p_2()
            .gap_0p5()
            .border_color(border)
            .map(|list| match stacked_max_height {
                Some(max) => list.w_full().max_h(px(max)).border_b_1(),
                None => list.w(px(LIST_WIDTH)).h_full().border_r_1(),
            })
            .child(div().px_2().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(list_heading(self.roles.roles.len())))
            .children(rows)
            .when(has_errors, |col| {
                col.child(div().px_2().pt_3().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Could not be loaded"))
                    .child(v_flex().px_2().gap_2().children(errors))
            })
            .child(
                div().px_2().pt_2().child(
                    Button::new("roles-reload")
                        .small()
                        .label("Reload")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload_roles(cx))),
                ),
            )
    }

    fn render_roles_main(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, warning) = (theme.muted_foreground, theme.danger, theme.warning);
        let mono = theme.mono_font_family.clone();
        let editor = self.roles.editor.as_ref();
        let creating = self.roles.new_scope.is_some();
        let role = self.roles.shown().filter(|_| !creating);

        let header = if creating {
            let name = editor.map(|e| e.typed_name(cx)).unwrap_or_default();
            let scope = self.roles.new_scope.unwrap_or(RoleScope::Global);
            let invalid = name_problem(&name, &self.roles.taken());
            let problem = invalid.and_then(NameProblem::message);
            let scope_group = seg_group(
                vec![
                    seg_item("role-scope-global", "Global".into(), scope == RoleScope::Global, false, cx)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_new_scope(RoleScope::Global, cx)))
                        .into_any_element(),
                    {
                        let item = seg_item("role-scope-project", "Only this project".into(), scope == RoleScope::Project, !self.has_project, cx);
                        if self.has_project {
                            item.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_new_scope(RoleScope::Project, cx))).into_any_element()
                        } else {
                            item.into_any_element()
                        }
                    },
                ],
                cx,
            );
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("New role"))
                        .when(invalid.is_none(), |row| row.child(div().text_xs().font_family(mono.clone()).text_color(muted).child(new_path(&name, scope)))),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .items_start()
                        .child(div().w(px(240.)).child(field("Name", muted, control(editor.and_then(|e| e.name_box.as_ref()).map(|b| Input::new(b)).into_any_element_or_empty()))))
                        .child(field("Scope", muted, control(scope_group)))
                        .child(field(
                            "\u{a0}",
                            muted,
                            control(
                                Button::new("role-new-cancel")
                                    .small()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::Close, cx))),
                            ),
                        )),
                )
                .when_some(problem, |col, text| col.child(div().text_xs().text_color(danger).child(text)))
                .into_any_element()
        } else if let Some(role) = role {
            let removable = editor.is_some() && remove_scope(&role.source).is_some();
            let remove = removable.then(|| {
                if self.roles.confirm_remove {
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(Button::new("role-remove-yes").xsmall().danger().label("Remove").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.remove_role(cx))))
                        .child(Button::new("role-remove-no").xsmall().label("Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_role(cx))))
                        .into_any_element()
                } else {
                    Button::new("role-remove")
                        .small()
                        .label("Remove this file")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_remove_role(cx)))
                        .into_any_element()
                }
            });
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .items_baseline()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(role.title.clone()))
                        .child(div().min_w_0().text_xs().font_family(mono.clone()).text_color(muted).child(role.path.clone()))
                        .child(div().flex_1())
                        .when_some(remove, |row, remove| row.child(remove)),
                )
                .when(removable && self.roles.confirm_remove, |col| {
                    col.child(div().text_sm().text_color(warning).child(format!("Remove {}? {}", role_file(role), remove_text(role))))
                })
                .when(role.source == "builtin", |col| col.child(div().text_sm().text_color(muted).child(builtin_note(&role.name))))
                .into_any_element()
        } else {
            div().text_sm().text_color(muted).child("No roles.").into_any_element()
        };

        let body = match (editor, self.roles.read_error.as_ref()) {
            (Some(editor), _) => self.render_role_editor(editor, cx).into_any_element(),
            (None, Some(error)) => div().text_sm().text_color(danger).child(error.clone()).into_any_element(),
            (None, None) if role.is_some() => div().text_sm().text_color(muted).child("Loading\u{2026}").into_any_element(),
            (None, None) => div().into_any_element(),
        };

        div()
            .id("roles-main")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .gap_3()
                    .p_4()
                    .child(header)
                    .child(body)
                    .child(self.render_matrix(cx)),
            )
    }

    fn render_role_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let mono = theme.mono_font_family.clone();
        let draft = &editor.draft;

        let dropdown = |label: &'static str, select: &Select1, min: f32, grow: f32| {
            div().flex_grow(grow).flex_basis(px(min)).min_w(px(min)).max_w_full().child(field(label, muted, Select::new(select).small().w_full()))
        };
        // Two rows, so no value is cut: Model, Effort and Account, then Files and Settings loaded.
        let dropdowns = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(dropdown("Model", &editor.model, 190., 2.))
                    .child(dropdown("Effort", &editor.effort, 120., 1.))
                    .child(dropdown("Account", &editor.account, 150., 1.)),
            )
            .child(h_flex().flex_wrap().gap_3().child(dropdown("Files", &editor.files, 170., 1.)).child(dropdown("Settings loaded", &editor.sources, 170., 1.)));

        let mode_group = seg_group(
            vec![
                seg_item("role-mode-append", "Added to the default prompt".into(), draft.prompt_mode != "replace", false, cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_prompt_mode("append", cx)))
                    .into_any_element(),
                seg_item("role-mode-replace", "Replaces the default prompt".into(), draft.prompt_mode == "replace", false, cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_prompt_mode("replace", cx)))
                    .into_any_element(),
            ],
            cx,
        );

        let options = &self.roles.options;
        let tool_chips: Vec<AnyElement> = chips_with_extras(&options.tools, &draft.tools)
            .into_iter()
            .enumerate()
            .map(|(ix, tool)| {
                let (on, t) = (draft.tools.contains(&tool), tool.clone());
                chip(("role-tool", ix), tool, on, Some(mono.clone()), cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_tool(t.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let metal_chips: Vec<AnyElement> = chips_with_extras(&options.metal_tools, &draft.metal_tools)
            .into_iter()
            .enumerate()
            .map(|(ix, tool)| {
                let (on, t) = (draft.metal_tools.contains(&tool), tool.clone());
                chip(("role-metal", ix), tool, on, Some(mono.clone()), cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_metal_tool(t.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let spawn_chips: Vec<AnyElement> = self
            .roles
            .roles
            .iter()
            .filter(|r| r.name != editor.name)
            .enumerate()
            .map(|(ix, r)| {
                let (on, name) = (draft.can_spawn.contains(&r.name), r.name.clone());
                chip(("role-spawn", ix), r.title.clone(), on, None, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_spawn(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let registry: Vec<String> = self.mcp.iter().map(|s| s.name.clone()).collect();
        let mcp_chips: Vec<AnyElement> = mcp_chips(&registry, &draft.mcp_servers)
            .into_iter()
            .enumerate()
            .map(|(ix, (name, in_registry))| {
                let chosen = draft.mcp_servers.iter().find(|s| s.name == name);
                let (on, optional) = (chosen.is_some(), chosen.is_some_and(|s| s.optional));
                let label = if in_registry { name.clone() } else { format!("{name} (not in the registry)") };
                let (toggle_name, optional_name) = (name.clone(), name);
                h_flex()
                    .gap_0p5()
                    .child(
                        chip(("role-mcp", ix), label, on, Some(mono.clone()), cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_mcp(toggle_name.clone(), cx))),
                    )
                    .when(on, |row| {
                        row.child(
                            chip(("role-mcp-optional", ix), "optional".to_string(), optional, None, cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_mcp_optional(optional_name.clone(), cx))),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        let chips = |items: Vec<AnyElement>| h_flex().flex_wrap().gap_1().items_center().w_full().min_w_0().children(items);
        // Groups wrap by themselves: two per line when the pane is wide enough, one otherwise.
        let group = |content: Div| div().flex_grow(1.).flex_basis(px(260.)).min_w(px(260.)).max_w_full().child(content);
        let card = h_flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(group(field("Tools", muted, chips(tool_chips))))
            .child(group(field(
                "Pre-approved, never asks",
                muted,
                v_flex()
                    .gap_1()
                    .child(Textarea::new(&editor.allowed).h(px(96.)).font_family(mono.clone()))
                    .child(div().text_xs().text_color(muted).child("One pattern per line, like Bash(git log *).")),
            )))
            .child(group(field("Orchestration tools", muted, chips(metal_chips))))
            .child(group(field(
                "May spawn",
                muted,
                chips(spawn_chips).when(draft.can_spawn.is_empty(), |row| row.child(div().text_sm().text_color(muted).child("Nothing"))),
            )))
            .child(
                div().w_full().child(field(
                    "MCP servers",
                    muted,
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .w_full()
                        .min_w_0()
                        .child(chips(mcp_chips))
                        .when(registry.is_empty() && draft.mcp_servers.is_empty(), |row| row.child(div().text_sm().text_color(muted).child("None in the registry.")))
                        .child(
                            div()
                                .id("role-open-registry")
                                .text_xs()
                                .text_color(cx.theme().link)
                                .cursor_pointer()
                                .child("Open registry")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_role_registry(cx))),
                        ),
                )),
            );

        v_flex()
            .gap_3()
            .child(field("Title", muted, Input::new(&editor.title)))
            .child(field(
                "Description",
                muted,
                v_flex()
                    .gap_1()
                    .child(Input::new(&editor.description))
                    .child(div().text_xs().text_color(muted).child("What other agents see when they choose a role to spawn.")),
            ))
            .child(dropdowns)
            .child(field(
                "System prompt",
                muted,
                v_flex().gap_1().child(mode_group.flex_wrap().max_w_full().min_w_0().whitespace_nowrap()).child(Textarea::new(&editor.prompt).h(px(260.)).font_family(mono.clone())),
            ))
            .child(card)
    }

    fn render_matrix(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, warning, selected_bg) = (theme.border, theme.muted_foreground, theme.warning, theme.list_active);
        let roles = &self.roles.roles;
        let shown = self.roles.shown_name().filter(|_| self.roles.new_scope.is_none());
        // One row per role, one column per tool group; the columns share the width.
        let columns = matrix(roles);
        let min_width = matrix_min_width(columns.len());
        // The role column stays put; only the tool columns scroll sideways. Both halves use the same row height,
        // so header and rows line up.
        // A header is cut with an ellipsis when it does not fit; the tooltip has the whole name.
        let head = h_flex().h(px(MATRIX_ROW_HEIGHT)).items_center().children(columns.iter().enumerate().map(|(ix, column)| {
            let full = SharedString::from(column.label.clone());
            div()
                .id(("matrix-head", ix))
                .flex_1()
                .min_w(px(MATRIX_COLUMN_WIDTH))
                .px_0p5()
                .text_xs()
                .text_color(muted)
                .text_center()
                .truncate()
                .child(short_header(&column.label))
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        }));
        let row = |ix: usize| {
            let on = shown.as_deref() == Some(roles[ix].name.as_str());
            h_flex().h(px(MATRIX_ROW_HEIGHT)).items_center().border_t_1().border_color(border).rounded_sm().when(on, |row| row.bg(selected_bg))
        };
        let names = roles.iter().enumerate().map(|(ix, role)| {
            let on = shown.as_deref() == Some(role.name.as_str());
            row(ix).child(
                div()
                    .w(px(MATRIX_ROLE_WIDTH))
                    .flex_none()
                    .min_w_0()
                    .pr_1()
                    .text_sm()
                    .truncate()
                    .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(role.title.clone()),
            )
        });
        let body = roles.iter().enumerate().map(|(ix, _)| {
            row(ix).children(columns.iter().map(|column| {
                let cell = column.cells[ix];
                div().flex_1().min_w(px(MATRIX_COLUMN_WIDTH)).text_center().when(cell == Cell::Asks, |d| d.text_color(warning)).child(cell.mark())
            }))
        });
        v_flex()
            .gap_1()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Which role has which tool"))
            .child(div().w_full().text_xs().text_color(muted).child(MATRIX_LEGEND))
            .child(
                h_flex()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .py_2()
                    .child(
                        v_flex()
                            .flex_none()
                            .w(px(MATRIX_ROLE_WIDTH))
                            .pl_3()
                            .child(div().h(px(MATRIX_ROW_HEIGHT)))
                            .children(names),
                    )
                    .child(
                        div()
                            .id("roles-matrix")
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scroll()
                            .child(v_flex().w_full().min_w(px(min_width)).pr_3().child(head).children(body)),
                    ),
            )
    }
}

/// The file of a role as the confirm names it.
fn role_file(role: &RoleSummary) -> String {
    if role.path.is_empty() { format!("{}.md", role.name) } else { role.path.clone() }
}

/// Lets an absent input stand as an empty element.
trait OrEmpty {
    fn into_any_element_or_empty(self) -> AnyElement;
}

impl OrEmpty for Option<Input> {
    fn into_any_element_or_empty(self) -> AnyElement {
        match self {
            Some(input) => input.into_any_element(),
            None => div().into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::super::Screen;
    use super::{
        Cell, Decision, Fields, Leave, matrix_min_width, roles_is_stacked, list_model, short_header, MATRIX_LEGEND, NameProblem, RoleInput, RoleMcpServer, RoleOptions, RoleScope, RoleSummary, account_choices, build_input,
        builtin_note, can_save, chips_with_extras, decide_leave, default_model, discard_prompt, effort_choices, effort_from_value, effort_value, files_choices,
        input_from, is_dirty, lines, lines_text, list_heading, matrix, mcp_chips, model_choices, name_problem, new_input, new_path, remove_scope, remove_text,
        role_meta, roles_subtitle, save_target, source_label, sources_choices, sources_from_value, sources_value, toggled, toggled_mcp,
        toggled_optional,
    };

    fn role(name: &str, source: &str) -> RoleSummary {
        RoleSummary {
            name: name.into(),
            title: name.to_uppercase(),
            model: "claude-opus-5-5".into(),
            effort: Some("high".into()),
            account: "inherit".into(),
            source: source.into(),
            isolation: "shared".into(),
            prompt_mode: "append".into(),
            layers: vec![source.into()],
            ..RoleSummary::default()
        }
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_list_stacks_when_the_editor_would_get_less_than_520() {
        // window - sidebar and Master (520) - list (230) < 520 below 1270.
        assert!(roles_is_stacked(1000.));
        assert!(roles_is_stacked(1269.));
        assert!(!roles_is_stacked(1270.));
        assert!(!roles_is_stacked(1360.));
    }

    #[test]
    fn the_matrix_keeps_a_width_per_column() {
        assert_eq!(matrix_min_width(0), 0.);
        assert_eq!(matrix_min_width(10), 720.);
    }

    #[test]
    fn sources_read_in_words() {
        assert_eq!(source_label("builtin"), "Built-in");
        assert_eq!(source_label("global"), "Global");
        assert_eq!(source_label("project"), "This project");
    }

    #[test]
    fn a_row_names_model_effort_and_source() {
        assert_eq!(role_meta(&role("dev", "global")), ("opus-5-5".to_string(), " \u{b7} high \u{b7} Global".to_string()));
        assert_eq!(list_model("gpt-x"), "gpt-x");
        assert_eq!(list_model("claude-sonnet-5-5"), "sonnet-5-5");
        let mut plain = role("dev", "project");
        plain.effort = None;
        assert_eq!(role_meta(&plain).1, " \u{b7} default \u{b7} This project");
    }

    #[test]
    fn the_subtitle_counts_roles_and_files_with_errors() {
        assert_eq!(roles_subtitle(9, 0), "9 roles");
        assert_eq!(roles_subtitle(1, 0), "1 role");
        assert_eq!(roles_subtitle(9, 2), "9 roles \u{b7} 2 files with errors");
        assert_eq!(roles_subtitle(9, 1), "9 roles \u{b7} 1 file with errors");
        assert_eq!(list_heading(9), "Roles \u{b7} 9");
    }

    #[test]
    fn the_remove_confirm_says_what_remains() {
        let mut dev = role("developer", "project");
        dev.title = "Developer".into();
        dev.layers = strings(&["builtin", "project"]);
        assert_eq!(remove_text(&dev), "The built-in Developer role will be used again.");
        dev.layers = strings(&["builtin", "global", "project"]);
        assert_eq!(remove_text(&dev), "Your global Developer role will be used again.");
        dev.layers = strings(&["project"]);
        assert_eq!(remove_text(&dev), "The role will no longer exist.");
        let mut global = role("mine", "global");
        global.layers = strings(&["builtin", "global"]);
        assert_eq!(remove_text(&global), "The built-in MINE role will be used again.");
        assert_eq!(remove_scope("builtin"), None);
        assert_eq!(remove_scope("global"), Some(RoleScope::Global));
        assert_eq!(remove_scope("project"), Some(RoleScope::Project));
    }

    #[test]
    fn save_goes_to_the_scope_the_role_comes_from() {
        assert_eq!(save_target("project"), (RoleScope::Project, true));
        assert_eq!(save_target("global"), (RoleScope::Global, true));
        assert_eq!(save_target("builtin"), (RoleScope::Global, false));
        assert_eq!(builtin_note("developer"), "Built-in role. Saving writes your own copy to ~/.config/metal/roles/developer.md.");
    }

    #[test]
    fn names_follow_the_role_name_pattern() {
        assert_eq!(name_problem("", &[]), Some(NameProblem::Empty));
        assert_eq!(name_problem("code-reviewer2", &[]), None);
        assert_eq!(name_problem("Reviewer", &[]), Some(NameProblem::Chars));
        assert_eq!(name_problem("my role", &[]), Some(NameProblem::Chars));
        assert_eq!(name_problem("my_role", &[]), Some(NameProblem::Chars));
        assert_eq!(name_problem("2fast", &[]), Some(NameProblem::Start));
        assert_eq!(name_problem("-dash", &[]), Some(NameProblem::Start));
        assert_eq!(name_problem("tester", &["tester"]), Some(NameProblem::Taken));
        assert_eq!(NameProblem::Empty.message(), None);
        assert!(NameProblem::Taken.message().is_some());
    }

    #[test]
    fn a_new_role_starts_with_sonnet_and_the_read_tools() {
        let options = RoleOptions { models: strings(&["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5"]), ..RoleOptions::default() };
        let input = new_input(&options);
        assert_eq!(input.model, "claude-sonnet-5-5");
        assert_eq!((input.effort.as_deref(), input.account.as_str(), input.isolation.as_str()), (None, "inherit", "shared"));
        assert_eq!(input.tools, strings(&["Read", "Grep", "Glob"]));
        assert_eq!(input.metal_tools, strings(&["report_result"]));
        assert!(input.prompt.is_empty() && input.can_spawn.is_empty() && input.mcp_servers.is_empty());
        assert_eq!(default_model(&strings(&["a", "b"])), "a");
    }

    fn fields<'a>(base: &'a RoleInput, prompt: &'a str) -> Fields<'a> {
        Fields {
            title: &base.title,
            description: &base.description,
            allowed: "",
            prompt,
            model: &base.model,
            effort: "default",
            account: &base.account,
            files: &base.isolation,
            sources: "none",
        }
    }

    #[test]
    fn the_input_built_from_an_untouched_form_equals_the_loaded_one() {
        let mut summary = role("developer", "global");
        summary.allowed_tools = strings(&["Read", "Bash(git log *)"]);
        summary.setting_sources = strings(&["project"]);
        summary.effort = None;
        let base = input_from(&summary, "You build.");
        let allowed = lines_text(&base.allowed_tools);
        let f = Fields { allowed: &allowed, sources: sources_value(&base.setting_sources), ..fields(&base, "You build.") };
        assert_eq!(build_input(&base, &base, &f), base);
        assert!(!is_dirty(&build_input(&base, &base, &f), &base));
    }

    #[test]
    fn an_edited_form_builds_the_input_the_sidecar_writes() {
        let mut summary = role("developer", "builtin");
        summary.setting_sources = strings(&["user", "project"]);
        let base = input_from(&summary, "Old.");
        let mut draft = base.clone();
        draft.tools = toggled(&draft.tools, "Edit");
        draft.mcp_servers = toggled_mcp(&draft.mcp_servers, "github");
        draft.prompt_mode = "replace".into();
        let f = Fields {
            title: "Dev",
            description: "Builds things.",
            allowed: "Read\n  Bash(cargo test *)  \n\n",
            prompt: "New.",
            model: "claude-haiku-5-5",
            effort: "max",
            account: "work",
            files: "worktree",
            sources: "other",
        };
        let built = build_input(&draft, &base, &f);
        assert_eq!((built.title.as_str(), built.description.as_str(), built.prompt.as_str()), ("Dev", "Builds things.", "New."));
        assert_eq!((built.model.as_str(), built.effort.as_deref(), built.account.as_str(), built.isolation.as_str()), ("claude-haiku-5-5", Some("max"), "work", "worktree"));
        assert_eq!(built.allowed_tools, strings(&["Read", "Bash(cargo test *)"]));
        assert_eq!(built.tools, strings(&["Edit"]));
        assert_eq!(built.mcp_servers, vec![RoleMcpServer { name: "github".into(), optional: false }]);
        assert_eq!(built.prompt_mode, "replace");
        // "Other" keeps the combination the file had.
        assert_eq!(built.setting_sources, strings(&["user", "project"]));
        assert!(is_dirty(&built, &base));
        assert_eq!(sources_from_value("project", &base.setting_sources), strings(&["project"]));
        assert!(sources_from_value("none", &base.setting_sources).is_empty());
    }

    #[test]
    fn save_is_enabled_by_a_change_or_a_valid_name() {
        assert!(!can_save(false, false, "", &[]));
        assert!(can_save(false, true, "", &[]));
        assert!(!can_save(true, true, "", &[]));
        assert!(!can_save(true, true, "tester", &["tester"]));
        assert!(can_save(true, false, "reader", &["tester"]));
    }

    #[test]
    fn dropdown_values_are_stored_and_labelled_apart() {
        assert_eq!(effort_from_value("default"), None);
        assert_eq!(effort_from_value("xhigh"), Some("xhigh".to_string()));
        assert_eq!(effort_value(None), "default");
        assert_eq!(effort_choices().len(), 6);
        let accounts = account_choices(&strings(&["personal", "work"]), "inherit");
        assert_eq!((accounts[0].value.as_str(), accounts[0].label.as_str()), ("inherit", "Project default"));
        assert_eq!(accounts.len(), 3);
        assert_eq!(account_choices(&strings(&["work"]), "gone").last().map(|c| c.value.as_str()), Some("gone"));
        let models = model_choices(&strings(&["a"]), "old-model");
        assert_eq!(models.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(), ["a", "old-model"]);
        assert_eq!(files_choices().iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Shared checkout", "Own worktree", "No files"]);
        assert_eq!(sources_value(&[]), "none");
        assert_eq!(sources_value(&strings(&["project"])), "project");
        assert_eq!(sources_value(&strings(&["user", "project"])), "other");
        assert_eq!(sources_choices(&strings(&["user", "project"])).last().map(|c| c.label.as_str()), Some("user, project"));
        assert_eq!(sources_choices(&[]).len(), 2);
    }

    #[test]
    fn chips_toggle_and_extras_follow_the_offered_ones() {
        let list = strings(&["Read"]);
        assert_eq!(toggled(&list, "Edit"), strings(&["Read", "Edit"]));
        assert_eq!(toggled(&strings(&["Read", "Edit"]), "Read"), strings(&["Edit"]));
        assert_eq!(chips_with_extras(&strings(&["Read", "Edit"]), &strings(&["Edit", "Odd"])), strings(&["Read", "Edit", "Odd"]));
        let have = vec![RoleMcpServer { name: "gone".into(), optional: true }, RoleMcpServer { name: "github".into(), optional: false }];
        assert_eq!(mcp_chips(&strings(&["github", "linear"]), &have), vec![("github".to_string(), true), ("linear".to_string(), true), ("gone".to_string(), false)]);
        let flipped = toggled_optional(&have, "github");
        assert_eq!((flipped[0].optional, flipped[1].optional), (true, true));
        assert_eq!(toggled_mcp(&have, "gone").len(), 1);
    }

    #[test]
    fn leaving_asks_only_when_something_would_be_lost() {
        let select = Leave::Select("b".into());
        assert_eq!(decide_leave(&select, Some("a"), false, true), Decision::Ask);
        assert_eq!(decide_leave(&select, Some("a"), false, false), Decision::Now);
        assert_eq!(decide_leave(&Leave::Select("a".into()), Some("a"), false, true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::Select("a".into()), Some("a"), true, true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::NewRole, Some("a"), true, true), Decision::Nothing);
        assert_eq!(decide_leave(&Leave::Screen(Screen::Registry), Some("a"), false, true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, None, true, false), Decision::Now);
        assert_eq!(discard_prompt("developer"), "Discard your changes to developer?");
    }

    #[test]
    fn lines_drop_blanks_and_round_trip() {
        assert_eq!(lines(" a \n\nb(c *)\r\n"), strings(&["a", "b(c *)"]));
        assert_eq!(lines(&lines_text(&strings(&["Read", "Bash(git *)"]))), strings(&["Read", "Bash(git *)"]));
    }

    fn with_tools(name: &str, tools: &[&str], allowed: &[&str], metal: &[&str], mcp: &[(&str, bool)]) -> RoleSummary {
        RoleSummary {
            tools: strings(tools),
            allowed_tools: strings(allowed),
            metal_tools: strings(metal),
            mcp_servers: mcp.iter().map(|(n, o)| RoleMcpServer { name: n.to_string(), optional: *o }).collect(),
            ..role(name, "builtin")
        }
    }

    #[test]
    fn matrix_cells_say_approved_asks_some_or_blank() {
        let roles = vec![
            with_tools("a", &["Read", "Grep", "Glob", "Bash"], &["Read", "Grep", "Glob", "Bash(git log *)"], &["spawn_agent", "ask_user"], &[("github", false)]),
            with_tools("b", &["Read", "Edit", "Bash"], &["Read", "Bash"], &["memory_write"], &[]),
            with_tools("c", &[], &[], &[], &[("chrome", true)]),
            with_tools("d", &["WebSearch", "WebFetch", "Edit", "Write"], &["WebSearch(*)", "WebFetch", "Edit", "Write"], &[], &[]),
        ];
        let rows = matrix(&roles);
        let by = |label: &str| rows.iter().find(|r| r.label == label).unwrap_or_else(|| panic!("no row {label}")).cells.clone();
        use Cell::{Approved, Asks, Blank, Some as Part};
        // Read, Grep, Glob: role b has Read only, and it is pre-approved.
        assert_eq!(by("Read, Grep, Glob"), [Approved, Approved, Blank, Blank]);
        // Edit, Write: b has Edit without a pre-approval; d has both.
        assert_eq!(by("Edit, Write"), [Blank, Asks, Blank, Approved]);
        // Bash: patterns only, the name itself, none.
        assert_eq!(by("Bash"), [Part, Approved, Blank, Blank]);
        // A pattern of a non-Bash tool counts as pre-approved.
        assert_eq!(by("WebSearch, WebFetch"), [Blank, Blank, Blank, Approved]);
        assert_eq!(by("github (MCP)"), [Approved, Blank, Blank, Blank]);
        assert_eq!(by("chrome (MCP)"), [Blank, Blank, Approved, Blank]);
        assert_eq!(by("spawn_agent"), [Approved, Blank, Blank, Blank]);
        assert_eq!(by("ask_user"), [Approved, Blank, Blank, Blank]);
        assert_eq!(by("memory_write"), [Blank, Approved, Blank, Blank]);
        assert_eq!(rows.len(), 4 + 2 + 3);
    }

    #[test]
    fn an_unapproved_tool_of_a_group_makes_the_cell_ask() {
        let r = with_tools("a", &["Read", "Grep"], &["Read"], &[], &[]);
        assert_eq!(matrix(&[r])[0].cells, [Cell::Asks]);
    }

    #[test]
    fn matrix_marks_and_headings() {
        assert_eq!((Cell::Approved.mark(), Cell::Asks.mark(), Cell::Some.mark(), Cell::Blank.mark()), ("\u{25cf}", "\u{25cb}", "\u{25d0}", ""));
        assert!(MATRIX_LEGEND.contains("\u{25d0} some commands pre-approved"));
        assert_eq!(short_header("Read, Grep, Glob"), "Read");
        assert_eq!(short_header("Edit, Write"), "Edit");
        assert_eq!(short_header("Bash"), "Bash");
        assert_eq!(short_header("WebSearch, WebFetch"), "Web");
        assert_eq!(short_header("github (MCP)"), "github");
        assert_eq!((short_header("spawn_agent"), short_header("ask_user"), short_header("memory_write")), ("spawn".to_string(), "ask_user".to_string(), "memory".to_string()));
    }

    #[test]
    fn the_new_role_file_is_previewed_in_its_scope() {
        assert_eq!(new_path("", RoleScope::Global), "~/.config/metal/roles/<name>.md");
        assert_eq!(new_path("reader", RoleScope::Project), ".metal/roles/reader.md");
    }
}
