//! The Roles screen: the catalogue of roles, an editor for one role and the matrix of which role
//! has which tool. The pure parts come first and are unit tested.

use std::collections::HashMap;

use super::*;
use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, IconBtn, Notice, NoticeKind, SaveScope, TagKind, confirmation, empty_state, mono_font, scope_switch, seg_group, seg_item, tag};
use crate::ui::icons::{DEFAULT_ROLE_ICON, ROLE_ICONS, icon, static_icon_name};
use crate::ui::theme::tokens;
use crate::ui::{
    AreaScreen, CheckState, Checkbox, Column, DataTable, HeaderSpec, HeaderTab, MenuEntry, MenuOption, Select, TextArea, TextField, declare_header, disk_changed_strip,
    is_narrow, modal,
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

/// The family of a model id: "claude-sonnet-5-5" is "sonnet". An id that does not start with a
/// name keeps its whole text.
pub fn model_family(model: &str) -> String {
    let id = model.strip_prefix("claude-").unwrap_or(model);
    let parts: Vec<&str> = id.split('-').take_while(|p| !p.chars().all(|c| c.is_ascii_digit())).collect();
    if parts.is_empty() { id.to_string() } else { parts.join("-") }
}

/// The right-hand text of a list row: "sonnet \u{b7} high".
pub fn model_effort(role: &RoleSummary) -> String {
    format!("{} \u{b7} {}", model_family(&role.model), effort_label(role.effort.as_deref()))
}

/// The layer under the one a role is read from, when a file of that name exists there.
fn below_layer(role: &RoleSummary) -> Option<&str> {
    role.layers.iter().position(|l| *l == role.source).and_then(|ix| ix.checked_sub(1)).map(|ix| role.layers[ix].as_str())
}

/// The small line under a row of the list: what the role does to the layers below it.
pub fn role_sub_label(role: &RoleSummary) -> Option<&'static str> {
    match (role.source.as_str(), below_layer(role)) {
        ("project", Some("global")) => Some("overrides global"),
        ("project" | "global", Some("builtin")) => Some("overrides built-in"),
        ("global", _) => Some("your role"),
        _ => None,
    }
}

/// The groups of the list: indexes into `roles` under "This project", "Global" and "Built-in", in that
/// order; a group without roles is left out and an unknown source follows as "Other".
pub fn role_groups(roles: &[RoleSummary]) -> Vec<(&'static str, Vec<usize>)> {
    let known = ["project", "global", "builtin"];
    let mut groups: Vec<(&'static str, Vec<usize>)> = known
        .iter()
        .map(|source| (source_label(source), roles.iter().enumerate().filter(|(_, r)| r.source == *source).map(|(ix, _)| ix).collect::<Vec<_>>()))
        .collect();
    groups.push(("Other", roles.iter().enumerate().filter(|(_, r)| !known.contains(&r.source.as_str())).map(|(ix, _)| ix).collect()));
    groups.retain(|(_, ix)| !ix.is_empty());
    groups
}

/// The text beside the title in the editor header: what the role overrides and where its file is.
pub fn role_origin(role: &RoleSummary) -> String {
    let overrides = match (role.source.as_str(), below_layer(role)) {
        ("project", Some("global")) => Some(format!("overrides the global {}", role.title)),
        ("project" | "global", Some("builtin")) => Some(format!("overrides the built-in {}", role.title)),
        _ => None,
    };
    let path = (!role.path.is_empty()).then(|| role.path.clone());
    overrides.into_iter().chain(path).collect::<Vec<_>>().join(" \u{b7} ")
}

/// The label of the destructive button: "Remove override\u{2026}" when a lower layer takes over, else "Remove\u{2026}".
pub fn remove_label(role: &RoleSummary) -> &'static str {
    if below_layer(role).is_some() { "Remove override\u{2026}" } else { "Remove\u{2026}" }
}

/// The icon of the model radio.
pub fn model_icon(family: &str) -> Option<&'static str> {
    match family {
        "fable" => Some("scroll"),
        "opus" => Some("mountain"),
        "sonnet" => Some("feather"),
        "haiku" => Some("zap"),
        _ => None,
    }
}

/// The icon of the effort radio.
pub fn effort_icon(effort: &str) -> &'static str {
    match effort {
        "low" => "signal-low",
        "medium" => "signal-medium",
        "high" => "signal-high",
        "xhigh" => "signal",
        "max" => "flame",
        _ => "circle-dot",
    }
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

/// What the confirm of a remove says is used instead.
pub fn remove_text(role: &RoleSummary) -> String {
    match below_layer(role) {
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

/// The accounts of the Account radio: "Project default (personal)" first, then every account, and the
/// role's own value when no account has that name.
pub fn account_choices(accounts: &[String], current: &str, default: Option<&str>) -> Vec<Choice> {
    let first = match default {
        Some(name) => format!("Project default ({name})"),
        None => "Project default".to_string(),
    };
    let mut list = vec![choice("inherit", &first)];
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
    let mut list = vec![choice("none", "None"), choice("project", "The project\u{2019}s .claude/settings.json")];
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
        icon: None,
        effort: None,
        tiers: Default::default(),
        integration: Default::default(),
        account: "inherit".into(),
        tools: vec!["Read".into(), "Grep".into(), "Glob".into()],
        allowed_tools: Vec::new(),
        metal_tools: vec!["report_result".into()],
        mcp_servers: Vec::new(),
        setting_sources: Vec::new(),
        can_spawn: Vec::new(),
        waits_for_design: false,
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
        icon: role.icon.clone(),
        effort: role.effort.clone(),
        tiers: role.tiers.clone(),
        integration: role.integration,
        account: if role.account.is_empty() { "inherit".into() } else { role.account.clone() },
        tools: role.tools.clone(),
        allowed_tools: role.allowed_tools.clone(),
        metal_tools: role.metal_tools.clone(),
        mcp_servers: role.mcp_servers.clone(),
        setting_sources: role.setting_sources.clone(),
        can_spawn: role.can_spawn.clone(),
        waits_for_design: role.waits_for_design,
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
    Screen(Route),
    /// Cancel of an edited role: the form goes back to the file.
    Revert,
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
        Leave::Revert if !unsaved => Decision::Nothing,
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
    /// The words of the legend, and the tooltip of a cell.
    pub fn title(self) -> &'static str {
        match self {
            Self::Blank => "Not available",
            Self::Asks => "Asks first",
            Self::Some => "Partly pre-approved",
            Self::Approved => "Allowed without asking",
        }
    }
}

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

/// The columns of the matrix, one row each (label and one cell per role in the order of `roles`).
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

/// The heading of a matrix column, in the words of the design.
pub fn heading(label: &str) -> String {
    match label {
        "Read, Grep, Glob" => "Read files".to_string(),
        "Edit, Write" => "Edit files".to_string(),
        "Bash" => "Shell".to_string(),
        "WebSearch, WebFetch" => "Web".to_string(),
        "spawn_agent" => "Start agents".to_string(),
        "ask_user" => "Ask user".to_string(),
        "memory_write" => "Write notes".to_string(),
        other => other.strip_suffix(" (MCP)").unwrap_or(other).to_string(),
    }
}

/// The roles a matrix shows: all of them, or those of this project.
pub fn matrix_rows(roles: &[RoleSummary], project_only: bool) -> Vec<usize> {
    roles.iter().enumerate().filter(|(_, r)| !project_only || r.source == "project").map(|(ix, _)| ix).collect()
}

/// The source column of the matrix.
pub fn matrix_source(source: &str) -> &'static str {
    match source {
        "builtin" => "built-in",
        "global" => "global",
        "project" => "this project",
        _ => "other",
    }
}

// ---- the sections ---------------------------------------------------------------

/// A section of the editor; the narrow editor lists them in an index at its left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Files,
    Prompt,
    Tools,
    Allowed,
    Orchestration,
    Servers,
}

impl Section {
    pub const ALL: [Section; 7] =
        [Section::General, Section::Files, Section::Prompt, Section::Tools, Section::Allowed, Section::Orchestration, Section::Servers];

    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Files => "Files and settings",
            Section::Prompt => "System prompt",
            Section::Tools => "Tools",
            Section::Allowed => "Runs without asking",
            Section::Orchestration => "Orchestration",
            Section::Servers => "Tool servers",
        }
    }
}

/// The section the index marks: the last one whose top has reached the top of the visible area
/// (`tops` is the distance of each section from it; none while nothing was laid out). At the end of
/// the scroll the last sections cannot reach the top, so the one the user picked counts when it is
/// in view.
pub fn active_section(tops: &[Option<f32>], at_bottom: bool, clicked: usize, view_height: f32) -> usize {
    if tops.iter().all(Option::is_none) {
        return clicked;
    }
    let reached = tops.iter().enumerate().filter(|(_, t)| t.is_some_and(|t| t <= 16.)).map(|(ix, _)| ix).next_back().unwrap_or(0);
    let in_view = tops.get(clicked).copied().flatten().is_some_and(|t| (0.0..view_height).contains(&t));
    if at_bottom && in_view && clicked > reached { clicked } else { reached }
}

/// The orchestration tools the editor names in words, in the order of the design.
pub const ORCHESTRATION: [(&str, &str); 7] = [
    ("spawn_agent", "Start agents"),
    ("ask_user", "Ask the user"),
    ("memory_write", "Write notes"),
    ("memory_read", "Read notes"),
    ("memory_delete", "Delete notes"),
    ("ask_agent", "Ask other agents"),
    ("artifact_put", "Hand over artifacts"),
];

/// The orchestration tools that have no checkbox of their own: the offered ones, then those the role
/// has that are not offered.
pub fn other_metal_tools(offered: &[String], have: &[String]) -> Vec<String> {
    chips_with_extras(offered, have).into_iter().filter(|t| !ORCHESTRATION.iter().any(|(name, _)| name == t)).collect()
}

/// The line under "May start" when the role cannot start agents.
pub fn may_start_note(spawn_on: bool, any: bool) -> Option<&'static str> {
    match (spawn_on, any) {
        (false, false) => Some("Nothing \u{2014} Start agents is off for this role."),
        (true, false) => Some("Nothing yet \u{2014} pick the roles it may start."),
        _ => None,
    }
}

/// The title and the text of the confirmation of Remove: what is deleted and what is used instead.
pub fn remove_dialog(role: &RoleSummary) -> (String, String) {
    let file = if role.path.is_empty() { format!("{}.md", role.name) } else { role.path.clone() };
    let title = if below_layer(role).is_some() { format!("Remove the {} override?", role.title) } else { format!("Remove {}?", role.title) };
    (title, format!("{file} will be deleted, with everything in it. {}", remove_text(role)))
}

/// The text under the prompt "Discard your changes to \u{2026}?".
pub fn discard_body(creating: bool) -> &'static str {
    if creating {
        "The new role is not saved yet. Discarding drops it and everything you typed."
    } else {
        "The changes are not saved yet. Discarding goes back to what the file holds."
    }
}

/// The subtitle of the Roles screen.
pub fn roles_subtitle(matrix: bool) -> &'static str {
    if matrix {
        "Who can do what. Click a role to change it in its editor"
    } else {
        "A project role overrides a global one of the same name; a global one overrides a built-in"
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

/// The two views of the screen, the tabs of its header.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RolesTab {
    #[default]
    Roles,
    Matrix,
}

/// A value the radios and the select of the editor set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    Model,
    Effort,
    Account,
    Files,
    Sources,
}

struct Editor {
    /// The role being edited; the name box of a new role holds it until the first save.
    name: String,
    is_new: bool,
    /// The form as it was loaded; the editor has unsaved changes when the form differs.
    base: RoleInput,
    /// The chips, the patterns and the prompt mode; the other values live in the boxes and the picks.
    draft: RoleInput,
    /// The version of the file the editor loaded, sent as `baseUpdatedAt`.
    base_updated_at: Option<String>,
    /// Set when the sidecar refused the save because the file changed.
    conflict: Option<String>,
    name_box: Option<Entity<InputState>>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    prompt: Entity<TextareaState>,
    /// The box under "Runs without asking" where a pattern is typed.
    pattern: Entity<InputState>,
    model: String,
    effort: String,
    account: String,
    files: String,
    sources: String,
    _subs: Vec<Subscription>,
}

impl Editor {
    /// The form as the boxes, the picks and the chips hold it now.
    fn current(&self, cx: &App) -> RoleInput {
        let (title, description, prompt) = (self.title.read(cx).value(), self.description.read(cx).value(), self.prompt.read(cx).value());
        let allowed = lines_text(&self.draft.allowed_tools);
        let fields = Fields {
            title: title.as_ref(),
            description: description.as_ref(),
            allowed: &allowed,
            prompt: prompt.as_ref(),
            model: &self.model,
            effort: &self.effort,
            account: &self.account,
            files: &self.files,
            sources: &self.sources,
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
    /// The role that was just saved: the running agents that use it can be restarted to apply it.
    restart_offer: Option<String>,
    leave: Option<Leave>,
    confirm_remove: bool,
    /// The last error of a request, shown above the screen.
    error: Option<String>,
    pending: HashMap<u64, Call>,
    /// The tab of the header.
    tab: RolesTab,
    /// The matrix lists the roles of this project only.
    matrix_project_only: bool,
    /// The section the user picked last in the narrow index.
    section: usize,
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
            restart_offer: None,
            leave: None,
            confirm_remove: false,
            error: None,
            pending: HashMap::new(),
            tab: RolesTab::Roles,
            matrix_project_only: false,
            section: 0,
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

// ---- small pieces shared with the other screens of this group ---------------------

/// A label (11.5 pt, medium, muted) above a control, as the editors of the design have them.
pub(super) fn labeled(label: impl Into<SharedString>, content: impl IntoElement, cx: &App) -> Div {
    let t = tokens(cx);
    v_flex().gap(px(4.)).min_w_0().child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child(label.into())).child(content)
}

/// One option of a radio group (24 high, or 22 for a small one; icon optional). The caller puts
/// the options in a [`seg_group`] and adds `on_click`.
pub(super) fn radio_item(id: impl Into<ElementId>, label: impl Into<SharedString>, icon_name: Option<&'static str>, active: bool, small: bool, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    let color = if active { t.tx } else { t.mu };
    let (hover, selected) = (t.s2, t.s3);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .h(px(if small { 22. } else { 24. }))
        .px(px(if small { 11. } else { 10. }))
        .rounded(px(6.))
        .text_size(px(12.))
        .whitespace_nowrap()
        .text_color(color)
        .cursor_pointer()
        .when(active, move |d| d.bg(selected).font_weight(FontWeight::SEMIBOLD))
        .when(!active, move |d| d.hover(move |s| s.bg(hover)))
        .when_some(icon_name, |d, name| d.child(icon(name, 13., color)))
        .child(label.into())
}

/// A chip with a cross: a pattern, an argument, a name that can be taken away.
pub(super) fn removable_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    mono: bool,
    on_remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let t = tokens(cx);
    let id: ElementId = id.into();
    let hover = t.s3;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .h(px(22.))
        .pl(px(8.))
        .pr(px(4.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.line2)
        .bg(t.s2)
        .text_size(px(11.))
        .text_color(t.tx)
        .when(mono, |d| d.font_family(mono_font(cx)))
        .child(label.into())
        .child(
            div()
                .id((id, "remove"))
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(icon("x", 11., t.mu))
                .on_click(on_remove),
        )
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
        roles_subtitle(self.roles.tab == RolesTab::Matrix).to_string()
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
        if self.route != Route::Roles {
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
        let name_box = is_new.then(|| cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes")));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("What the role is called"));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5).placeholder("When another agent should choose this role"));
        let prompt = cx.new(|cx| TextareaState::new(window, cx).placeholder("What the agent should do and how"));
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("Add a pattern, e.g. Bash(cargo nextest *)"));
        title.update(cx, |input, cx| input.set_value(base.title.clone(), window, cx));
        description.update(cx, |input, cx| input.set_value(base.description.clone(), window, cx));
        prompt.update(cx, |input, cx| input.set_value(base.prompt.clone(), window, cx));
        let mut subs = vec![text_input_sub(&title, cx), textarea_sub(&description, cx), textarea_sub(&prompt, cx), text_input_sub(&pattern, cx)];
        subs.push(cx.subscribe_in(&pattern, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.add_role_pattern(window, cx);
            }
        }));
        if let Some(name_box) = name_box.as_ref() {
            subs.push(text_input_sub(name_box, cx));
        }
        Editor {
            name,
            is_new,
            model: base.model.clone(),
            effort: effort_value(base.effort.as_deref()),
            account: base.account.clone(),
            files: base.isolation.clone(),
            sources: sources_value(&base.setting_sources).to_string(),
            draft: base.clone(),
            base,
            base_updated_at: updated_at,
            conflict: None,
            name_box,
            title,
            description,
            prompt,
            pattern,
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
    pub(super) fn roles_may_leave_for(&mut self, screen: Route, cx: &App) -> bool {
        if self.route != Route::Roles || screen == Route::Roles || !self.roles_unsaved(cx) {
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
            // The editor is gone; the next frame reads the file again.
            Leave::Revert => {}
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

    /// The role catalogue, for the palette.
    pub(super) fn role_list(&self) -> &[RoleSummary] {
        &self.roles.roles
    }

    pub(super) fn select_role(&mut self, name: String, cx: &mut Context<Self>) {
        self.roles_request_leave(Leave::Select(name), cx);
    }

    fn set_roles_tab(&mut self, tab: RolesTab, cx: &mut Context<Self>) {
        self.roles.tab = tab;
        cx.notify();
    }

    fn set_matrix_project_only(&mut self, only: bool, cx: &mut Context<Self>) {
        self.roles.matrix_project_only = only;
        cx.notify();
    }

    /// A row of the matrix was pressed: the role opens in its editor.
    fn open_role_from_matrix(&mut self, name: String, cx: &mut Context<Self>) {
        self.roles.tab = RolesTab::Roles;
        self.select_role(name, cx);
    }

    fn open_role_registry(&mut self, cx: &mut Context<Self>) {
        self.open_screen(Route::Servers, cx);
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

    fn set_pick(&mut self, pick: Pick, value: String, cx: &mut Context<Self>) {
        if let Some(editor) = self.roles.editor.as_mut() {
            match pick {
                Pick::Model => editor.model = value,
                Pick::Effort => editor.effort = value,
                Pick::Account => editor.account = value,
                Pick::Files => editor.files = value,
                Pick::Sources => editor.sources = value,
            }
        }
        cx.notify();
    }

    fn toggle_role_tool(&mut self, tool: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.tools = toggled(&d.tools, &tool), cx);
    }

    fn toggle_role_metal_tool(&mut self, tool: String, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.metal_tools = toggled(&d.metal_tools, &tool), cx);
    }

    fn toggle_role_waits_for_design(&mut self, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.waits_for_design = !d.waits_for_design, cx);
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

    /// Takes the typed pattern into the list of patterns that run without asking.
    fn add_role_pattern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.roles.editor.as_mut() else { return };
        let pattern = editor.pattern.read(cx).value().trim().to_string();
        if pattern.is_empty() {
            return;
        }
        if !editor.draft.allowed_tools.contains(&pattern) {
            editor.draft.allowed_tools.push(pattern);
        }
        editor.pattern.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn remove_role_pattern(&mut self, pattern: &str, cx: &mut Context<Self>) {
        self.edit_draft(|d| d.allowed_tools.retain(|p| p != pattern), cx);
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

    pub(super) fn save_role(&mut self, cx: &mut Context<Self>) {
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

    /// "Overwrite with mine": writes again, based on the version the other writer left.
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

    pub(super) fn reload_roles(&mut self, cx: &mut Context<Self>) {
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
                    self.roles.restart_offer = Some(name);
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

    // ---- commands ------------------------------------------------------------------

    /// Whether "Save" is enabled: an editor is open with something to save.
    pub(super) fn roles_save_enabled(&self, cx: &App) -> bool {
        let editor = self.roles.editor.as_ref();
        let name = editor.map(|e| e.typed_name(cx)).unwrap_or_default();
        editor.is_some() && !self.roles.saving && can_save(self.roles.new_scope.is_some(), self.roles_unsaved(cx), &name, &self.roles.taken())
    }

    /// ⌘S on the Roles screen.
    pub(super) fn roles_save_command(&mut self, cx: &mut Context<Self>) {
        if self.roles_save_enabled(cx) {
            self.save_role(cx);
        }
    }

    /// ⌘N on the Roles screen.
    pub(super) fn roles_new_command(&mut self, cx: &mut Context<Self>) {
        self.roles_request_leave(Leave::NewRole, cx);
    }

    // ---- rendering: the screen -----------------------------------------------------

    /// What the header of the Roles screen holds: the two tabs, the matrix filter, Reload and New role
    /// (icons only when narrow, where Save moves up from the editor).
    fn declare_roles_header(&self, narrow: bool, cx: &mut Context<Self>) {
        let tab = self.roles.tab;
        let mut spec = HeaderSpec::new()
            .tab(
                HeaderTab::new("roles-tab-roles", "Roles", tab == RolesTab::Roles)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_roles_tab(RolesTab::Roles, cx))),
            )
            .tab(
                HeaderTab::new("roles-tab-matrix", if narrow { "Matrix" } else { "Permission matrix" }, tab == RolesTab::Matrix)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_roles_tab(RolesTab::Matrix, cx))),
            );
        if tab == RolesTab::Matrix {
            let only = self.roles.matrix_project_only;
            let project = {
                let item = seg_item("matrix-project", "This project".into(), only, !self.has_project, cx);
                if self.has_project {
                    item.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_matrix_project_only(true, cx))).into_any_element()
                } else {
                    item.into_any_element()
                }
            };
            let all = seg_item("matrix-all", "All roles".into(), !only, false, cx)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_matrix_project_only(false, cx)))
                .into_any_element();
            spec = spec.action(seg_group(vec![all, project], cx));
        }
        if narrow {
            spec = spec
                .action(IconBtn::new("roles-reload", "refresh-cw", "Reload (\u{2318}R)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload_roles(cx))))
                .action(IconBtn::new("roles-new", "plus", "New role (\u{2318}N)").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::NewRole, cx))));
            if self.roles.editor.is_some() {
                spec = spec.action(
                    Btn::new("roles-save", "Save")
                        .kind(BtnKind::Primary)
                        .key("\u{2318}S")
                        .disabled(!self.roles_save_enabled(cx))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_role(cx))),
                );
            }
        } else {
            spec = spec
                .action(
                    Btn::new("roles-reload", "Reload")
                        .kind(BtnKind::Ghost)
                        .icon("refresh-cw")
                        .key("\u{2318}R")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reload_roles(cx))),
                )
                .action(
                    Btn::new("roles-new", "New role\u{2026}")
                        .icon("plus")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::NewRole, cx))),
                );
        }
        declare_header(cx, spec);
    }

    pub(super) fn render_roles(&self, window_width: f32, _window_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let narrow = is_narrow(self.shell.window_width);
        self.declare_roles_header(narrow, cx);
        let centre_w = window_width - memory::SIDE_PANES;
        let body = match self.roles.tab {
            RolesTab::Roles => self.render_roles_tab(narrow, centre_w, cx),
            RolesTab::Matrix => self.render_matrix_tab(cx),
        };
        let notices = self.render_roles_notices(cx);
        let dialog = self.render_roles_dialog(cx);
        v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .w_full()
            .children(notices)
            .child(div().flex().flex_1().min_h_0().w_full().child(body))
            .children(dialog)
            .into_any_element()
    }

    /// The request error and the "changed on disk" strip, above the screen.
    fn render_roles_notices(&self, cx: &mut Context<Self>) -> Option<Div> {
        let mut items: Vec<AnyElement> = Vec::new();
        if let Some(error) = self.roles.error.clone() {
            items.push(
                Notice::new("roles-error", NoticeKind::Error, error)
                    .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.roles.error = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if self.roles.editor.as_ref().is_some_and(|e| e.conflict.is_some()) {
            let file = self.roles.shown().map(role_file).unwrap_or_default();
            items.push(
                disk_changed_strip(
                    "role-disk",
                    file,
                    None,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_role(cx)),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.load_role_file(cx)),
                    None,
                )
                .into_any_element(),
            );
        }
        if let Some(role) = self.roles.restart_offer.clone() {
            let count = super::background::agents_using_role(&self.agents, &role).len();
            if count > 0 {
                let role_for_click = role.clone();
                items.push(
                    Notice::new("roles-restart", NoticeKind::Info, super::background::role_users_text(count))
                        .action(Btn::new("roles-restart-them", if count == 1 { "Restart it" } else { "Restart them" }).size(BtnSize::Small).icon("refresh-cw").on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_restart_role_users(&role_for_click, cx)),
                        ))
                        .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.roles.restart_offer = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        (!items.is_empty()).then(|| v_flex().flex_none().gap(px(6.)).px(px(14.)).pt(px(10.)).children(items))
    }

    /// Takes the "restart them" notice away once the restart was confirmed.
    pub(super) fn clear_restart_offer(&mut self) {
        self.roles.restart_offer = None;
    }

    /// The confirmations over the screen: Remove and leaving with unsaved changes.
    fn render_roles_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let creating = self.roles.new_scope.is_some();
        if let Some(role) = self.roles.shown().filter(|_| self.roles.confirm_remove && !creating) {
            let (title, body) = remove_dialog(role);
            let dialog = confirmation(
                ConfirmTone::Destructive,
                title,
                body,
                vec![
                    Btn::new("role-remove-no", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_role(cx))).into_any_element(),
                    Btn::new("role-remove-yes", "Remove")
                        .kind(BtnKind::ConfirmDestructive)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.remove_role(cx)))
                        .into_any_element(),
                ],
                cx,
            );
            return Some(modal("roles-remove-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_remove_role(cx)), cx).into_any_element());
        }
        if self.roles.leave.is_some() {
            let name = if creating { "the new role".to_string() } else { self.roles.shown().map(|r| r.title.clone()).unwrap_or_default() };
            let dialog = confirmation(
                ConfirmTone::Unsaved,
                discard_prompt(&name),
                discard_body(creating),
                vec![
                    Btn::new("role-keep-editing", "Keep editing").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_keep_editing(cx))).into_any_element(),
                    Btn::new("role-discard", "Discard changes")
                        .kind(BtnKind::ConfirmDestructive)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_discard(cx)))
                        .into_any_element(),
                ],
                cx,
            );
            return Some(modal("roles-leave-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.roles_keep_editing(cx)), cx).into_any_element());
        }
        None
    }

    fn render_roles_tab(&self, narrow: bool, centre_w: f32, cx: &mut Context<Self>) -> AnyElement {
        if self.roles.roles.is_empty() && self.roles.errors.is_empty() && self.roles.new_scope.is_none() {
            let action = Btn::new("roles-empty-new", "New role\u{2026}")
                .kind(BtnKind::Primary)
                .icon("plus")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::NewRole, cx)))
                .into_any_element();
            return div()
                .flex()
                .flex_1()
                .items_start()
                .justify_center()
                .p(px(40.))
                .child(empty_state(
                    "users",
                    "No roles loaded",
                    "A role is the job description an agent starts from. The built-in ones appear when the sidecar is running, your own from ~/.config/metal/roles and from .metal/roles in this project.",
                    Some(action),
                    cx,
                ))
                .into_any_element();
        }
        if narrow {
            return self.render_roles_narrow(cx);
        }
        // The editor has two columns when the pane beside the 260 pt list is wide enough for both.
        let two_columns = centre_w - 262. >= 820.;
        AreaScreen::new("roles").scrolls(&self.scrolls, "roles").pane_scroll(&self.scrolls, "detail", format!("roles/detail/{}", self.roles.shown_name().unwrap_or_default())).narrow(false).list(260., self.render_roles_list(cx)).detail(self.render_role_detail(two_columns, cx)).into_any_element()
    }

    // ---- rendering: the list -------------------------------------------------------

    fn render_roles_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let shown = self.roles.shown_name().filter(|_| self.roles.new_scope.is_none());
        let mut column = v_flex().p(px(8.)).gap(px(1.));
        for (group, indexes) in role_groups(&self.roles.roles) {
            column = column.child(div().px(px(8.)).pt(px(8.)).pb(px(3.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(t.fa).child(group));
            for ix in indexes {
                let role = &self.roles.roles[ix];
                let selected = shown.as_deref() == Some(role.name.as_str());
                let name = role.name.clone();
                let (hover, sel) = (t.s2, t.sel);
                column = column.child(
                    v_flex()
                        .child(
                            h_flex()
                                .id(("role-row", ix))
                                .items_center()
                                .gap(px(8.))
                                .h(px(30.))
                                .px(px(8.))
                                .rounded(px(7.))
                                .text_size(px(12.5))
                                .text_color(t.tx)
                                .cursor_pointer()
                                .when(selected, move |d| d.bg(sel).font_weight(FontWeight::SEMIBOLD))
                                .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
                                .child(icon(static_icon_name(role.icon.as_deref().unwrap_or("")).unwrap_or(DEFAULT_ROLE_ICON), 14., t.mu))
                                .child(div().min_w_0().truncate().child(role.title.clone()))
                                .child(div().flex_1())
                                .child(div().flex_none().text_size(px(10.5)).font_weight(FontWeight::NORMAL).text_color(t.mu).child(model_effort(role)))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_role(name.clone(), cx))),
                        )
                        .children(role_sub_label(role).map(|text| div().px(px(8.)).pb(px(2.)).text_size(px(10.5)).text_color(t.fa).child(text))),
                );
            }
        }
        for error in &self.roles.errors {
            column = column.child(
                v_flex()
                    .mt(px(8.))
                    .gap(px(3.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.red_line)
                    .bg(t.red_tint)
                    .text_size(px(11.5))
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .items_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.red)
                            .child(icon("triangle-alert", 13., t.red))
                            .child(div().min_w_0().child(format!("{} didn\u{2019}t load", error.path))),
                    )
                    .child(div().text_color(t.tx2).child(error.error.clone())),
            );
        }
        column.into_any_element()
    }

    // ---- rendering: the editor -----------------------------------------------------

    /// The header of the editor: the role, where it comes from, "Unsaved", and the buttons; for a new role
    /// the name and the place to save it in.
    fn render_editor_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let creating = self.roles.new_scope.is_some();
        let editor = self.roles.editor.as_ref();
        let dirty = self.roles_unsaved(cx);
        let save = Btn::new("role-save", "Save")
            .kind(BtnKind::Primary)
            .key("\u{2318}S")
            .disabled(!self.roles_save_enabled(cx))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_role(cx)));
        let row = h_flex().flex_wrap().items_center().gap(px(8.)).px(px(18.)).py(px(12.)).border_b_1().border_color(t.line);
        if creating {
            let name = editor.map(|e| e.typed_name(cx)).unwrap_or_default();
            let scope = self.roles.new_scope.unwrap_or(RoleScope::Global);
            let problem = name_problem(&name, &self.roles.taken());
            let message = problem.and_then(NameProblem::message);
            let view = cx.entity();
            let name_field = editor.and_then(|e| e.name_box.as_ref()).map(|b| {
                let field = TextField::new(b).width(200.);
                match message {
                    Some(text) => field.error(text),
                    None => field,
                }
            });
            return row
                .items_start()
                .child(div().h(px(30.)).flex().items_center().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("New role"))
                .children(name_field)
                .child(div().h(px(30.)).flex().items_center().child(scope_switch(
                    "role-new-scope",
                    if scope == RoleScope::Global { SaveScope::Global } else { SaveScope::Project },
                    self.has_project,
                    move |scope, _, cx| {
                        let scope = if scope == SaveScope::Global { RoleScope::Global } else { RoleScope::Project };
                        view.update(cx, |this, cx| this.set_new_scope(scope, cx));
                    },
                    cx,
                )))
                .when(problem.is_none(), |r| {
                    r.child(div().h(px(30.)).flex().items_center().font_family(mono_font(cx)).text_size(px(11.)).text_color(t.mu).child(new_path(&name, scope)))
                })
                .child(div().flex_1())
                .child(div().h(px(30.)).flex().items_center().gap(px(8.)).child(Btn::new("role-new-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.roles_request_leave(Leave::Close, cx)
                }))).child(save))
                .into_any_element();
        }
        let Some(role) = self.roles.shown() else { return div().into_any_element() };
        let (source_icon, removable) = (
            match role.source.as_str() {
                "project" => "folder-open",
                "global" => "globe",
                _ => "package",
            },
            editor.is_some() && remove_scope(&role.source).is_some(),
        );
        let can_override = editor.is_some() && role.source != "project";
        let origin = role_origin(role);
        let mut buttons = h_flex().flex_none().items_center().gap(px(8.));
        if can_override {
            buttons = buttons.child(
                Btn::new("role-override", "Override in this project")
                    .kind(BtnKind::Ghost)
                    .icon("folder-open")
                    .disabled(!self.has_project || self.roles.saving)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.override_role(cx))),
            );
        }
        if removable {
            buttons = buttons.child(
                Btn::new("role-remove", remove_label(role))
                    .kind(BtnKind::Destructive)
                    .icon("trash-2")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_remove_role(cx))),
            );
        }
        let shown_icon = editor.and_then(|e| e.draft.icon.clone()).or_else(|| role.icon.clone());
        let header = row
            .child(icon(static_icon_name(shown_icon.as_deref().unwrap_or("")).unwrap_or(DEFAULT_ROLE_ICON), 16., t.mu))
            .child(div().flex_none().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(role.title.clone()))
            .child(tag(source_label(&role.source), TagKind::Neutral, Some(source_icon), cx))
            .child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.mu).child(origin))
            .when(dirty, |r| r.child(tag("Unsaved", TagKind::Amber, None, cx)))
            .child(div().flex_1())
            .child(buttons)
            .child(
                Btn::new("role-cancel", "Cancel")
                    .disabled(!dirty)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::Revert, cx))),
            )
            .child(save);
        v_flex()
            .child(header)
            .when(role.source == "builtin", |c| c.child(div().px(px(18.)).pt(px(10.)).text_size(px(12.)).text_color(t.mu).child(builtin_note(&role.name))))
            .into_any_element()
    }

    /// The right pane of the wide layout: header, then the form in one or two columns.
    fn render_role_detail(&self, two_columns: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let creating = self.roles.new_scope.is_some();
        let has_role = self.roles.shown().is_some() && !creating;
        let body: AnyElement = match (self.roles.editor.as_ref(), self.roles.read_error.as_ref()) {
            (Some(editor), _) => {
                let left = v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(12.))
                    .child(self.sec_general(editor, false, cx))
                    .child(self.sec_files(editor, cx))
                    .child(self.sec_prompt(editor, false, cx));
                let right = v_flex()
                    .min_w_0()
                    .gap(px(13.))
                    .map(|d| if two_columns { d.w(px(390.)).flex_none() } else { d.w_full() })
                    .child(self.sec_tools(editor, cx))
                    .child(self.sec_allowed(editor, cx))
                    .child(self.sec_orchestration(editor, cx))
                    .child(self.sec_servers(editor, cx));
                div()
                    .flex()
                    .gap(px(22.))
                    .px(px(18.))
                    .py(px(14.))
                    .map(|d| if two_columns { d.flex_row() } else { d.flex_col() })
                    .child(left)
                    .child(right)
                    .into_any_element()
            }
            (None, Some(error)) => div().p(px(18.)).text_size(px(12.5)).text_color(t.red).child(error.clone()).into_any_element(),
            (None, None) if has_role => div().p(px(18.)).text_size(px(12.5)).text_color(t.mu).child("Loading\u{2026}").into_any_element(),
            (None, None) => div().into_any_element(),
        };
        v_flex().w_full().child(self.render_editor_header(cx)).child(body).into_any_element()
    }

    /// The narrow layout: a picker row, the index of sections and the scrolling form.
    fn render_roles_narrow(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let creating = self.roles.new_scope.is_some();
        let editor = self.roles.editor.as_ref();
        let dirty = self.roles_unsaved(cx);
        let view = cx.entity();
        let top: AnyElement = if creating {
            self.render_editor_header(cx)
        } else {
            let role = self.roles.shown();
            let current = role.map(picker_text).unwrap_or_else(|| "No role".to_string());
            let shown = self.roles.shown_name();
            let groups: Vec<(&'static str, Vec<(String, String)>)> = role_groups(&self.roles.roles)
                .into_iter()
                .map(|(label, ixs)| (label, ixs.into_iter().map(|ix| (self.roles.roles[ix].name.clone(), self.roles.roles[ix].title.clone())).collect()))
                .collect();
            let picker = Select::new("role-picker", current).width(330.).menu(move || {
                let mut entries = Vec::new();
                for (label, roles) in &groups {
                    entries.push(MenuEntry::Label((*label).into()));
                    for (name, title) in roles {
                        let (view, pick) = (view.clone(), name.clone());
                        entries.push(MenuEntry::item(
                            MenuOption::new(title.clone()).checked(shown.as_deref() == Some(name.as_str())).on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.select_role(pick.clone(), cx));
                            }),
                        ));
                    }
                }
                entries
            });
            let removable = editor.is_some() && role.is_some_and(|r| remove_scope(&r.source).is_some());
            h_flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(10.))
                .border_b_1()
                .border_color(t.line)
                .child(icon(static_icon_name(role.and_then(|r| r.icon.as_deref()).unwrap_or("")).unwrap_or(DEFAULT_ROLE_ICON), 14., t.mu))
                .child(picker)
                .when(dirty, |r| r.child(tag("Unsaved", TagKind::Amber, None, cx)))
                .child(div().flex_1())
                .when(dirty, |r| {
                    r.child(
                        Btn::new("role-cancel", "Cancel").size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.roles_request_leave(Leave::Revert, cx))),
                    )
                })
                .when(role.is_some_and(|r| editor.is_some() && r.source != "project"), |r| {
                    r.child(
                        Btn::new("role-override", "Override in this project")
                            .kind(BtnKind::Ghost)
                            .size(BtnSize::Small)
                            .icon("folder-open")
                            .disabled(!self.has_project || self.roles.saving)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.override_role(cx))),
                    )
                })
                .when_some(role.filter(|_| removable), |r, role| {
                    r.child(
                        Btn::new("role-remove", remove_label(role))
                            .kind(BtnKind::Destructive)
                            .size(BtnSize::Small)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_remove_role(cx))),
                    )
                })
                .into_any_element()
        };
        let body: AnyElement = match (editor, self.roles.read_error.as_ref()) {
            (Some(editor), _) => self.render_narrow_editor(editor, cx),
            (None, Some(error)) => div().p(px(18.)).text_size(px(12.5)).text_color(t.red).child(error.clone()).into_any_element(),
            (None, None) => div().p(px(18.)).text_size(px(12.5)).text_color(t.mu).child("Loading\u{2026}").into_any_element(),
        };
        v_flex().flex_1().min_w_0().h_full().w_full().child(top).child(div().flex().flex_1().min_h_0().w_full().child(body)).into_any_element()
    }

    /// The index of sections beside the scrolling form of the narrow layout.
    fn render_narrow_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let handle = &self.scrolls.handle(format!("roles-editor/{}", self.roles.shown_name().unwrap_or_default()));
        let area = handle.bounds();
        let (offset, max) = (f32::from(handle.offset().y), f32::from(handle.max_offset().y));
        // The bounds of an item do not move with the scroll, the offset (zero or negative) does.
        let tops: Vec<Option<f32>> = (0..Section::ALL.len()).map(|ix| handle.bounds_for_item(ix).map(|b| f32::from(b.top() - area.top()) + offset)).collect();
        let at_bottom = max > 0. && -offset + 1. >= max;
        let active = active_section(&tops, at_bottom, self.roles.section, f32::from(area.size.height));
        let index = v_flex().flex_none().w(px(150.)).gap(px(2.)).px(px(16.)).py(px(14.)).children(Section::ALL.iter().enumerate().map(|(ix, section)| {
            div()
                .id(("role-section", ix))
                .py(px(4.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(ix == active, |d| d.text_color(t.ac).font_weight(FontWeight::SEMIBOLD))
                .when(ix != active, |d| d.text_color(t.mu))
                .child(section.label())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.roles.section = ix;
                    this.scrolls.handle(format!("roles-editor/{}", this.roles.shown_name().unwrap_or_default())).scroll_to_top_of_item(ix);
                    cx.notify();
                    // The scroll happens while the next frame is laid out; once it has, draw again so the
                    // index marks the section that arrived.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }))
        }));
        // The sections are the direct children of the scroll area, so the handle can bring one to the top.
        let section = |content: AnyElement, last: bool| div().px(px(18.)).pt(px(14.)).when(last, |d| d.pb(px(24.))).child(content);
        let form = div()
            .id("roles-editor-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle(format!("roles-editor/{}", self.roles.shown_name().unwrap_or_default())))
            .child(section(self.sec_general(editor, true, cx), false))
            .child(section(self.sec_files(editor, cx), false))
            .child(section(self.sec_prompt(editor, true, cx), false))
            .child(section(self.sec_tools(editor, cx), false))
            .child(section(self.sec_allowed(editor, cx), false))
            .child(section(self.sec_orchestration(editor, cx), false))
            .child(section(self.sec_servers(editor, cx), true));
        h_flex().flex_1().min_h_0().w_full().items_start().h_full().child(index).child(form).into_any_element()
    }

    // ---- rendering: the sections ---------------------------------------------------

    /// A radio of the editor: one option per choice, set through `pick`.
    fn pick_group(&self, pick: Pick, current: &str, options: Vec<(String, String, Option<&'static str>, Option<SharedString>)>, cx: &mut Context<Self>) -> AnyElement {
        let group = options
            .into_iter()
            .enumerate()
            .map(|(ix, (value, label, icon_name, tip))| {
                let active = value == current;
                let item = radio_item(SharedString::from(format!("role-pick-{pick:?}-{ix}")), label, icon_name, active, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_pick(pick, value.clone(), cx)));
                match tip {
                    Some(tip) => item.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)).into_any_element(),
                    None => item.into_any_element(),
                }
            })
            .collect();
        seg_group(group, cx).flex_none().flex_wrap().max_w_full().into_any_element()
    }

    /// The grid of role icons; the current one is highlighted and a click picks it.
    fn icon_grid(&self, current: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let current = current.and_then(static_icon_name).unwrap_or(DEFAULT_ROLE_ICON);
        let (hover, selected) = (t.s2, t.s3);
        h_flex()
            .flex_wrap()
            .gap(px(4.))
            .children(ROLE_ICONS.iter().map(|&name| {
                let active = name == current;
                let color = if active { t.tx } else { t.mu };
                div()
                    .id(SharedString::from(format!("role-icon-{name}")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(active, move |d| d.bg(selected))
                    .when(!active, move |d| d.hover(move |s| s.bg(hover)))
                    .child(icon(name, 16., color))
                    .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_draft(|d| d.icon = Some(name.to_string()), cx)))
            }))
            .into_any_element()
    }

    /// Title, icon, description, model, effort and account.
    fn sec_general(&self, e: &Editor, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let accounts: Vec<String> = self.accounts.iter().map(|a| a.name.clone()).collect();
        let models = model_choices(&self.roles.options.models, &e.model);
        let families: Vec<String> = models.iter().map(|c| model_family(&c.value)).collect();
        let model_options = models
            .iter()
            .zip(&families)
            .map(|(c, family)| {
                let unique = families.iter().filter(|f| *f == family).count() == 1;
                let label = if unique { family.clone() } else { c.value.strip_prefix("claude-").unwrap_or(&c.value).to_string() };
                (c.value.clone(), label, model_icon(family), Some(SharedString::from(c.value.clone())))
            })
            .collect();
        let account_options = account_choices(&accounts, &e.account, self.default_account.as_deref())
            .into_iter()
            .enumerate()
            .map(|(ix, c)| {
                let paused = self.accounts.iter().find(|a| a.name == c.value && a.paused);
                let tip = paused.map(|a| match a.resumes_at.as_deref().map(resume_time::clock).filter(|c| !c.is_empty()) {
                    Some(clock) => SharedString::from(format!("Paused until {clock}")),
                    None => SharedString::from("Paused"),
                });
                let icon_name = if c.value == "inherit" { None } else if ix == 1 { Some("user") } else { Some("briefcase") };
                (c.value, c.label, icon_name, tip)
            })
            .collect();
        let model = labeled("Model", self.pick_group(Pick::Model, &e.model, model_options, cx), cx);
        let effort = if narrow {
            let view = cx.entity();
            let current = e.effort.clone();
            let shown = current.clone();
            div().w(px(110.)).flex_none().child(
                Select::new("role-effort-select", shown).label("Effort").width(110.).menu(move || {
                    effort_choices()
                        .into_iter()
                        .map(|c| {
                            let (view, value) = (view.clone(), c.value.clone());
                            MenuEntry::item(MenuOption::new(c.value.clone()).checked(c.value == current).on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.set_pick(Pick::Effort, value.clone(), cx));
                            }))
                        })
                        .collect()
                }),
            )
            .into_any_element()
        } else {
            let options = effort_choices().into_iter().map(|c| (c.value.clone(), c.value.clone(), Some(effort_icon(&c.value)), None)).collect();
            labeled("Effort", self.pick_group(Pick::Effort, &e.effort, options, cx), cx).into_any_element()
        };
        let account = labeled("Account", self.pick_group(Pick::Account, &e.account, account_options, cx), cx);
        let icon_row = labeled("Icon", self.icon_grid(e.draft.icon.as_deref(), cx), cx);
        let description = TextArea::new(&e.description).fill().label("Description other agents see");
        if narrow {
            v_flex()
                .gap(px(12.))
                .child(
                    h_flex()
                        .gap(px(10.))
                        .items_end()
                        .child(TextField::new(&e.title).label("Title").width(170.))
                        .child(model)
                        .child(effort),
                )
                .child(icon_row)
                .child(description)
                .child(account)
                .into_any_element()
        } else {
            v_flex()
                .gap(px(12.))
                .child(TextField::new(&e.title).label("Title"))
                .child(icon_row)
                .child(description)
                .child(model)
                .child(effort)
                .child(account)
                .into_any_element()
        }
    }

    /// Files and the project settings the role loads.
    fn sec_files(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let files = files_choices()
            .into_iter()
            .map(|c| {
                let icon_name = match c.value.as_str() {
                    "shared" => "folder",
                    "worktree" => "git-fork",
                    _ => "ban",
                };
                (c.value, c.label, Some(icon_name), None)
            })
            .collect();
        let sources = sources_choices(&e.base.setting_sources).into_iter().map(|c| (c.value, c.label, None, None)).collect();
        v_flex()
            .gap(px(12.))
            .child(labeled("Files", self.pick_group(Pick::Files, &e.files, files, cx), cx))
            .child(labeled("Project settings loaded", self.pick_group(Pick::Sources, &e.sources, sources, cx), cx))
            .into_any_element()
    }

    /// The system prompt: how it joins the default one, and its text.
    fn sec_prompt(&self, e: &Editor, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let replace = e.draft.prompt_mode == "replace";
        let mode = seg_group(
            vec![
                radio_item("role-mode-append", "Added to default", None, !replace, true, cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_prompt_mode("append", cx)))
                    .into_any_element(),
                radio_item("role-mode-replace", "Replaces default", None, replace, true, cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_prompt_mode("replace", cx)))
                    .into_any_element(),
            ],
            cx,
        );
        v_flex()
            .gap(px(5.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child("System prompt"))
                    .child(div().flex_1())
                    .child(mode),
            )
            .child(TextArea::new(&e.prompt).mono(true).rows(if narrow { 8 } else { 12 }))
            .into_any_element()
    }

    /// The SDK tools, as chips that are filled when the role has the tool.
    fn sec_tools(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let chips: Vec<AnyElement> = chips_with_extras(&self.roles.options.tools, &e.draft.tools)
            .into_iter()
            .enumerate()
            .map(|(ix, tool)| {
                let on = e.draft.tools.contains(&tool);
                let name = tool.clone();
                tag(tool, if on { TagKind::Info } else { TagKind::Neutral }, on.then_some("check"), cx)
                    .id(("role-tool", ix))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_tool(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        labeled("Tools", h_flex().flex_wrap().gap(px(5.)).items_center().children(chips), cx).into_any_element()
    }

    /// The patterns that run without asking: removable chips and a box to add one.
    fn sec_allowed(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let chips: Vec<AnyElement> = e
            .draft
            .allowed_tools
            .iter()
            .enumerate()
            .map(|(ix, pattern)| {
                let name = pattern.clone();
                removable_chip(("role-allowed", ix), pattern.clone(), true, cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_role_pattern(&name, cx)), cx).into_any_element()
            })
            .collect();
        labeled(
            "Runs without asking",
            v_flex()
                .gap(px(6.))
                .child(h_flex().flex_wrap().gap(px(5.)).items_center().children(chips))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .items_center()
                        .child(div().flex_1().min_w_0().max_w(px(280.)).child(TextField::new(&e.pattern).mono(true)))
                        .child(Btn::new("role-pattern-add", "Add").kind(BtnKind::Ghost).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.add_role_pattern(window, cx)))),
                ),
            cx,
        )
        .into_any_element()
    }

    /// The orchestration tools in words, the roles the role may start, and the tools without a checkbox.
    fn sec_orchestration(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let view = cx.entity();
        let checks: Vec<AnyElement> = ORCHESTRATION
            .iter()
            .map(|(tool, label)| {
                let (view, name) = (view.clone(), (*tool).to_string());
                let state = if e.draft.metal_tools.iter().any(|m| m == tool) { CheckState::On } else { CheckState::Off };
                div()
                    .w(relative(0.5))
                    .pb(px(6.))
                    .child(Checkbox::new(SharedString::from(format!("role-metal-{tool}")), state).label(*label).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.toggle_role_metal_tool(name.clone(), cx));
                    }))
                    .into_any_element()
            })
            .collect();
        let others: Vec<AnyElement> = other_metal_tools(&self.roles.options.metal_tools, &e.draft.metal_tools)
            .into_iter()
            .enumerate()
            .map(|(ix, tool)| {
                let on = e.draft.metal_tools.contains(&tool);
                let name = tool.clone();
                tag(tool, if on { TagKind::Info } else { TagKind::Neutral }, on.then_some("check"), cx)
                    .id(("role-metal-other", ix))
                    .font_family(mono_font(cx))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_metal_tool(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let spawn_on = e.draft.metal_tools.iter().any(|m| m == "spawn_agent");
        let may: Vec<AnyElement> = self
            .roles
            .roles
            .iter()
            .filter(|r| r.name != e.name)
            .enumerate()
            .map(|(ix, r)| {
                let on = e.draft.can_spawn.contains(&r.name);
                let name = r.name.clone();
                tag(r.title.clone(), if on { TagKind::Info } else { TagKind::Neutral }, on.then_some("check"), cx)
                    .id(("role-spawn", ix))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_role_spawn(name.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let note = may_start_note(spawn_on, !e.draft.can_spawn.is_empty());
        v_flex()
            .gap(px(13.))
            .child(labeled("Orchestration", h_flex().flex_wrap().w_full().children(checks), cx))
            .when(!others.is_empty(), |c| c.child(labeled("Other orchestration tools", h_flex().flex_wrap().gap(px(5.)).children(others), cx)))
            .child(labeled(
                "May start",
                v_flex()
                    .gap(px(6.))
                    .when(spawn_on || !e.draft.can_spawn.is_empty(), |c| c.child(h_flex().flex_wrap().gap(px(5.)).children(may)))
                    .children(note.map(|text| div().text_size(px(12.)).text_color(t.mu).child(text))),
                cx,
            ))
            .child(labeled(
                "Design",
                v_flex()
                    .gap(px(6.))
                    .child(
                        Checkbox::new("role-waits-for-design", if e.draft.waits_for_design { CheckState::On } else { CheckState::Off })
                            .label("Waits for design approval")
                            .on_click(move |_, _, cx| view.update(cx, |this, cx| this.toggle_role_waits_for_design(cx))),
                    )
                    .child(div().text_size(px(12.)).text_color(t.mu).child("Agents of this role are not started for a task until its mockups are approved.")),
                cx,
            ))
            .into_any_element()
    }

    /// The tool servers of the role: required or optional, taken away, and added from the registry.
    fn sec_servers(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let registry: Vec<String> = self.mcp.iter().map(|s| s.name.clone()).collect();
        let rows: Vec<AnyElement> = e
            .draft
            .mcp_servers
            .iter()
            .enumerate()
            .map(|(ix, server)| {
                let in_registry = registry.contains(&server.name);
                let (name_a, name_b, name_c) = (server.name.clone(), server.name.clone(), server.name.clone());
                let policy = seg_group(
                    vec![
                        radio_item(("role-mcp-required", ix), "Required", None, !server.optional, true, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if this.roles.editor.as_ref().is_some_and(|e| e.draft.mcp_servers.iter().any(|s| s.name == name_a && s.optional)) {
                                    this.toggle_role_mcp_optional(name_a.clone(), cx);
                                }
                            }))
                            .into_any_element(),
                        radio_item(("role-mcp-optional", ix), "Optional", None, server.optional, true, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if this.roles.editor.as_ref().is_some_and(|e| e.draft.mcp_servers.iter().any(|s| s.name == name_b && !s.optional)) {
                                    this.toggle_role_mcp_optional(name_b.clone(), cx);
                                }
                            }))
                            .into_any_element(),
                    ],
                    cx,
                );
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(icon("plug", 13., t.mu))
                    .child(div().w(px(110.)).flex_none().truncate().text_size(px(12.5)).text_color(t.tx).child(server.name.clone()))
                    .child(policy)
                    .when(!in_registry, |r| r.child(div().text_size(px(11.)).text_color(t.red).child("not in the registry")))
                    .child(div().flex_1())
                    .child(IconBtn::new(("role-mcp-remove", ix), "x", format!("Remove {}", server.name)).small().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.toggle_role_mcp(name_c.clone(), cx)
                    })))
                    .into_any_element()
            })
            .collect();
        let free: Vec<String> = registry.iter().filter(|n| !e.draft.mcp_servers.iter().any(|s| &s.name == *n)).cloned().collect();
        let view = cx.entity();
        let add = if registry.is_empty() {
            h_flex()
                .gap(px(8.))
                .items_center()
                .child(div().text_size(px(12.)).text_color(t.mu).child("No tool servers yet."))
                .child(Btn::new("role-open-registry", "Open Tool servers").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_role_registry(cx))))
                .into_any_element()
        } else {
            let select = Select::new("role-add-server", if free.is_empty() { "All servers added" } else { "Add server" }).width(170.).disabled(free.is_empty()).menu(move || {
                free.iter()
                    .map(|name| {
                        let (view, pick) = (view.clone(), name.clone());
                        MenuEntry::item(MenuOption::new(name.clone()).icon("plug").on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.toggle_role_mcp(pick.clone(), cx));
                        }))
                    })
                    .collect()
            });
            h_flex()
                .gap(px(8.))
                .items_center()
                .child(select)
                .child(Btn::new("role-open-registry", "Open Tool servers").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_role_registry(cx))))
                .into_any_element()
        };
        labeled(
            "Tool servers",
            v_flex()
                .gap(px(6.))
                .children(rows)
                .when(e.draft.mcp_servers.is_empty(), |c| c.child(div().text_size(px(12.)).text_color(t.mu).child("None. Agents with this role get no tool servers.")))
                .child(add),
            cx,
        )
        .into_any_element()
    }

    // ---- rendering: the matrix -----------------------------------------------------

    /// One cell of the matrix, as the legend draws it.
    fn matrix_cell(cell: Cell, id: (&'static str, usize), tip: String, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let mark: Stateful<Div> = match cell {
            Cell::Approved => div().id(id).flex().items_center().justify_center().size(px(20.)).rounded(px(5.)).bg(t.ac).child(icon("check", 12., t.ac_on)),
            Cell::Some => div()
                .id(id)
                .relative()
                .overflow_hidden()
                .size(px(20.))
                .rounded(px(5.))
                .border_2()
                .border_color(t.ac)
                .child(div().absolute().top_0().left_0().bottom_0().w(px(8.)).bg(t.ac)),
            Cell::Asks => div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(18.))
                .rounded(px(5.))
                .border_2()
                .border_color(t.ac)
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.ac)
                .child("?"),
            Cell::Blank => div().id(id).w(px(12.)).h(px(2.)).bg(t.line2),
        };
        mark.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)).into_any_element()
    }

    /// The permission matrix: the legend, then one row per role on the shared table.
    fn render_matrix_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let roles = &self.roles.roles;
        let rows = matrix_rows(roles, self.roles.matrix_project_only);
        if rows.is_empty() {
            let (title, text) = if roles.is_empty() {
                ("No roles loaded", "The matrix lists every role and what it may do. It fills when the sidecar has loaded the roles.")
            } else {
                ("No role of this project", "Roles saved in this project's .metal/roles appear here. Switch to All roles to see the others.")
            };
            return div().flex().flex_1().items_start().justify_center().p(px(40.)).child(empty_state("users", title, text, None, cx)).into_any_element();
        }
        let legend = h_flex().gap(px(20.)).items_center().flex_wrap().children([Cell::Approved, Cell::Some, Cell::Asks, Cell::Blank].into_iter().enumerate().map(|(ix, cell)| {
            h_flex()
                .gap(px(7.))
                .items_center()
                .text_size(px(12.))
                .text_color(t.tx2)
                .child(Self::matrix_cell(cell, ("matrix-legend", ix), cell.title().to_string(), cx))
                .child(cell.title())
        }));
        let columns = matrix(roles);
        let mut heads = vec![Column::new("Role", 150.), Column::new("Source", 92.)];
        heads.extend(columns.iter().map(|c| Column::new(heading(&c.label), 78.).grow()));
        let shown = self.roles.shown_name().filter(|_| self.roles.new_scope.is_none());
        let selected = rows.iter().position(|&ix| shown.as_deref() == Some(roles[ix].name.as_str()));
        let names: Vec<String> = rows.iter().map(|&ix| roles[ix].name.clone()).collect();
        let view = cx.entity();
        let mut table = DataTable::new("roles-matrix-table", heads).fixed_first().row_height(42.).selected(selected).on_row_click(move |pos, _, cx| {
            if let Some(name) = names.get(pos) {
                let name = name.clone();
                view.update(cx, |this, cx| this.open_role_from_matrix(name, cx));
            }
        });
        for (pos, &ix) in rows.iter().enumerate() {
            let role = &roles[ix];
            let mut cells: Vec<AnyElement> = vec![
                div().min_w_0().truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(role.title.clone()).into_any_element(),
                div().text_size(px(11.)).text_color(t.fa).child(matrix_source(&role.source)).into_any_element(),
            ];
            for (col, column) in columns.iter().enumerate() {
                let cell = column.cells[ix];
                let tip = format!("{} \u{b7} {}: {}", role.title, heading(&column.label), cell.title());
                cells.push(div().flex().w_full().justify_center().child(Self::matrix_cell(cell, ("matrix-cell", pos * 100 + col), tip, cx)).into_any_element());
            }
            table = table.row(cells);
        }
        div()
            .id("roles-matrix-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scrolls.handle("roles-matrix"))
            .child(v_flex().gap(px(14.)).px(px(18.)).py(px(16.)).child(legend).child(table))
            .into_any_element()
    }
}

/// The text of the picker of the narrow layout: "Developer \u{b7} This project \u{b7} overrides global".
fn picker_text(role: &RoleSummary) -> String {
    let mut parts = vec![role.title.clone(), source_label(&role.source).to_string()];
    parts.extend(role_sub_label(role).filter(|_| role.source != "global").map(str::to_string));
    parts.join(" \u{b7} ")
}

/// The file of a role as the strip and the confirm name it.
fn role_file(role: &RoleSummary) -> String {
    if role.path.is_empty() { format!("{}.md", role.name) } else { role.path.clone() }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring GPUI's `test` macro in and shadow the built-in attribute.
    use super::super::Route;
    use super::{
        Cell, Decision, Fields, Leave, NameProblem, RoleInput, RoleMcpServer, RoleOptions, RoleScope, RoleSummary, Section, account_choices, active_section, build_input,
        builtin_note, can_save, chips_with_extras, decide_leave, default_model, discard_body, discard_prompt, effort_choices, effort_from_value, effort_icon, effort_value, files_choices,
        heading, input_from, is_dirty, lines, lines_text, matrix, matrix_rows, matrix_source, may_start_note, model_choices, model_effort, model_family, model_icon,
        name_problem, new_input, new_path, other_metal_tools, remove_dialog, remove_label, remove_scope, remove_text, role_groups, role_origin, role_sub_label, roles_subtitle,
        save_target, source_label, sources_choices, sources_from_value, sources_value, toggled, toggled_mcp, toggled_optional,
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
    fn sources_read_in_words() {
        assert_eq!(source_label("builtin"), "Built-in");
        assert_eq!(source_label("global"), "Global");
        assert_eq!(source_label("project"), "This project");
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
    fn picking_an_icon_makes_the_form_dirty_and_is_built_into_the_input() {
        let base = input_from(&role("developer", "global"), "You build.");
        let mut draft = base.clone();
        draft.icon = Some("rocket".into());
        let f = fields(&base, "You build.");
        let built = build_input(&draft, &base, &f);
        assert_eq!(built.icon.as_deref(), Some("rocket"));
        assert!(is_dirty(&built, &base));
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
        let accounts = account_choices(&strings(&["personal", "work"]), "inherit", Some("personal"));
        assert_eq!((accounts[0].value.as_str(), accounts[0].label.as_str()), ("inherit", "Project default (personal)"));
        assert_eq!(account_choices(&[], "inherit", None)[0].label, "Project default");
        assert_eq!(accounts.len(), 3);
        assert_eq!(account_choices(&strings(&["work"]), "gone", None).last().map(|c| c.value.as_str()), Some("gone"));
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
        assert_eq!(decide_leave(&Leave::Screen(Route::Servers), Some("a"), false, true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Close, None, true, false), Decision::Now);
        // Cancel of an edited role asks only when there is something to drop.
        assert_eq!(decide_leave(&Leave::Revert, Some("a"), false, true), Decision::Ask);
        assert_eq!(decide_leave(&Leave::Revert, Some("a"), false, false), Decision::Nothing);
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
    fn the_new_role_file_is_previewed_in_its_scope() {
        assert_eq!(new_path("", RoleScope::Global), "~/.config/metal/roles/<name>.md");
        assert_eq!(new_path("reader", RoleScope::Project), ".metal/roles/reader.md");
    }

    #[test]
    fn a_row_names_the_family_and_the_effort() {
        assert_eq!(model_family("claude-sonnet-5-5"), "sonnet");
        assert_eq!(model_family("claude-fable-5-2"), "fable");
        assert_eq!(model_family("gpt-x"), "gpt-x");
        assert_eq!(model_family("claude-3-5"), "3-5");
        assert_eq!(model_effort(&role("dev", "global")), "opus \u{b7} high");
        let mut plain = role("dev", "project");
        plain.effort = None;
        assert_eq!(model_effort(&plain), "opus \u{b7} default");
        assert_eq!((model_icon("fable"), model_icon("opus"), model_icon("sonnet"), model_icon("haiku"), model_icon("x")), (Some("scroll"), Some("mountain"), Some("feather"), Some("zap"), None));
        assert_eq!((effort_icon("default"), effort_icon("low"), effort_icon("xhigh"), effort_icon("max")), ("circle-dot", "signal-low", "signal", "flame"));
    }

    #[test]
    fn the_list_groups_by_source_and_says_what_a_role_overrides() {
        let mut dev = role("developer", "project");
        dev.layers = strings(&["builtin", "global", "project"]);
        let mut mine = role("mine", "global");
        mine.layers = strings(&["global"]);
        let mut tester = role("tester", "global");
        tester.layers = strings(&["builtin", "global"]);
        let lead = role("leader", "builtin");
        let roles = vec![lead, mine.clone(), dev.clone(), tester.clone()];
        assert_eq!(role_groups(&roles), vec![("This project", vec![2]), ("Global", vec![1, 3]), ("Built-in", vec![0])]);
        assert_eq!(role_groups(&[]), Vec::<(&str, Vec<usize>)>::new());
        assert_eq!(role_sub_label(&dev), Some("overrides global"));
        assert_eq!(role_sub_label(&mine), Some("your role"));
        assert_eq!(role_sub_label(&tester), Some("overrides built-in"));
        assert_eq!(role_sub_label(&roles[0]), None);
        dev.layers = strings(&["builtin", "project"]);
        assert_eq!(role_sub_label(&dev), Some("overrides built-in"));
    }

    #[test]
    fn the_editor_header_names_the_origin_and_the_remove_button() {
        let mut dev = role("developer", "project");
        dev.title = "Developer".into();
        dev.path = ".metal/roles/developer.md".into();
        dev.layers = strings(&["builtin", "global", "project"]);
        assert_eq!(role_origin(&dev), "overrides the global Developer \u{b7} .metal/roles/developer.md");
        assert_eq!(remove_label(&dev), "Remove override\u{2026}");
        dev.layers = strings(&["builtin", "project"]);
        assert_eq!(role_origin(&dev), "overrides the built-in Developer \u{b7} .metal/roles/developer.md");
        dev.layers = strings(&["project"]);
        assert_eq!(role_origin(&dev), ".metal/roles/developer.md");
        assert_eq!(remove_label(&dev), "Remove\u{2026}");
        dev.path.clear();
        assert_eq!(role_origin(&dev), "");
    }

    #[test]
    fn the_remove_dialog_says_what_is_deleted_and_what_is_used_instead() {
        let mut dev = role("developer", "project");
        dev.title = "Developer".into();
        dev.path = ".metal/roles/developer.md".into();
        dev.layers = strings(&["builtin", "global", "project"]);
        let (title, body) = remove_dialog(&dev);
        assert_eq!(title, "Remove the Developer override?");
        assert_eq!(body, ".metal/roles/developer.md will be deleted, with everything in it. Your global Developer role will be used again.");
        dev.layers = strings(&["project"]);
        dev.path.clear();
        let (title, body) = remove_dialog(&dev);
        assert_eq!(title, "Remove Developer?");
        assert!(body.starts_with("developer.md will be deleted") && body.ends_with("The role will no longer exist."));
        assert!(discard_body(true).contains("new role") && discard_body(false).contains("goes back"));
    }

    #[test]
    fn the_subtitle_follows_the_tab() {
        assert!(roles_subtitle(false).contains("overrides a global one"));
        assert!(roles_subtitle(true).starts_with("Who can do what"));
    }

    #[test]
    fn the_index_marks_the_section_at_the_top() {
        let tops = |v: &[f32]| v.iter().map(|t| Some(*t)).collect::<Vec<_>>();
        assert_eq!(Section::ALL.len(), 7);
        assert_eq!(Section::ALL.map(Section::label)[1], "Files and settings");
        assert_eq!(active_section(&tops(&[0., 300., 600., 900., 1200., 1500., 1800.]), false, 0, 500.), 0);
        assert_eq!(active_section(&tops(&[-320., -20., 280., 580., 880., 1180., 1480.]), false, 0, 500.), 1);
        // At the end the last sections cannot reach the top: the one that was picked counts when it is in view.
        assert_eq!(active_section(&tops(&[-1500., -1200., -900., -600., -300., 20., 300.]), true, 6, 500.), 6);
        assert_eq!(active_section(&tops(&[-1500., -1200., -900., -600., -300., 20., 300.]), true, 2, 500.), 4);
        assert_eq!(active_section(&tops(&[-1500., -1200., -900., -600., -300., 20., 300.]), false, 6, 500.), 4);
        // Nothing laid out yet: the picked one.
        assert_eq!(active_section(&[None; 7], false, 3, 500.), 3);
    }

    #[test]
    fn orchestration_tools_have_words_and_the_rest_stay_reachable() {
        let offered = strings(&["spawn_agent", "agent_status", "ask_user", "memory_read", "memory_write", "ask_agent", "artifact_put", "reply"]);
        let have = strings(&["ask_user", "report_result"]);
        assert_eq!(other_metal_tools(&offered, &have), strings(&["agent_status", "reply", "report_result"]));
        assert_eq!(may_start_note(false, false), Some("Nothing \u{2014} Start agents is off for this role."));
        assert!(may_start_note(true, false).is_some());
        assert_eq!(may_start_note(true, true), None);
        assert_eq!(may_start_note(false, true), None);
    }

    #[test]
    fn the_matrix_headings_follow_the_design() {
        assert_eq!(
            ["Read, Grep, Glob", "Edit, Write", "Bash", "WebSearch, WebFetch", "github (MCP)", "spawn_agent", "ask_user", "memory_write"].map(heading),
            ["Read files", "Edit files", "Shell", "Web", "github", "Start agents", "Ask user", "Write notes"]
        );
        assert_eq!([Cell::Approved, Cell::Some, Cell::Asks, Cell::Blank].map(Cell::title), ["Allowed without asking", "Partly pre-approved", "Asks first", "Not available"]);
        assert_eq!(["builtin", "global", "project"].map(matrix_source), ["built-in", "global", "this project"]);
    }

    #[test]
    fn the_matrix_can_be_cut_to_the_roles_of_this_project() {
        let roles = vec![role("a", "builtin"), role("b", "project"), role("c", "global"), role("d", "project")];
        assert_eq!(matrix_rows(&roles, false), vec![0, 1, 2, 3]);
        assert_eq!(matrix_rows(&roles, true), vec![1, 3]);
        assert!(matrix_rows(&[], true).is_empty());
    }
}
