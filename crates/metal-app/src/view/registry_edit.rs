//! The Registry's server form, the profile import and the hold buttons' requests. The pure parts
//! come first and are unit tested.

use std::collections::{BTreeMap, HashMap};

use super::roles::{labeled, radio_item, removable_chip, text_input_sub, textarea_sub};
use super::*;
use crate::ui::components::{Btn, BtnKind, BtnSize, ConfirmTone, Notice, NoticeKind, SaveScope, TagKind, card, confirmation, mono_font, scope_switch, seg_group, seg_item, tag};
use crate::ui::glyph::{Status, glyph};
use crate::ui::theme::tokens;
use crate::ui::{CheckState, Checkbox, TextArea, TextField, disk_changed_strip, modal};
use proto::{McpAuth, McpConnState, McpImportProfile, McpImportServer, McpKind, McpRead, McpServer, McpServerInput, McpSource, RoleScope};

// ---- labels ---------------------------------------------------------------------

pub const DEFAULT_HEADER: &str = "Authorization";
pub const DEFAULT_PREFIX: &str = "Bearer ";

/// "your global registry" or "this project", for sentences.
pub fn scope_words(scope: RoleScope) -> &'static str {
    match scope {
        RoleScope::Global => "the global registry",
        RoleScope::Project => "this project",
    }
}

/// The question above the form when there is something to lose.
pub fn discard_prompt(name: &str) -> String {
    if name.is_empty() { "Discard the new server?".to_string() } else { format!("Discard your changes to {name}?") }
}

/// The line under the detail header of a server that has more than one layer: what it hides.
pub fn overrides_text(layers: &[McpSource]) -> Option<String> {
    let below = layers.split_last().map(|(_, below)| below).unwrap_or_default();
    (!below.is_empty()).then(|| format!("Overrides: {}", below.iter().map(|l| super::registry::source_label(*l)).collect::<Vec<_>>().join(", ")))
}

/// The muted line of a built-in server.
pub fn builtin_note() -> &'static str {
    "Built-in. Saving writes a copy to your global registry."
}

/// The scope a remove acts on; `None` for a built-in server, whose file cannot be changed.
pub fn remove_scope(source: McpSource) -> Option<RoleScope> {
    match source {
        McpSource::Builtin => None,
        McpSource::Global => Some(RoleScope::Global),
        McpSource::Project => Some(RoleScope::Project),
    }
}

/// The confirm line of "Remove".
pub fn remove_prompt(name: &str, scope: RoleScope) -> String {
    match scope {
        RoleScope::Global => format!("Remove {name} from the global registry?"),
        RoleScope::Project => format!("Remove {name} from this project?"),
    }
}

/// The scope an edit of a server from `source` is saved to: the file it comes from, or the global
/// file for a built-in server.
pub fn edit_scope(source: McpSource) -> RoleScope {
    match source {
        McpSource::Project => RoleScope::Project,
        McpSource::Builtin | McpSource::Global => RoleScope::Global,
    }
}

// ---- name validation ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameProblem {
    Empty,
    Start,
    Chars,
    Reserved,
    /// The target file has the name already.
    Taken(RoleScope),
}

impl NameProblem {
    /// The line under the name box; nothing is said about an empty name.
    pub fn message(self) -> Option<String> {
        match self {
            Self::Empty => None,
            Self::Start => Some("The name starts with a letter.".into()),
            Self::Chars => Some("Use letters, digits and dashes only.".into()),
            Self::Reserved => Some("\"metal\" is reserved for Metal's own tools.".into()),
            Self::Taken(scope) => Some(format!("{} has a server with this name already. Edit that one instead.", capitalized(scope_words(scope)))),
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The server-name rule of the sidecar: a letter, then letters, digits and dashes; `metal` is reserved.
/// `taken` lists the names the target file defines.
pub fn name_problem(name: &str, taken: &[&str], scope: RoleScope) -> Option<NameProblem> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return Some(NameProblem::Empty) };
    if name == "metal" {
        return Some(NameProblem::Reserved);
    }
    if !first.is_ascii_alphabetic() {
        return Some(if first.is_ascii_digit() || first == '-' { NameProblem::Start } else { NameProblem::Chars });
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Some(NameProblem::Chars);
    }
    taken.contains(&name).then_some(NameProblem::Taken(scope))
}

// ---- the form's values ----------------------------------------------------------

/// What the form holds, as typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub kind: McpKind,
    /// `None`, `Browser` or `Token`; ignored for a local command.
    pub auth: McpAuth,
    pub url: String,
    pub header: String,
    pub prefix: String,
    pub command: String,
    pub args: String,
    pub env: String,
    pub secret_env: String,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            kind: McpKind::Http,
            auth: McpAuth::None,
            url: String::new(),
            header: DEFAULT_HEADER.into(),
            prefix: DEFAULT_PREFIX.into(),
            command: String::new(),
            args: String::new(),
            env: String::new(),
            secret_env: String::new(),
        }
    }
}

/// One entry per line, without blank lines and the space around it.
fn lines(text: &str) -> Vec<String> {
    super::roles::lines(text)
}

/// The `NAME=value` lines that have a name and an equals sign; the others are reported by
/// [`values_problem`].
pub fn env_entries(text: &str) -> Vec<(String, String)> {
    lines(text)
        .into_iter()
        .filter_map(|line| line.split_once('=').map(|(name, value)| (name.trim().to_string(), value.to_string())))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

pub fn env_text(env: &BTreeMap<String, String>) -> String {
    env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n")
}

/// The entry the form describes. A remote server drops the local fields and the other way round,
/// so switching the type back and forth cannot leave stale values in the file.
pub fn build_input(v: &Values) -> McpServerInput {
    if v.kind == McpKind::Stdio {
        return McpServerInput {
            kind: McpKind::Stdio,
            url: None,
            auth: McpAuth::None,
            header: None,
            header_prefix: None,
            command: Some(v.command.trim().to_string()),
            args: lines(&v.args),
            env: env_entries(&v.env).into_iter().collect(),
            secret_env: lines(&v.secret_env),
        };
    }
    let auth = match v.auth {
        McpAuth::Browser => McpAuth::Browser,
        McpAuth::Token => McpAuth::Token,
        McpAuth::None | McpAuth::Secret => McpAuth::None,
    };
    let token = auth == McpAuth::Token;
    let header = v.header.trim();
    McpServerInput {
        kind: v.kind,
        url: Some(v.url.trim().to_string()),
        auth,
        header: token.then(|| if header.is_empty() { DEFAULT_HEADER.to_string() } else { header.to_string() }),
        header_prefix: token.then(|| v.prefix.clone()),
        command: None,
        args: Vec::new(),
        env: BTreeMap::new(),
        secret_env: Vec::new(),
    }
}

/// The form for an entry that was read from a file.
pub fn values_from(input: &McpServerInput) -> Values {
    let auth = match input.auth {
        McpAuth::Browser => McpAuth::Browser,
        McpAuth::Token => McpAuth::Token,
        McpAuth::None | McpAuth::Secret => McpAuth::None,
    };
    Values {
        kind: input.kind,
        auth,
        url: input.url.clone().unwrap_or_default(),
        header: input.header.clone().unwrap_or_else(|| DEFAULT_HEADER.into()),
        prefix: input.header_prefix.clone().unwrap_or_else(|| DEFAULT_PREFIX.into()),
        command: input.command.clone().unwrap_or_default(),
        args: lines_text(&input.args),
        env: env_text(&input.env),
        secret_env: lines_text(&input.secret_env),
    }
}

fn lines_text(list: &[String]) -> String {
    super::roles::lines_text(list)
}

/// The entry as the form builds it from itself: what the form is compared with to see changes.
pub fn normalized(input: &McpServerInput) -> McpServerInput {
    build_input(&values_from(input))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    /// A required field is empty; said in muted text.
    Missing,
    /// A field holds something the sidecar would refuse.
    Invalid,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    pub severity: Severity,
    pub text: String,
}

fn missing(text: &str) -> Option<Problem> {
    Some(Problem { severity: Severity::Missing, text: text.into() })
}

fn invalid(text: String) -> Option<Problem> {
    Some(Problem { severity: Severity::Invalid, text })
}

fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_header_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The first thing the sidecar would refuse in the form, with the same rules as its registry parser.
pub fn values_problem(v: &Values) -> Option<Problem> {
    if v.kind == McpKind::Stdio {
        if v.command.trim().is_empty() {
            return missing("Enter the command to run.");
        }
        let mut names: Vec<String> = Vec::new();
        for line in lines(&v.env) {
            let Some((name, _)) = line.split_once('=') else {
                return invalid(format!("\"{line}\" needs the form NAME=value."));
            };
            let name = name.trim();
            if !is_env_name(name) {
                return invalid(format!("\"{name}\" is not a valid environment variable name."));
            }
            if names.iter().any(|n| n == name) {
                return invalid(format!("{name} is listed twice in the environment."));
            }
            names.push(name.to_string());
        }
        let secrets = lines(&v.secret_env);
        for (ix, name) in secrets.iter().enumerate() {
            if !is_env_name(name) {
                return invalid(format!("\"{name}\" is not a valid environment variable name."));
            }
            if secrets[..ix].contains(name) {
                return invalid(format!("{name} is listed twice in the secret names."));
            }
            if names.contains(name) {
                return invalid(format!("{name} is in both the environment and the secret names."));
            }
        }
        return None;
    }
    let url = v.url.trim();
    if url.is_empty() {
        return missing("Enter the server's address.");
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    if rest.is_none_or(|r| r.is_empty() || r.starts_with('/')) || url.contains(char::is_whitespace) {
        return invalid("The address must be an http or https address.".into());
    }
    if v.auth == McpAuth::Token {
        let header = v.header.trim();
        if !header.is_empty() && !is_header_name(header) {
            return invalid(format!("\"{header}\" is not a valid header name."));
        }
    }
    None
}

/// Whether Save is enabled: a new server needs a valid name, any server valid values, and an
/// existing one a change.
pub fn can_save(is_new: bool, dirty: bool, name: Option<NameProblem>, values: Option<&Problem>) -> bool {
    values.is_none() && if is_new { name.is_none() } else { dirty }
}

/// The sign-in choices of a remote server, in the order of the form.
pub fn auth_choices() -> [(McpAuth, &'static str); 3] {
    [(McpAuth::None, "None"), (McpAuth::Browser, "Browser"), (McpAuth::Token, "Token in a header")]
}

pub fn kind_choices() -> [(McpKind, &'static str); 3] {
    [(McpKind::Http, "Remote \u{b7} HTTP"), (McpKind::Sse, "Remote \u{b7} SSE"), (McpKind::Stdio, "Local command")]
}

/// The icon of a sign-in choice.
pub fn auth_icon(auth: McpAuth) -> &'static str {
    match auth {
        McpAuth::None | McpAuth::Secret => "ban",
        McpAuth::Browser => "globe",
        McpAuth::Token => "key-round",
    }
}

/// The accounts that have a secret of the server and those that still lack it, for the tags under
/// the form: `(account, set)` in account order.
pub fn secret_status(server: &McpServer, key: &str) -> Vec<(String, bool)> {
    server.connections.iter().map(|c| (c.account.clone(), !c.missing_secrets.iter().any(|k| k == key))).collect()
}

/// The words under an entry of the import list after its type: what it carries and what the user does
/// after the import.
pub fn import_note(server: &McpImportServer) -> Option<String> {
    let keys = server.secret_keys.join(", ");
    match (server.kind, server.secret_keys.is_empty()) {
        (Some(McpKind::Stdio), true) => Some("no secrets".into()),
        (Some(McpKind::Stdio), false) => Some(format!("secrets: {keys} \u{b7} you set them per account")),
        (Some(_), false) => Some("token in a header \u{b7} you\u{2019}ll paste the token".into()),
        _ => None,
    }
}

/// The servers of a profile the list shows: the ones the registry does not have yet.
pub fn visible_servers(profile: &McpImportProfile) -> Vec<&McpImportServer> {
    profile.servers.iter().filter(|s| !s.exists).collect()
}

/// What an imported server looks like once the registry knows it: the glyph and the words after
/// "Imported \u{b7}". `None` for a server the registry does not list (yet).
pub fn import_outcome(server: Option<&McpServer>) -> (Status, String) {
    let Some(server) = server else { return (Status::Starting, "Imported \u{b7} checking".into()) };
    let by = |state: McpConnState| server.connections.iter().filter(|c| c.state == state).map(|c| c.account.as_str()).collect::<Vec<_>>();
    let join = |names: Vec<&str>| match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let (connected, login, unset, failing) = (by(McpConnState::Connected), by(McpConnState::NeedsLogin), by(McpConnState::NotSetUp), by(McpConnState::Failing));
    if !login.is_empty() {
        (Status::Held, format!("Imported \u{b7} needs sign-in on {}", join(login)))
    } else if !unset.is_empty() {
        (Status::Queued, format!("Imported \u{b7} not set up on {}: paste the secret", join(unset)))
    } else if !failing.is_empty() {
        (Status::Error, format!("Imported \u{b7} failing on {}", join(failing)))
    } else if !connected.is_empty() && connected.len() == server.connections.len() {
        (Status::Running, format!("Imported \u{b7} connected on {}", join(connected)))
    } else {
        (Status::Starting, "Imported \u{b7} checking".into())
    }
}

// ---- import ---------------------------------------------------------------------

/// A server of a profile the user can pick: it is not in the registry and has no problem.
pub fn selectable(server: &McpImportServer) -> bool {
    !server.exists && server.problem.is_none()
}

/// The pick list with `(account, name)` added, or removed when it is there.
pub fn toggled_pick(picked: &[(String, String)], account: &str, name: &str) -> Vec<(String, String)> {
    let key = (account.to_string(), name.to_string());
    if picked.contains(&key) {
        picked.iter().filter(|p| **p != key).cloned().collect()
    } else {
        let mut next = picked.to_vec();
        next.push(key);
        next
    }
}

/// One `mcp.import` per account that has picks: the names in the order the profile lists them. Picks
/// that are not selectable (or not in the list any more) are left out.
pub fn import_plan(profiles: &[McpImportProfile], picked: &[(String, String)]) -> Vec<(String, Vec<String>)> {
    profiles
        .iter()
        .filter_map(|profile| {
            let names: Vec<String> = profile
                .servers
                .iter()
                .filter(|s| selectable(s) && picked.iter().any(|(a, n)| *a == profile.account && *n == s.name))
                .map(|s| s.name.clone())
                .collect();
            (!names.is_empty()).then(|| (profile.account.clone(), names))
        })
        .collect()
}

pub fn picked_count(profiles: &[McpImportProfile], picked: &[(String, String)]) -> usize {
    import_plan(profiles, picked).iter().map(|(_, names)| names.len()).sum()
}

pub fn import_label(count: usize) -> String {
    format!("Import {count}")
}

/// True when no profile has a server to show.
pub fn no_servers(profiles: &[McpImportProfile]) -> bool {
    profiles.iter().all(|p| p.servers.is_empty())
}

/// The lines under the result of one `mcp.import` for what was skipped and why.
pub fn result_lines(result: &proto::McpImportResult) -> Vec<ResultLine> {
    result.skipped.iter().map(|s| ResultLine { text: format!("Skipped {}: {}", s.name, s.reason), skipped: true }).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultLine {
    pub text: String,
    pub skipped: bool,
}

// ---- state ----------------------------------------------------------------------

/// A request to the sidecar whose answer the Registry waits for.
#[derive(Clone, Debug)]
pub enum Call {
    Read { name: String },
    Write { name: String },
    Delete { name: String },
    ImportList,
    Import { account: String },
    /// `hold.skip` or `agent.stop` from a hold card.
    Hold { hold_id: String },
}

struct Loaded {
    name: String,
    read: McpRead,
}

/// Something the user asked for that closes the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leave {
    Close,
    Screen(Route),
}

struct Editor {
    /// The server being edited; the name box of a new one holds it until the first save.
    name: String,
    is_new: bool,
    scope: RoleScope,
    kind: McpKind,
    auth: McpAuth,
    /// The entry as loaded, normalized; the form has unsaved changes when it differs.
    base: McpServerInput,
    /// The version of the file the form loaded, sent as `baseUpdatedAt`; `None` for a new entry and a built-in one.
    base_updated_at: Option<String>,
    /// Set when the sidecar refused the save because the file changed.
    conflict: Option<String>,
    name_box: Option<Entity<InputState>>,
    url: Entity<InputState>,
    header: Entity<InputState>,
    prefix: Entity<InputState>,
    command: Entity<InputState>,
    /// The arguments of a local command, one chip each.
    args: Vec<String>,
    arg_input: Entity<InputState>,
    env: Entity<TextareaState>,
    /// The names of the secret environment values, one chip each.
    secret_env: Vec<String>,
    secret_input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

/// The two lists of chips of the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ListKind {
    Args,
    Secrets,
}

impl Editor {
    fn values(&self, cx: &App) -> Values {
        Values {
            kind: self.kind,
            auth: self.auth,
            url: self.url.read(cx).value().to_string(),
            header: self.header.read(cx).value().to_string(),
            prefix: self.prefix.read(cx).value().to_string(),
            command: self.command.read(cx).value().to_string(),
            args: lines_text(&self.args),
            env: self.env.read(cx).value().to_string(),
            secret_env: lines_text(&self.secret_env),
        }
    }

    fn input(&self, cx: &App) -> McpServerInput {
        build_input(&self.values(cx))
    }

    fn typed_name(&self, cx: &App) -> String {
        self.name_box.as_ref().map(|b| b.read(cx).value().trim().to_string()).unwrap_or_else(|| self.name.clone())
    }

    fn dirty(&self, cx: &App) -> bool {
        self.input(cx) != self.base
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Loading,
    Choose,
    Importing,
    Done,
}

struct Import {
    phase: Phase,
    profiles: Vec<McpImportProfile>,
    /// `(account, name)` of the ticked servers.
    picked: Vec<(String, String)>,
    scope: RoleScope,
    /// Imports whose answer has not arrived.
    waiting: usize,
    /// The names that were imported, for the result dialog.
    imported: Vec<String>,
    /// What was skipped, and what failed.
    lines: Vec<ResultLine>,
    error: Option<String>,
}

#[derive(Default)]
pub struct State {
    editor: Option<Editor>,
    /// The entry that arrived and waits for the next render to become a form.
    loaded: Option<Loaded>,
    /// The server whose `mcp.read` is on its way.
    reading: Option<String>,
    saving: bool,
    /// The last error of a save, shown above the form.
    error: Option<String>,
    leave: Option<Leave>,
    /// The server a "Remove" confirm is open for.
    confirm_remove: Option<String>,
    import: Option<Import>,
    /// Errors of the hold buttons, by hold id.
    hold_errors: HashMap<String, String>,
    pending: HashMap<u64, Call>,
}

impl State {
    /// Drops the errors of holds that are gone or resolved.
    pub fn retain_holds(&mut self, holds: &[proto::Hold]) {
        self.hold_errors.retain(|id, _| holds.iter().any(|h| h.id == *id && h.status == proto::HoldStatus::Open));
    }

    fn close_form(&mut self) {
        self.editor = None;
        self.loaded = None;
        self.reading = None;
        self.error = None;
        self.leave = None;
        self.saving = false;
    }
}

fn make_input(placeholder: &'static str, value: &str, window: &mut Window, cx: &mut Context<AppView>) -> Entity<InputState> {
    let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    entity.update(cx, |input, cx| input.set_value(value.to_string(), window, cx));
    entity
}

fn make_area(placeholder: &'static str, value: &str, window: &mut Window, cx: &mut Context<AppView>) -> Entity<TextareaState> {
    let entity = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
    entity.update(cx, |input, cx| input.set_value(value.to_string(), window, cx));
    entity
}

impl AppView {
    // ---- requests ----------------------------------------------------------------

    fn registry_request(&mut self, command: Command, call: Call) -> bool {
        match self.request(command) {
            Some(id) => {
                self.registry.pending.insert(id, call);
                true
            }
            None => false,
        }
    }

    pub(super) fn take_registry_call(&mut self, id: i64) -> Option<Call> {
        u64::try_from(id).ok().and_then(|id| self.registry.pending.remove(&id))
    }

    /// Names the target file defines, for the "taken" check.
    fn defined_in(&self, scope: RoleScope) -> Vec<&str> {
        let layer = match scope {
            RoleScope::Global => McpSource::Global,
            RoleScope::Project => McpSource::Project,
        };
        self.mcp.iter().filter(|s| s.layers.contains(&layer)).map(|s| s.name.as_str()).collect()
    }

    // ---- the form ----------------------------------------------------------------

    fn build_server_editor(&mut self, name: String, is_new: bool, scope: RoleScope, base: McpServerInput, updated_at: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Editor {
        let values = values_from(&base);
        let name_box = is_new.then(|| cx.new(|cx| InputState::new(window, cx).placeholder("name-with-dashes")));
        let url = make_input("https://example.com/mcp", &values.url, window, cx);
        let header = make_input(DEFAULT_HEADER, &values.header, window, cx);
        let prefix = make_input("Bearer ", &values.prefix, window, cx);
        let command = make_input("npx", &values.command, window, cx);
        let arg_input = make_input("Add an argument, e.g. -y", "", window, cx);
        let env = make_area("LOG_LEVEL=warn", &values.env, window, cx);
        let secret_input = make_input("Add a name, e.g. EXAMPLE_TOKEN", "", window, cx);
        let mut subs: Vec<Subscription> = [&url, &header, &prefix, &command, &arg_input, &secret_input].map(|e| text_input_sub(e, cx)).into();
        subs.push(textarea_sub(&env, cx));
        subs.push(cx.subscribe_in(&arg_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.add_list_item(ListKind::Args, window, cx);
            }
        }));
        subs.push(cx.subscribe_in(&secret_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.add_list_item(ListKind::Secrets, window, cx);
            }
        }));
        if let Some(name_box) = name_box.as_ref() {
            subs.push(text_input_sub(name_box, cx));
        }
        Editor {
            name,
            is_new,
            scope,
            kind: values.kind,
            auth: values.auth,
            base: normalized(&base),
            base_updated_at: updated_at,
            conflict: None,
            name_box,
            url,
            header,
            prefix,
            command,
            args: lines(&values.args),
            arg_input,
            env,
            secret_env: lines(&values.secret_env),
            secret_input,
            _subs: subs,
        }
    }

    /// "Add server": an empty form.
    pub(super) fn open_add_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.registry.editor.is_some() {
            return;
        }
        self.registry.import = None;
        self.registry.close_form();
        let base = build_input(&Values::default());
        let editor = self.build_server_editor(String::new(), true, RoleScope::Global, base, None, window, cx);
        self.registry.editor = Some(editor);
        cx.notify();
    }

    /// "Edit": reads the entry; the form opens when it arrives.
    pub(super) fn ask_edit(&mut self, name: String, cx: &mut Context<Self>) {
        if self.registry.reading.is_some() {
            return;
        }
        self.mcp_errors.remove(&(name.clone(), None));
        if self.registry_request(Command::McpRead { name: name.clone() }, Call::Read { name: name.clone() }) {
            self.registry.reading = Some(name);
        } else {
            self.mcp_errors.insert((name, None), "The sidecar is not running.".into());
        }
        cx.notify();
    }

    /// Makes the pane match what arrived: builds the form from an entry that was read.
    pub(super) fn sync_registry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(loaded) = self.registry.loaded.take() else { return };
        let scope = edit_scope(loaded.read.scope);
        self.registry.import = None;
        self.registry.close_form();
        let editor = self.build_server_editor(loaded.name, false, scope, loaded.read.server, loaded.read.updated_at, window, cx);
        self.registry.editor = Some(editor);
    }

    /// ⌘S on the Tool servers screen: saves the form when it holds changes.
    pub(super) fn registry_save_command(&mut self, cx: &mut Context<Self>) {
        if self.registry_unsaved(cx) {
            self.save_server(cx);
        }
    }

    pub(super) fn registry_unsaved(&self, cx: &App) -> bool {
        let Some(editor) = self.registry.editor.as_ref() else { return false };
        editor.dirty(cx) || (editor.is_new && !editor.typed_name(cx).is_empty())
    }

    /// Asks before another screen replaces the Registry while the form holds unsaved changes.
    /// Returns true when the screen may change at once.
    pub(super) fn registry_may_leave_for(&mut self, screen: Route, cx: &App) -> bool {
        if self.route != Route::Servers || screen == Route::Servers || !self.registry_unsaved(cx) {
            return true;
        }
        self.registry.leave = Some(Leave::Screen(screen));
        false
    }

    /// "Cancel": asks first when something would be lost.
    fn request_close_form(&mut self, cx: &mut Context<Self>) {
        if self.registry_unsaved(cx) {
            self.registry.leave = Some(Leave::Close);
        } else {
            self.registry.close_form();
        }
        cx.notify();
    }

    fn discard_server_form(&mut self, cx: &mut Context<Self>) {
        let leave = self.registry.leave.take();
        self.registry.close_form();
        if let Some(Leave::Screen(screen)) = leave {
            self.open_screen(screen, cx);
        }
        cx.notify();
    }

    fn keep_editing_server(&mut self, cx: &mut Context<Self>) {
        self.registry.leave = None;
        cx.notify();
    }

    fn change_editor(&mut self, change: impl FnOnce(&mut Editor), cx: &mut Context<Self>) {
        if let Some(editor) = self.registry.editor.as_mut() {
            change(editor);
        }
        cx.notify();
    }

    fn set_form_scope(&mut self, scope: RoleScope, cx: &mut Context<Self>) {
        self.change_editor(|e| if e.is_new { e.scope = scope }, cx);
    }

    fn set_form_kind(&mut self, kind: McpKind, cx: &mut Context<Self>) {
        self.change_editor(|e| e.kind = kind, cx);
    }

    fn set_form_auth(&mut self, auth: McpAuth, cx: &mut Context<Self>) {
        self.change_editor(|e| e.auth = auth, cx);
    }

    /// Takes what is typed in the box of a chip list as a new chip.
    fn add_list_item(&mut self, kind: ListKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.registry.editor.as_mut() else { return };
        let (input, list) = match kind {
            ListKind::Args => (editor.arg_input.clone(), &mut editor.args),
            ListKind::Secrets => (editor.secret_input.clone(), &mut editor.secret_env),
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        // An argument may repeat; a name of a secret may not.
        if kind == ListKind::Args || !list.contains(&text) {
            list.push(text);
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn remove_list_item(&mut self, kind: ListKind, ix: usize, cx: &mut Context<Self>) {
        self.change_editor(
            |e| {
                let list = if kind == ListKind::Args { &mut e.args } else { &mut e.secret_env };
                if ix < list.len() {
                    list.remove(ix);
                }
            },
            cx,
        );
    }

    /// Sends the form as `mcp.write`.
    fn send_server_write(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        let Some(editor) = self.registry.editor.as_ref().filter(|_| !self.registry.saving) else { return };
        let (name, scope, server) = (editor.typed_name(cx), editor.scope, editor.input(cx));
        self.registry.error = None;
        let command = Command::McpWrite { name: name.clone(), scope, server, base_updated_at: base };
        if self.registry_request(command, Call::Write { name }) {
            self.registry.saving = true;
        } else {
            self.registry.error = Some("The sidecar is not running.".into());
        }
        cx.notify();
    }

    pub(super) fn save_server(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.registry.editor.as_ref() else { return };
        if editor.is_new {
            let (name, scope) = (editor.typed_name(cx), editor.scope);
            if let Some(problem) = name_problem(&name, &self.defined_in(scope), scope) {
                self.registry.error = Some(problem.message().unwrap_or_else(|| "Enter a name for the server.".into()));
                cx.notify();
                return;
            }
        }
        if let Some(problem) = values_problem(&editor.values(cx)) {
            self.registry.error = Some(problem.text);
            cx.notify();
            return;
        }
        let base = editor.base_updated_at.clone();
        self.send_server_write(base, cx);
    }

    /// "Overwrite with mine": writes again, based on the version the other writer left.
    fn overwrite_server(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.registry.editor.as_mut() else { return };
        let base = editor.conflict.take();
        self.send_server_write(base, cx);
    }

    /// "Load the file's version": the form is dropped and the entry is read again.
    fn load_server_file(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.registry.editor.as_ref().filter(|e| !e.is_new).map(|e| e.name.clone()) else { return };
        self.registry.close_form();
        self.ask_edit(name, cx);
    }

    // ---- remove ------------------------------------------------------------------

    pub(super) fn ask_remove_server(&mut self, name: String, cx: &mut Context<Self>) {
        self.registry.confirm_remove = Some(name);
        cx.notify();
    }

    pub(super) fn cancel_remove_server(&mut self, cx: &mut Context<Self>) {
        self.registry.confirm_remove = None;
        cx.notify();
    }

    pub(super) fn remove_server(&mut self, name: String, scope: RoleScope, cx: &mut Context<Self>) {
        self.registry.confirm_remove = None;
        self.mcp_errors.remove(&(name.clone(), None));
        if !self.registry_request(Command::McpDelete { name: name.clone(), scope }, Call::Delete { name: name.clone() }) {
            self.mcp_errors.insert((name, None), "The sidecar is not running.".into());
        }
        cx.notify();
    }

    pub(super) fn confirm_remove_for(&self, name: &str) -> bool {
        self.registry.confirm_remove.as_deref() == Some(name)
    }

    pub(super) fn reading_server(&self, name: &str) -> bool {
        self.registry.reading.as_deref() == Some(name)
    }

    // ---- import ------------------------------------------------------------------

    pub(super) fn open_import(&mut self, cx: &mut Context<Self>) {
        if self.registry.import.is_some() {
            return;
        }
        self.registry.close_form();
        let mut import = Import { phase: Phase::Loading, profiles: Vec::new(), picked: Vec::new(), scope: RoleScope::Global, waiting: 0, imported: Vec::new(), lines: Vec::new(), error: None };
        if !self.registry_request(Command::McpImportList {}, Call::ImportList) {
            import.phase = Phase::Choose;
            import.error = Some("The sidecar is not running.".into());
        }
        self.registry.import = Some(import);
        cx.notify();
    }

    fn close_import(&mut self, cx: &mut Context<Self>) {
        self.registry.import = None;
        cx.notify();
    }

    fn change_import(&mut self, change: impl FnOnce(&mut Import), cx: &mut Context<Self>) {
        if let Some(import) = self.registry.import.as_mut().filter(|i| i.phase == Phase::Choose) {
            change(import);
        }
        cx.notify();
    }

    fn toggle_pick(&mut self, account: String, name: String, cx: &mut Context<Self>) {
        self.change_import(|i| i.picked = toggled_pick(&i.picked, &account, &name), cx);
    }

    fn set_import_scope(&mut self, scope: RoleScope, cx: &mut Context<Self>) {
        self.change_import(|i| i.scope = scope, cx);
    }

    fn run_import(&mut self, cx: &mut Context<Self>) {
        let Some(import) = self.registry.import.as_ref().filter(|i| i.phase == Phase::Choose) else { return };
        let plan = import_plan(&import.profiles, &import.picked);
        let scope = import.scope;
        if plan.is_empty() {
            return;
        }
        let mut sent = 0;
        let mut failed: Vec<ResultLine> = Vec::new();
        for (account, names) in plan {
            let command = Command::McpImport { account: account.clone(), names, scope };
            if self.registry_request(command, Call::Import { account: account.clone() }) {
                sent += 1;
            } else {
                failed.push(ResultLine { text: format!("Could not import from {account}: the sidecar is not running."), skipped: true });
            }
        }
        if let Some(import) = self.registry.import.as_mut() {
            import.waiting = sent;
            import.lines.extend(failed);
            import.phase = if sent == 0 { Phase::Done } else { Phase::Importing };
        }
        cx.notify();
    }

    // ---- holds -------------------------------------------------------------------

    fn hold_request(&mut self, hold_id: &str, command: Command, cx: &mut Context<Self>) {
        self.registry.hold_errors.remove(hold_id);
        if !self.registry_request(command, Call::Hold { hold_id: hold_id.to_string() }) {
            self.registry.hold_errors.insert(hold_id.to_string(), "The sidecar is not running.".into());
        }
        cx.notify();
    }

    /// "Start without it": the agent starts with the servers that are connected.
    pub(super) fn skip_hold(&mut self, hold_id: &str, agent_id: &str, cx: &mut Context<Self>) {
        self.hold_request(hold_id, Command::HoldSkip { agent_id: agent_id.to_string() }, cx);
    }

    /// "Cancel spawn": stops the held agent.
    pub(super) fn cancel_hold(&mut self, hold_id: &str, agent_id: &str, cx: &mut Context<Self>) {
        self.hold_request(hold_id, Command::AgentStop { agent_id: agent_id.to_string() }, cx);
    }

    /// The error of the last hold button, or of a failed connect, to show under the card.
    pub(super) fn hold_error(&self, hold: &proto::Hold) -> Option<String> {
        self.registry
            .hold_errors
            .get(&hold.id)
            .or_else(|| self.mcp_errors.get(&(hold.server.clone(), Some(hold.account.clone()))))
            .cloned()
    }

    // ---- answers -----------------------------------------------------------------

    pub(super) fn finish_registry_call(&mut self, call: Call, response: proto::Response) {
        let error = (!response.ok).then(|| response.error.clone().unwrap_or_else(|| "The request failed.".into()));
        match call {
            Call::Read { name } => {
                if self.registry.reading.as_deref() == Some(name.as_str()) {
                    self.registry.reading = None;
                }
                let read = match error {
                    Some(error) => Err(error),
                    None => serde_json::from_value::<McpRead>(response.result).map_err(|_| "The sidecar answered without the server's entry.".to_string()),
                };
                match read {
                    Ok(read) => self.registry.loaded = Some(Loaded { name, read }),
                    Err(error) => {
                        self.mcp_errors.insert((name, None), error);
                    }
                }
            }
            Call::Write { name } => {
                self.registry.saving = false;
                if let Some(error) = error {
                    self.registry.error = Some(error);
                    return;
                }
                // An answer that is not a result with a `conflict` field counts as saved.
                let conflict = serde_json::from_value::<proto::RoleWriteResult>(response.result).ok().and_then(|r| r.conflict);
                if let Some(conflict) = conflict {
                    if let Some(editor) = self.registry.editor.as_mut() {
                        editor.conflict = Some(conflict.updated_at);
                    }
                    return;
                }
                self.registry.close_form();
                self.mcp_selected = Some(name);
            }
            Call::Delete { name } => {
                if let Some(error) = error {
                    self.mcp_errors.insert((name, None), error);
                }
            }
            Call::ImportList => {
                let Some(import) = self.registry.import.as_mut() else { return };
                import.phase = Phase::Choose;
                match error {
                    Some(error) => import.error = Some(error),
                    None => match serde_json::from_value::<proto::McpImportList>(response.result) {
                        Ok(list) => import.profiles = list.profiles,
                        Err(e) => import.error = Some(format!("The sidecar's answer could not be read: {e}")),
                    },
                }
            }
            Call::Import { account } => {
                let Some(import) = self.registry.import.as_mut() else { return };
                match error {
                    Some(error) => import.lines.push(ResultLine { text: format!("Could not import from {account}: {error}"), skipped: true }),
                    None => match serde_json::from_value::<proto::McpImportResult>(response.result) {
                        Ok(result) => {
                            import.imported.extend(result.imported.iter().cloned());
                            import.lines.extend(result_lines(&result));
                        }
                        Err(_) => import.lines.push(ResultLine { text: format!("Could not read the answer for {account}."), skipped: true }),
                    },
                }
                import.waiting = import.waiting.saturating_sub(1);
                if import.waiting == 0 {
                    import.phase = Phase::Done;
                }
            }
            Call::Hold { hold_id } => {
                if let Some(error) = error {
                    self.registry.hold_errors.insert(hold_id, error);
                }
            }
        }
    }

    // ---- rendering: the form -----------------------------------------------------

    /// The notices above the form: the error of the last save and the "changed on disk" strip.
    fn render_form_notices(&self, editor: &Editor, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut items: Vec<AnyElement> = Vec::new();
        if let Some(error) = self.registry.error.clone() {
            items.push(
                Notice::new("mcp-form-error", NoticeKind::Error, error)
                    .on_dismiss(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.registry.error = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if editor.conflict.is_some() {
            let file = self.mcp.iter().find(|s| s.name == editor.name).map(|s| s.path.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| "The registry file".into());
            items.push(
                disk_changed_strip(
                    "mcp-disk",
                    file,
                    None,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.overwrite_server(cx)),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.load_server_file(cx)),
                    None,
                )
                .into_any_element(),
            );
        }
        items
    }

    /// One list of chips with its box and "Add" button: the arguments and the names of secrets.
    fn chip_list(&self, kind: ListKind, items: &[String], input: &Entity<InputState>, add_id: &'static str, extra: impl Fn(&str, &mut Context<Self>) -> Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let id = if kind == ListKind::Args { "mcp-arg" } else { "mcp-secret" };
        let chips: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let chip = removable_chip((id, ix), item.clone(), true, cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_list_item(kind, ix, cx)), cx);
                let tags = extra(item, cx);
                if tags.is_empty() {
                    chip.into_any_element()
                } else {
                    h_flex().gap(px(6.)).items_center().child(chip).children(tags).into_any_element()
                }
            })
            .collect();
        v_flex()
            .gap(px(6.))
            .child(h_flex().flex_wrap().gap(px(5.)).items_center().children(chips))
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_center()
                    .child(div().flex_1().min_w_0().max_w(px(320.)).child(TextField::new(input).mono(true)))
                    .child(Btn::new(add_id, "Add").kind(BtnKind::Ghost).icon("plus").on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.add_list_item(kind, window, cx)))),
            )
            .into_any_element()
    }

    /// "Token, per account": for each account whether the token is stored, and a masked box for the ones that lack it.
    fn render_token_rows(&self, editor: &Editor, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = tokens(cx);
        let server = self.mcp.iter().find(|s| s.name == editor.name).filter(|_| !editor.is_new && editor.auth == McpAuth::Token)?;
        let key = server.secret_keys.first()?.clone();
        let rows: Vec<AnyElement> = server
            .connections
            .iter()
            .map(|c| {
                let target = (server.name.clone(), c.account.clone(), key.clone());
                let missing = c.missing_secrets.contains(&key);
                let state: AnyElement = if missing {
                    let input = self.secret_inputs.get(&target).cloned();
                    let (name, account, key) = (target.0.clone(), target.1.clone(), target.2.clone());
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .when_some(input, |row, input| row.child(div().w(px(190.)).child(Input::new(&input).mask_toggle())))
                        .child(Btn::new(SharedString::from(format!("mcp-token-save-{}", c.account)), "Save token").size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.save_secret(&name, &account, &key, window, cx)
                        })))
                        .child(div().text_size(px(11.5)).text_color(t.red).child(format!("Required for {}", c.account)))
                        .into_any_element()
                } else {
                    tag("stored", TagKind::Success, Some("lock"), cx).into_any_element()
                };
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().w(px(70.)).flex_none().text_size(px(12.5)).text_color(t.tx).child(c.account.clone()))
                    .child(state)
                    .into_any_element()
            })
            .collect();
        (!rows.is_empty()).then(|| labeled("Token, per account \u{b7} stored in the macOS Keychain", v_flex().gap(px(6.)).children(rows), cx).into_any_element())
    }

    fn render_server_form(&self, editor: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let values = editor.values(cx);
        let name = editor.typed_name(cx);
        let taken = self.defined_in(editor.scope);
        let name_issue = editor.is_new.then(|| name_problem(&name, &taken, editor.scope)).flatten();
        let issue = values_problem(&values);
        let dirty = editor.dirty(cx);
        let saveable = !self.registry.saving && can_save(editor.is_new, dirty, name_issue, issue.as_ref());
        let remote = editor.kind != McpKind::Stdio;
        let hint = |text: &'static str| div().text_size(px(11.5)).text_color(t.mu).child(text);

        let kind_group = seg_group(
            kind_choices()
                .into_iter()
                .map(|(kind, label)| {
                    seg_item(SharedString::from(format!("mcp-kind-{label}")), label.into(), editor.kind == kind, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_form_kind(kind, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );
        let auth_group = seg_group(
            auth_choices()
                .into_iter()
                .map(|(auth, label)| {
                    radio_item(SharedString::from(format!("mcp-auth-{label}")), label, Some(auth_icon(auth)), editor.auth == auth, false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_form_auth(auth, cx)))
                        .into_any_element()
                })
                .collect(),
            cx,
        );

        let mut rows: Vec<AnyElement> = Vec::new();
        // Name and the file it is saved in. An existing server keeps its file, so it is named, not switched.
        let name_row = h_flex()
            .gap(px(12.))
            .items_end()
            .flex_wrap()
            .children(editor.name_box.as_ref().map(|b| {
                let field = TextField::new(b).label("Name").width(180.);
                match name_issue.and_then(NameProblem::message) {
                    Some(text) => field.error(text),
                    None => field,
                }
            }))
            .child(if editor.is_new {
                let view = cx.entity();
                // The switch carries its own "Saved in" label.
                scope_switch(
                    "mcp-form-scope",
                    if editor.scope == RoleScope::Global { SaveScope::Global } else { SaveScope::Project },
                    self.has_project,
                    move |scope, _, cx| {
                        let scope = if scope == SaveScope::Global { RoleScope::Global } else { RoleScope::Project };
                        view.update(cx, |this, cx| this.set_form_scope(scope, cx));
                    },
                    cx,
                )
                .into_any_element()
            } else {
                let (icon_name, text) = if editor.scope == RoleScope::Global { ("globe", "Global") } else { ("folder-open", "This project") };
                labeled("Saved in", tag(text, TagKind::Neutral, Some(icon_name), cx), cx).into_any_element()
            });
        rows.push(name_row.into_any_element());
        rows.push(labeled("Type", kind_group, cx).into_any_element());
        if remote {
            rows.push(TextField::new(&editor.url).label("Address").mono(true).into_any_element());
            rows.push(labeled("Sign-in", auth_group, cx).into_any_element());
            match editor.auth {
                McpAuth::Token => {
                    rows.push(
                        h_flex()
                            .gap(px(10.))
                            .items_end()
                            .flex_wrap()
                            .child(TextField::new(&editor.header).label("Header name").width(170.))
                            .child(TextField::new(&editor.prefix).label("Prefix").width(110.))
                            .into_any_element(),
                    );
                    rows.extend(self.render_token_rows(editor, cx));
                    rows.push(hint("You paste the token once per account in the server\u{2019}s details. It is stored in the macOS Keychain.").into_any_element());
                }
                McpAuth::Browser => rows.push(hint("You sign in once per account from the server\u{2019}s details after saving.").into_any_element()),
                _ => {}
            }
        } else {
            rows.push(TextField::new(&editor.command).label("Command").mono(true).into_any_element());
            rows.push(labeled("Arguments", self.chip_list(ListKind::Args, &editor.args, &editor.arg_input, "mcp-arg-add", |_, _| Vec::new(), cx), cx).into_any_element());
            rows.push(
                labeled(
                    "Environment values",
                    v_flex().gap(px(5.)).child(TextArea::new(&editor.env).mono(true).rows(3)).child(hint("NAME=value, one per line. Not for secrets.")),
                    cx,
                )
                .into_any_element(),
            );
            let server = self.mcp.iter().find(|s| s.name == editor.name).filter(|_| !editor.is_new).cloned();
            let status = move |key: &str, cx: &mut Context<Self>| -> Vec<AnyElement> {
                let Some(server) = server.as_ref() else { return Vec::new() };
                secret_status(server, key)
                    .into_iter()
                    .map(|(account, set)| {
                        if set {
                            tag(format!("set on {account}"), TagKind::Success, Some("lock"), cx).into_any_element()
                        } else {
                            tag(format!("not set on {account}"), TagKind::Amber, Some("lock"), cx).into_any_element()
                        }
                    })
                    .collect()
            };
            rows.push(
                labeled(
                    "Secret environment values \u{b7} names only here, values in the Keychain",
                    v_flex()
                        .gap(px(5.))
                        .child(self.chip_list(ListKind::Secrets, &editor.secret_env, &editor.secret_input, "mcp-secret-add", status, cx))
                        .child(hint("Set the values per account in the server\u{2019}s details after saving.")),
                    cx,
                )
                .into_any_element(),
            );
        }

        let title = if editor.is_new { "Add server".to_string() } else { format!("Edit {}", editor.name) };
        let shown_problem = issue.map(|p| (p.text, p.severity));
        let header = h_flex()
            .gap(px(8.))
            .items_center()
            .flex_wrap()
            .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(t.tx).child(title))
            .when(dirty || (editor.is_new && !name.is_empty()), |r| r.child(tag("Unsaved", TagKind::Amber, None, cx)))
            .when(!editor.is_new && editor.scope == RoleScope::Global && editor.base_updated_at.is_none(), |r| {
                r.child(div().text_size(px(11.5)).text_color(t.mu).child(builtin_note()))
            })
            .child(div().flex_1())
            .child(Btn::new("mcp-form-cancel", "Cancel").size(BtnSize::Small).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.request_close_form(cx))))
            .child(
                Btn::new("mcp-form-save", "Save")
                    .kind(BtnKind::Primary)
                    .size(BtnSize::Small)
                    .key("\u{2318}S")
                    .disabled(!saveable)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_server(cx))),
            );
        v_flex()
            .gap(px(12.))
            .children(self.render_form_notices(editor, cx))
            .child(card(cx).px(px(18.)).py(px(16.)).child(v_flex().gap(px(12.)).child(header).children(rows).when_some(shown_problem, |c, (text, severity)| {
                c.child(div().text_size(px(11.5)).text_color(if severity == Severity::Invalid { t.red } else { t.mu }).child(text))
            })))
            .into_any_element()
    }

    pub(super) fn render_registry_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.registry.editor.as_ref()?;
        Some(self.render_server_form(editor, cx))
    }

    /// The confirmation over the screen when the form is closed with changes in it.
    pub(super) fn render_registry_leave(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.registry.editor.as_ref()?;
        self.registry.leave?;
        let body = if editor.is_new { "The new server is not saved yet. Closing the form drops what you typed." } else { "The changes to this server are not saved. Closing the form drops them and keeps the file as it is." };
        let dialog = confirmation(
            ConfirmTone::Unsaved,
            discard_prompt(&editor.name),
            body,
            vec![
                Btn::new("mcp-form-keep", "Keep editing").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.keep_editing_server(cx))).into_any_element(),
                Btn::new("mcp-form-discard", "Discard changes")
                    .kind(BtnKind::ConfirmDestructive)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.discard_server_form(cx)))
                    .into_any_element(),
            ],
            cx,
        );
        Some(modal("mcp-leave-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.keep_editing_server(cx)), cx).into_any_element())
    }

    /// "Open" of an imported server: the import closes and the server is shown.
    fn open_imported(&mut self, name: String, cx: &mut Context<Self>) {
        self.registry.import = None;
        self.mcp_selected = Some(name);
        cx.notify();
    }

    // ---- rendering: the import dialogs -------------------------------------------

    /// The frame of an import dialog: 480 wide, title and sentence on top.
    fn import_frame(title: &str, text: &str, width: f32, cx: &App) -> Div {
        let t = tokens(cx);
        v_flex()
            .w(px(width))
            .max_h(px(620.))
            .rounded(px(14.))
            .border_1()
            .border_color(t.line2)
            .bg(t.s1)
            .child(
                v_flex()
                    .gap(px(3.))
                    .px(px(18.))
                    .pt(px(16.))
                    .pb(px(10.))
                    .child(div().text_size(px(14.5)).font_weight(FontWeight::BOLD).text_color(t.tx).child(title.to_string()))
                    .child(div().text_size(px(12.5)).text_color(t.tx2).child(text.to_string())),
            )
    }

    /// The import of servers from the Claude profiles, as a dialog over the list; after the import, the result.
    pub(super) fn render_registry_import(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let import = self.registry.import.as_ref()?;
        let t = tokens(cx);
        let count = picked_count(&import.profiles, &import.picked);

        let dialog: Div = match import.phase {
            Phase::Importing | Phase::Done => {
                let done = import.phase == Phase::Done;
                let title = match import.imported.len() {
                    1 => "Imported 1 server".to_string(),
                    n => format!("Imported {n} servers"),
                };
                let rows: Vec<AnyElement> = import
                    .imported
                    .iter()
                    .enumerate()
                    .map(|(ix, name)| {
                        let (status, text) = import_outcome(self.mcp.iter().find(|s| &s.name == name));
                        let open = name.clone();
                        h_flex()
                            .gap(px(10.))
                            .items_center()
                            .h(px(40.))
                            .child(glyph(status, 14., cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(name.clone()))
                                    .child(div().truncate().text_size(px(11.5)).text_color(t.mu).child(text)),
                            )
                            .child(Btn::new(("mcp-imported-open", ix), "Open").kind(BtnKind::Ghost).size(BtnSize::Small).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_imported(open.clone(), cx))))
                            .into_any_element()
                    })
                    .collect();
                let notes = import.lines.iter().map(|line| div().text_size(px(12.)).text_color(if line.skipped { t.mu } else { t.tx }).child(line.text.clone()));
                Self::import_frame(&title, "Each server is checked on every account. Tokens and secret values are stored in the macOS Keychain, never in a file.", 440., cx)
                    .child(v_flex().gap(px(2.)).px(px(18.)).py(px(6.)).children(rows).children(notes))
                    .when(!done, |d| d.child(div().px(px(18.)).pb(px(10.)).text_size(px(12.)).text_color(t.mu).child("Importing\u{2026}")))
                    .child(
                        h_flex()
                            .justify_end()
                            .px(px(18.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(t.line)
                            .child(Btn::new("mcp-import-done", "Done").kind(BtnKind::Primary).disabled(!done).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_import(cx)))),
                    )
            }
            Phase::Loading | Phase::Choose => {
                let view = cx.entity();
                let body: AnyElement = if import.phase == Phase::Loading {
                    div().px(px(18.)).py(px(12.)).text_size(px(12.5)).text_color(t.mu).child("Reading your profiles\u{2026}").into_any_element()
                } else if let Some(error) = import.error.clone() {
                    div().px(px(18.)).py(px(12.)).text_size(px(12.5)).text_color(t.red).child(error).into_any_element()
                } else if no_servers(&import.profiles) {
                    div().px(px(18.)).py(px(12.)).text_size(px(12.5)).text_color(t.mu).child("No tool servers found in your profiles.").into_any_element()
                } else {
                    let mut ix = 0usize;
                    let groups: Vec<AnyElement> = import
                        .profiles
                        .iter()
                        .map(|profile| {
                            let shown = visible_servers(profile);
                            let rows: Vec<AnyElement> = shown
                                .into_iter()
                                .map(|server| {
                                    ix += 1;
                                    let on = import.picked.iter().any(|(a, n)| *a == profile.account && *n == server.name);
                                    let can = selectable(server);
                                    let (account, name) = (profile.account.clone(), server.name.clone());
                                    let view = view.clone();
                                    let kind = server.kind.map(super::registry::kind_label);
                                    let sub: Vec<String> = kind.map(str::to_string).into_iter().chain(match &server.problem {
                                        Some(problem) => Some(format!("Can\u{2019}t import: {problem}")),
                                        None => import_note(server),
                                    }).collect();
                                    h_flex()
                                        .gap(px(10.))
                                        .items_start()
                                        .py(px(6.))
                                        .child(
                                            div().mt(px(1.)).child(
                                                Checkbox::new(("mcp-import-pick", ix), if on { CheckState::On } else { CheckState::Off }).disabled(!can).on_click(move |_, _, cx| {
                                                    view.update(cx, |this, cx| this.toggle_pick(account.clone(), name.clone(), cx));
                                                }),
                                            ),
                                        )
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(px(1.))
                                                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(if can { t.tx } else { t.mu }).child(server.name.clone()))
                                                .child(div().text_size(px(11.5)).text_color(t.mu).child(sub.join(" \u{b7} ")))
                                                .child(div().min_w_0().truncate().text_size(px(11.)).font_family(mono_font(cx)).text_color(t.fa).child(server.address.clone())),
                                        )
                                        .into_any_element()
                                })
                                .collect();
                            v_flex()
                                .gap(px(2.))
                                .child(div().text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(t.mu).child(format!("{} \u{b7} profile", profile.account)))
                                .when(rows.is_empty(), |c| c.child(div().text_size(px(12.)).text_color(t.mu).child("Nothing new in this profile.")))
                                .children(rows)
                                .into_any_element()
                        })
                        .collect();
                    div().id("mcp-import-scroll").max_h(px(380.)).overflow_y_scroll().child(v_flex().gap(px(10.)).px(px(18.)).py(px(8.)).children(groups)).into_any_element()
                };
                let scope = if import.scope == RoleScope::Global { SaveScope::Global } else { SaveScope::Project };
                let scope_view = cx.entity();
                Self::import_frame("Import from Claude profiles", "Servers found in each account\u{2019}s Claude configuration. Servers you already added are hidden.", 480., cx)
                    .child(body)
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .items_center()
                            .px(px(18.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(t.line)
                            .child(scope_switch(
                                "mcp-import-scope",
                                scope,
                                self.has_project,
                                move |scope, _, cx| {
                                    let scope = if scope == SaveScope::Global { RoleScope::Global } else { RoleScope::Project };
                                    scope_view.update(cx, |this, cx| this.set_import_scope(scope, cx));
                                },
                                cx,
                            ))
                            .child(div().flex_1())
                            .child(div().text_size(px(12.)).text_color(t.mu).child(format!("{count} selected")))
                            .child(Btn::new("mcp-import-cancel", "Cancel").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_import(cx))))
                            .child(
                                Btn::new("mcp-import-run", import_label(count))
                                    .kind(BtnKind::Primary)
                                    .disabled(count == 0)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_import(cx))),
                            ),
                    )
            }
        };
        Some(modal("mcp-import-scrim", dialog, cx.listener(|this, _: &ClickEvent, _, cx| this.close_import(cx)), cx).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NameProblem, Problem, Severity, Values, auth_choices, auth_icon, build_input, import_note, import_outcome, secret_status, visible_servers, builtin_note, can_save, discard_prompt, edit_scope, env_entries, env_text, import_label, import_plan,
        kind_choices, name_problem, no_servers, normalized, overrides_text, picked_count, remove_prompt, remove_scope, result_lines, scope_words, selectable,
        toggled_pick, values_from, values_problem,
    };
    use crate::ui::glyph::Status;
    use core::prelude::v1::test;
    use metal_protocol::{McpAuth, McpConnState, McpConnection, McpImportProfile, McpImportResult, McpImportServer, McpImportSkipped, McpKind, McpServer, McpServerInput, McpSource, RoleScope};
    use std::collections::BTreeMap;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn stdio() -> Values {
        Values { kind: McpKind::Stdio, command: " npx ".into(), args: "-y\n  example-mcp@1.2.3 \n\n".into(), env: "LOG_LEVEL=warn\nMODE = fast".into(), secret_env: "EXAMPLE_TOKEN\n".into(), ..Values::default() }
    }

    #[test]
    fn labels_and_prompts() {
        assert_eq!(scope_words(RoleScope::Global), "the global registry");
        assert_eq!(remove_prompt("x", RoleScope::Global), "Remove x from the global registry?");
        assert_eq!(remove_prompt("x", RoleScope::Project), "Remove x from this project?");
        assert_eq!(discard_prompt("x"), "Discard your changes to x?");
        assert_eq!(discard_prompt(""), "Discard the new server?");
        assert_eq!(builtin_note(), "Built-in. Saving writes a copy to your global registry.");
        assert_eq!(kind_choices().map(|c| c.1), ["Remote \u{b7} HTTP", "Remote \u{b7} SSE", "Local command"]);
        assert_eq!(auth_choices().map(|c| c.1), ["None", "Browser", "Token in a header"]);
    }

    #[test]
    fn a_server_names_what_it_overrides() {
        assert_eq!(overrides_text(&[McpSource::Global]), None);
        assert_eq!(overrides_text(&[]), None);
        assert_eq!(overrides_text(&[McpSource::Builtin, McpSource::Global]).as_deref(), Some("Overrides: Built-in"));
        assert_eq!(overrides_text(&[McpSource::Builtin, McpSource::Global, McpSource::Project]).as_deref(), Some("Overrides: Built-in, Global"));
    }

    #[test]
    fn remove_and_edit_follow_the_layer_in_source() {
        assert_eq!(remove_scope(McpSource::Builtin), None);
        assert_eq!(remove_scope(McpSource::Global), Some(RoleScope::Global));
        assert_eq!(remove_scope(McpSource::Project), Some(RoleScope::Project));
        // A built-in server is edited by writing a copy to the global file.
        assert_eq!(edit_scope(McpSource::Builtin), RoleScope::Global);
        assert_eq!(edit_scope(McpSource::Global), RoleScope::Global);
        assert_eq!(edit_scope(McpSource::Project), RoleScope::Project);
    }

    #[test]
    fn names_follow_the_registry_rule() {
        let g = RoleScope::Global;
        assert_eq!(name_problem("", &[], g), Some(NameProblem::Empty));
        assert_eq!(name_problem("github", &[], g), None);
        assert_eq!(name_problem("Issue-Tracker2", &[], g), None);
        assert_eq!(name_problem("1x", &[], g), Some(NameProblem::Start));
        assert_eq!(name_problem("-x", &[], g), Some(NameProblem::Start));
        assert_eq!(name_problem("my server", &[], g), Some(NameProblem::Chars));
        assert_eq!(name_problem("a_b", &[], g), Some(NameProblem::Chars));
        assert_eq!(name_problem("\u{e9}x", &[], g), Some(NameProblem::Chars));
        assert_eq!(name_problem("metal", &[], g), Some(NameProblem::Reserved));
        assert_eq!(name_problem("github", &["github"], g), Some(NameProblem::Taken(g)));
        assert_eq!(NameProblem::Empty.message(), None);
        assert_eq!(NameProblem::Taken(RoleScope::Project).message().as_deref(), Some("This project has a server with this name already. Edit that one instead."));
        assert!(NameProblem::Reserved.message().unwrap().contains("reserved"));
    }

    #[test]
    fn a_local_command_builds_trimmed_lists_and_a_map() {
        let input = build_input(&stdio());
        assert_eq!(input.kind, McpKind::Stdio);
        assert_eq!((input.url, input.header, input.header_prefix), (None, None, None));
        assert_eq!(input.auth, McpAuth::None);
        assert_eq!(input.command.as_deref(), Some("npx"));
        assert_eq!(input.args, strings(&["-y", "example-mcp@1.2.3"]));
        assert_eq!(input.env, BTreeMap::from([("LOG_LEVEL".to_string(), "warn".to_string()), ("MODE".to_string(), " fast".to_string())]));
        assert_eq!(input.secret_env, strings(&["EXAMPLE_TOKEN"]));
    }

    #[test]
    fn a_remote_server_drops_the_local_fields_and_the_other_way_round() {
        let mut v = stdio();
        v.kind = McpKind::Http;
        v.url = " https://tracker.example.dev/mcp ".into();
        v.auth = McpAuth::Browser;
        let input = build_input(&v);
        assert_eq!((input.url.as_deref(), input.auth), (Some("https://tracker.example.dev/mcp"), McpAuth::Browser));
        assert_eq!((input.command, input.args, input.env, input.secret_env), (None, vec![], BTreeMap::new(), vec![]));
        assert_eq!((input.header, input.header_prefix), (None, None));
        // The token fields only count for a token.
        v.auth = McpAuth::Token;
        v.header = " X-Api-Key ".into();
        v.prefix = String::new();
        let input = build_input(&v);
        assert_eq!((input.header.as_deref(), input.header_prefix.as_deref()), (Some("X-Api-Key"), Some("")));
        // An empty header name means the default.
        v.header = "  ".into();
        assert_eq!(build_input(&v).header.as_deref(), Some("Authorization"));
        // A local command ignores the remote fields.
        let mut local = stdio();
        local.url = "https://x.dev".into();
        local.auth = McpAuth::Token;
        assert_eq!(build_input(&local).url, None);
    }

    #[test]
    fn the_form_built_from_an_entry_builds_the_entry_again() {
        let fixture: McpServerInput = serde_json::from_str(
            r#"{ "type": "http", "url": "https://tracker.example.dev/mcp", "auth": "token", "header": "Authorization",
                 "headerPrefix": "Bearer ", "command": null, "args": [], "env": {}, "secretEnv": [] }"#,
        )
        .unwrap();
        assert_eq!(build_input(&values_from(&fixture)), fixture);
        assert_eq!(normalized(&fixture), fixture);
        let local = build_input(&stdio());
        assert_eq!(build_input(&values_from(&local)), local);
        // A sparse token entry gets the defaults, on both sides of the comparison.
        let mut sparse = fixture.clone();
        sparse.header = None;
        sparse.header_prefix = None;
        assert_eq!(normalized(&sparse), fixture);
    }

    #[test]
    fn env_lines_split_at_the_first_equals_sign() {
        assert_eq!(env_entries("A=1\nB=x=y\nnoequals\n=empty\n\n"), vec![("A".to_string(), "1".to_string()), ("B".to_string(), "x=y".to_string())]);
        assert_eq!(env_text(&BTreeMap::from([("A".to_string(), "1".to_string()), ("B".to_string(), "2".to_string())])), "A=1\nB=2");
    }

    fn problem(v: &Values) -> Option<(Severity, String)> {
        values_problem(v).map(|Problem { severity, text }| (severity, text))
    }

    #[test]
    fn remote_values_are_checked_like_the_registry_parser() {
        let mut v = Values::default();
        assert_eq!(problem(&v).map(|p| p.0), Some(Severity::Missing));
        v.url = "ftp://x.dev".into();
        assert_eq!(problem(&v).map(|p| p.0), Some(Severity::Invalid));
        v.url = "https://".into();
        assert!(problem(&v).is_some());
        v.url = "https://a b.dev".into();
        assert!(problem(&v).is_some());
        v.url = "HTTPS://x.dev/mcp".into();
        assert_eq!(problem(&v), None);
        v.auth = McpAuth::Token;
        v.header = "Bad Header".into();
        assert!(problem(&v).unwrap().1.contains("not a valid header name"));
        v.header = "X-Api-Key".into();
        assert_eq!(problem(&v), None);
        // A header typed for a server without a token does not matter.
        v.auth = McpAuth::Browser;
        v.header = "Bad Header".into();
        assert_eq!(problem(&v), None);
    }

    #[test]
    fn local_values_are_checked_like_the_registry_parser() {
        let mut v = stdio();
        assert_eq!(problem(&v), None);
        v.command = " ".into();
        assert_eq!(problem(&v).map(|p| p.0), Some(Severity::Missing));
        v.command = "npx".into();
        v.env = "NOEQUALS".into();
        assert!(problem(&v).unwrap().1.contains("NAME=value"));
        v.env = "1BAD=x".into();
        assert!(problem(&v).unwrap().1.contains("not a valid environment variable name"));
        v.env = "A=1\nA=2".into();
        assert!(problem(&v).unwrap().1.contains("twice"));
        v.env = "A=1".into();
        v.secret_env = "A".into();
        assert!(problem(&v).unwrap().1.contains("both"));
        v.secret_env = "B\nB".into();
        assert!(problem(&v).unwrap().1.contains("twice"));
        v.secret_env = "bad-name".into();
        assert!(problem(&v).is_some());
        v.secret_env = "B".into();
        assert_eq!(problem(&v), None);
    }

    #[test]
    fn save_needs_valid_values_and_a_name_or_a_change() {
        let bad = Problem { severity: Severity::Invalid, text: "x".into() };
        assert!(can_save(true, false, None, None));
        assert!(!can_save(true, true, Some(NameProblem::Empty), None));
        assert!(!can_save(true, true, None, Some(&bad)));
        assert!(!can_save(false, false, None, None));
        assert!(can_save(false, true, None, None));
        assert!(!can_save(false, true, None, Some(&bad)));
    }

    fn server(name: &str, exists: bool, problem: Option<&str>, keys: &[&str]) -> McpImportServer {
        McpImportServer { name: name.into(), kind: Some(McpKind::Stdio), address: "npx x".into(), secret_keys: strings(keys), exists, problem: problem.map(str::to_string) }
    }

    fn profiles() -> Vec<McpImportProfile> {
        vec![
            McpImportProfile {
                account: "personal".into(),
                servers: vec![server("a", false, None, &["TOKEN", "KEY"]), server("b", true, None, &[]), server("c", false, Some("bad"), &[]), server("d", false, None, &[])],
            },
            McpImportProfile { account: "work".into(), servers: vec![server("a", false, None, &[])] },
            McpImportProfile { account: "empty".into(), servers: vec![] },
        ]
    }

    fn pick(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, n)| (a.to_string(), n.to_string())).collect()
    }

    #[test]
    fn only_servers_without_a_clash_or_a_problem_can_be_picked() {
        let all = profiles();
        let s = &all[0].servers;
        assert_eq!([selectable(&s[0]), selectable(&s[1]), selectable(&s[2]), selectable(&s[3])], [true, false, false, true]);
    }

    #[test]
    fn picks_toggle_and_become_one_import_per_account() {
        let all = profiles();
        let mut picked = toggled_pick(&[], "personal", "d");
        picked = toggled_pick(&picked, "personal", "a");
        picked = toggled_pick(&picked, "work", "a");
        // Not selectable, or not in the list: left out.
        picked = toggled_pick(&picked, "personal", "b");
        picked = toggled_pick(&picked, "personal", "c");
        picked = toggled_pick(&picked, "personal", "gone");
        assert_eq!(
            import_plan(&all, &picked),
            vec![("personal".to_string(), strings(&["a", "d"])), ("work".to_string(), strings(&["a"]))]
        );
        assert_eq!(picked_count(&all, &picked), 3);
        let picked = toggled_pick(&picked, "personal", "a");
        assert_eq!(import_plan(&all, &picked), vec![("personal".to_string(), strings(&["d"])), ("work".to_string(), strings(&["a"]))]);
        assert!(import_plan(&all, &[]).is_empty());
        // The same name in two profiles is picked per account.
        assert_eq!(toggled_pick(&pick(&[("work", "a")]), "personal", "a"), pick(&[("work", "a"), ("personal", "a")]));
    }

    #[test]
    fn the_import_button_counts_and_empty_profiles_say_so() {
        assert_eq!(import_label(0), "Import 0");
        assert_eq!(import_label(3), "Import 3");
        assert!(!no_servers(&profiles()));
        assert!(no_servers(&[McpImportProfile { account: "x".into(), servers: vec![] }]));
        assert!(no_servers(&[]));
    }

    #[test]
    fn result_lines_name_what_was_imported_and_what_was_skipped() {
        let lines = result_lines(&McpImportResult {
            imported: strings(&["example-local"]),
            skipped: vec![McpImportSkipped { name: "x".into(), reason: "already there".into() }],
        });
        // What was imported has its own rows in the dialog; only skipped entries stay as lines.
        assert_eq!(lines.iter().map(|l| (l.text.as_str(), l.skipped)).collect::<Vec<_>>(), [("Skipped x: already there", true)]);
    }

    fn import_server(kind: Option<McpKind>, keys: &[&str]) -> McpImportServer {
        McpImportServer { name: "s".into(), kind, address: "a".into(), secret_keys: strings(keys), exists: false, problem: None }
    }

    #[test]
    fn an_import_entry_says_what_the_user_does_after() {
        assert_eq!(import_note(&import_server(Some(McpKind::Stdio), &[])).as_deref(), Some("no secrets"));
        assert_eq!(import_note(&import_server(Some(McpKind::Stdio), &["A", "B"])).as_deref(), Some("secrets: A, B \u{b7} you set them per account"));
        assert_eq!(import_note(&import_server(Some(McpKind::Http), &["Authorization"])).as_deref(), Some("token in a header \u{b7} you\u{2019}ll paste the token"));
        assert_eq!(import_note(&import_server(Some(McpKind::Http), &[])), None);
        assert_eq!(import_note(&import_server(None, &[])), None);
    }

    #[test]
    fn servers_already_in_the_registry_are_hidden_from_the_import_list() {
        let mut have = import_server(Some(McpKind::Http), &[]);
        have.name = "figma".into();
        have.exists = true;
        let mut fresh = import_server(Some(McpKind::Stdio), &[]);
        fresh.name = "datadog".into();
        let profile = McpImportProfile { account: "personal".into(), servers: vec![have, fresh] };
        assert_eq!(visible_servers(&profile).iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["datadog"]);
    }

    fn registry_server(connections: Vec<McpConnection>) -> McpServer {
        McpServer {
            name: "figma".into(),
            source: McpSource::Global,
            kind: McpKind::Http,
            address: "https://x".into(),
            auth: McpAuth::Browser,
            secret_keys: vec!["PGPASSWORD".into()],
            tools: vec![],
            used_by: vec![],
            connections,
            layers: vec![McpSource::Global],
            path: String::new(),
        }
    }

    fn conn(account: &str, state: McpConnState, missing: &[&str]) -> McpConnection {
        McpConnection { account: account.into(), state, detail: None, checked_at: None, missing_secrets: strings(missing) }
    }

    #[test]
    fn an_imported_server_reads_as_connected_waiting_for_sign_in_or_missing_a_secret() {
        use McpConnState::*;
        assert_eq!(import_outcome(None), (Status::Starting, "Imported \u{b7} checking".to_string()));
        let all = registry_server(vec![conn("personal", Connected, &[]), conn("work", Connected, &[])]);
        assert_eq!(import_outcome(Some(&all)), (Status::Running, "Imported \u{b7} connected on personal and work".to_string()));
        let login = registry_server(vec![conn("personal", NeedsLogin, &[]), conn("work", Connected, &[])]);
        assert_eq!(import_outcome(Some(&login)), (Status::Held, "Imported \u{b7} needs sign-in on personal".to_string()));
        let unset = registry_server(vec![conn("personal", Connected, &[]), conn("work", NotSetUp, &["PGPASSWORD"])]);
        assert_eq!(import_outcome(Some(&unset)), (Status::Queued, "Imported \u{b7} not set up on work: paste the secret".to_string()));
        let failing = registry_server(vec![conn("work", Failing, &[])]);
        assert_eq!(import_outcome(Some(&failing)).0, Status::Error);
        let checking = registry_server(vec![conn("work", Checking, &[])]);
        assert_eq!(import_outcome(Some(&checking)).0, Status::Starting);
        let three = registry_server(vec![conn("a", NeedsLogin, &[]), conn("b", NeedsLogin, &[]), conn("c", NeedsLogin, &[])]);
        assert_eq!(import_outcome(Some(&three)).1, "Imported \u{b7} needs sign-in on a, b and c");
    }

    #[test]
    fn secret_presence_is_read_per_account() {
        let server = registry_server(vec![conn("personal", McpConnState::Connected, &[]), conn("work", McpConnState::NotSetUp, &["PGPASSWORD"])]);
        assert_eq!(secret_status(&server, "PGPASSWORD"), vec![("personal".to_string(), true), ("work".to_string(), false)]);
        assert!(secret_status(&registry_server(vec![]), "X").is_empty());
        assert_eq!([McpAuth::None, McpAuth::Browser, McpAuth::Token, McpAuth::Secret].map(auth_icon), ["ban", "globe", "key-round", "ban"]);
    }
}
