//! What the palette does with a query: folding, scoring, grouping, the footer. Pure, no window.
//!
//! The ranking is the one of design/redesign/spec/round3.md 4f. The query is folded (lower case, no
//! accents) and split on whitespace; every word must match the item, in its title or in one of its
//! secondary fields, otherwise the item is dropped. A word scores 100 against a field that is equal
//! to it, 80 when the field starts with it, 65 when a word of the field starts with it, 45 when the
//! field contains it and 20 when its letters occur in order in a short title; a secondary field
//! counts 0.6 of that. The item's score is the mean of the best score of each word, plus bonuses.

use std::collections::HashMap;

use metal_protocol as proto;

use super::super::shell::Route;
use crate::ui::glyph::Status;

/// A group of results; its position is the order the palette lists them in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Group {
    Recent,
    GoTo,
    Agents,
    Activity,
    Notes,
    Tasks,
    Workflows,
    Roles,
    Servers,
    CodeSettings,
    /// A typed query that names an area ("usage") finds it here, after the content groups.
    Areas,
    // The groups of command mode.
    CmdGoTo,
    CmdPanels,
    CmdAgents,
    CmdNeeds,
    CmdWorkflows,
    CmdAccounts,
    CmdTasks,
    CmdTools,
    CmdCode,
    CmdUsage,
    CmdEditing,
    CmdApp,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Recent => "Recent",
            Group::GoTo | Group::CmdGoTo | Group::Areas => "Go to",
            Group::Agents | Group::CmdAgents => "Agents",
            Group::Activity => "Activity",
            Group::Notes => "Notes and artifacts",
            Group::Tasks | Group::CmdTasks => "Tasks",
            Group::Workflows | Group::CmdWorkflows => "Workflows and runs",
            Group::Roles => "Roles",
            Group::Servers => "Tool servers",
            Group::CodeSettings | Group::CmdCode => "Code and settings",
            Group::CmdPanels => "Panels",
            Group::CmdNeeds => "Needs you",
            Group::CmdAccounts => "Accounts",
            Group::CmdTools => "Tool servers and roles",
            Group::CmdUsage => "Usage",
            Group::CmdEditing => "Editing",
            Group::CmdApp => "App",
        }
    }
}

/// The picture at the left of a row: a Lucide icon, or the status glyph of an agent, run or server.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum IconSpec {
    Icon(&'static str),
    Status(Status),
}

/// What opening a result does. Commands carry their own action (`commands.rs`).
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Agent(String),
    /// An activity hit: the agent whose transcript it is, and the line.
    Activity { agent_id: String, seq: i64 },
    /// A message hit: the Timeline filtered to the message.
    Message { seq: i64 },
    Note { scope: proto::NoteScope, role: Option<String>, path: String },
    Artifact(String),
    Task(u64),
    Workflow(String),
    Run(String),
    Role(String),
    Server(String),
    Branch(String),
    Setting(crate::view::settings::SettingsTab),
    Go(Route),
    Command(super::commands::Cmd),
}

/// One thing the palette can find.
#[derive(Clone, Debug)]
pub struct Item {
    pub group: Group,
    /// Unique within the whole list; the selection is tracked by it.
    pub key: String,
    pub title: String,
    /// What else a word may match (searched, 0.6 of a title).
    pub secondary: Vec<String>,
    /// The grey text after the title.
    pub detail: String,
    pub icon: IconSpec,
    /// Epoch seconds of its last change, for the recency tie-break and the one hour bonus.
    pub time: Option<i64>,
    /// The key cap at the right.
    pub keys: Option<String>,
    pub action: Action,
    /// An open agent; a live one outranks a finished one with the same text.
    pub open: bool,
    /// An agent that waits for the user.
    pub waiting: bool,
    /// In Recent.
    pub recent: bool,
    /// Shown grey with this reason; it does not run.
    pub disabled: Option<String>,
    /// A hit that the sidecar found in stored text: it is not matched again here.
    pub remote: bool,
    /// What a Recent row says after the title: "agent · needs approval".
    pub recent_detail: Option<String>,
}

impl Item {
    pub fn new(group: Group, key: impl Into<String>, title: impl Into<String>, icon: IconSpec, action: Action) -> Self {
        Self {
            group,
            key: key.into(),
            title: title.into(),
            secondary: Vec::new(),
            detail: String::new(),
            icon,
            time: None,
            keys: None,
            action,
            open: false,
            waiting: false,
            recent: false,
            disabled: None,
            remote: false,
            recent_detail: None,
        }
    }

    pub fn secondary(mut self, fields: impl IntoIterator<Item = String>) -> Self {
        self.secondary = fields.into_iter().filter(|f| !f.trim().is_empty()).collect();
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        // One line: a snippet from a transcript may hold line breaks, which would break the row.
        self.detail = detail.into().split_whitespace().collect::<Vec<_>>().join(" ");
        self
    }

    pub fn time(mut self, time: Option<i64>) -> Self {
        self.time = time;
        self
    }

    pub fn keys(mut self, keys: Option<&str>) -> Self {
        self.keys = keys.map(str::to_string);
        self
    }
}

// ---- folding ---------------------------------------------------------------------------------

/// Letters with accents and what they fold to. Each letter folds to exactly one letter, so a
/// position in the folded text is the same position in the original.
const FOLDS: [(&str, char); 22] = [
    ("àáâãäåāăąǎ", 'a'),
    ("çćĉċč", 'c'),
    ("ďđ", 'd'),
    ("èéêëēĕėęěȩ", 'e'),
    ("ĝğġģ", 'g'),
    ("ĥħ", 'h'),
    ("ìíîïĩīĭįıǐ", 'i'),
    ("ĵ", 'j'),
    ("ķ", 'k'),
    ("ĺļľŀł", 'l'),
    ("ñńņňŉ", 'n'),
    ("òóôõöøōŏőǒ", 'o'),
    ("ŕŗř", 'r'),
    ("śŝşšß", 's'),
    ("ţťŧ", 't'),
    ("ùúûüũūŭůűųǔ", 'u'),
    ("ŵ", 'w'),
    ("ýÿŷ", 'y'),
    ("źżž", 'z'),
    ("æ", 'a'),
    ("œ", 'o'),
    ("þ", 't'),
];

fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    if lower.is_ascii() {
        return lower;
    }
    FOLDS.iter().find(|(from, _)| from.contains(lower)).map_or(lower, |(_, to)| *to)
}

/// Lower case with the accents taken off: `Zażółć` is `zazolc`. Same length in characters.
pub fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// The words of a query, folded.
pub fn words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

fn is_boundary(c: char) -> bool {
    matches!(c, ' ' | '/' | '-' | '_' | '.' | '#' | ':')
}

/// The letters of `word` occur in `text` in this order.
fn in_order(word: &str, text: &str) -> bool {
    let mut letters = word.chars();
    let mut want = letters.next();
    for c in text.chars() {
        if want == Some(c) {
            want = letters.next();
        }
    }
    want.is_none()
}

/// How well one folded word matches one folded field, 0 to 100. `subsequence` allows the last,
/// weakest step (letters in order), which only a short title gets.
pub fn field_score(word: &str, field: &str, subsequence: bool) -> f32 {
    if word.is_empty() || field.is_empty() {
        return 0.;
    }
    if field == word {
        return 100.;
    }
    if field.starts_with(word) {
        return 80.;
    }
    let mut after_boundary = false;
    let mut at_word_start = false;
    for (ix, c) in field.char_indices() {
        if after_boundary && field[ix..].starts_with(word) {
            at_word_start = true;
            break;
        }
        after_boundary = is_boundary(c);
    }
    if at_word_start {
        return 65.;
    }
    if field.contains(word) {
        return 45.;
    }
    if subsequence && word.chars().count() >= 3 && field.chars().count() <= 60 && in_order(word, field) {
        return 20.;
    }
    0.
}

/// The weight of a secondary field.
const SECONDARY: f32 = 0.6;

/// The score of an item for the folded `words`: the mean over the words of the best score each has
/// in the title or a secondary field. `None` when a word matches nowhere. No words: 0.
pub fn text_score(words: &[String], title: &str, secondary: &[String]) -> Option<f32> {
    if words.is_empty() {
        return Some(0.);
    }
    let title = fold(title);
    let secondary: Vec<String> = secondary.iter().map(|s| fold(s)).collect();
    let mut total = 0.;
    for word in words {
        let best = secondary.iter().map(|f| field_score(word, f, false) * SECONDARY).fold(field_score(word, &title, true), f32::max);
        if best <= 0. {
            return None;
        }
        total += best;
    }
    Some(total / words.len() as f32)
}

/// Bonuses on top of the text score.
pub fn bonus(item: &Item, now: i64) -> f32 {
    let mut b = 0.;
    if item.open {
        b += 10.;
    }
    if item.time.is_some_and(|t| now - t <= 3600 && now >= t) {
        b += 8.;
    }
    if item.recent {
        b += 6.;
    }
    if item.waiting {
        b += 4.;
    }
    b
}

// ---- ranking and grouping ----------------------------------------------------------------------

/// How many results one group shows.
pub const PER_GROUP: usize = 5;

/// A group on screen.
#[derive(Clone, Debug)]
pub struct ShownGroup {
    pub group: Group,
    pub items: Vec<Item>,
}

/// Groups in order, each with its best items, and how many matched in all.
#[derive(Clone, Debug, Default)]
pub struct Ranked {
    pub groups: Vec<ShownGroup>,
    /// Items that matched, before the per-group cut.
    pub total: usize,
}

impl Ranked {
    /// The rows in order: what ↑ and ↓ walk.
    pub fn rows(&self) -> impl Iterator<Item = &Item> {
        self.groups.iter().flat_map(|g| g.items.iter())
    }

    pub fn shown(&self) -> usize {
        self.groups.iter().map(|g| g.items.len()).sum()
    }

    /// The index of the row with this key.
    pub fn position(&self, key: &str) -> Option<usize> {
        self.rows().position(|i| i.key == key)
    }

    /// The first row at or after `from` that can be opened, moving by `step` (±1) and wrapping.
    pub fn step_from(&self, from: Option<usize>, step: i32) -> Option<usize> {
        let rows: Vec<&Item> = self.rows().collect();
        let n = rows.len() as i32;
        if n == 0 {
            return None;
        }
        let mut ix = match from {
            Some(ix) => ix as i32,
            None if step > 0 => -1,
            None => n,
        };
        for _ in 0..n {
            ix = (ix + step).rem_euclid(n);
            if rows[ix as usize].disabled.is_none() {
                return Some(ix as usize);
            }
        }
        None
    }

    /// ⇥: the first row of the next group (the previous one with `step` −1), wrapping.
    pub fn jump_group(&self, from: Option<usize>, step: i32) -> Option<usize> {
        let mut starts = Vec::new();
        let mut at = 0;
        for g in &self.groups {
            if !g.items.is_empty() {
                starts.push((at, g.items.iter().position(|i| i.disabled.is_none()).map(|p| at + p)));
            }
            at += g.items.len();
        }
        let usable: Vec<usize> = starts.iter().filter_map(|(_, first)| *first).collect();
        if usable.is_empty() {
            return None;
        }
        let current = from.map(|f| starts.iter().rposition(|(start, _)| *start <= f)).flatten();
        // The group the selected row is in, among the usable ones.
        let in_group = current.and_then(|g| starts[g].1).and_then(|first| usable.iter().position(|u| *u == first));
        let n = usable.len() as i32;
        let next = match in_group {
            Some(g) => (g as i32 + step).rem_euclid(n),
            None if step > 0 => 0,
            None => n - 1,
        };
        Some(usable[next as usize])
    }
}

/// Ranks `items` for `query` and cuts each group to `cap` items. `order` is the order of the
/// groups; items of a group not listed are dropped. Remote items (already matched by the sidecar)
/// pass without a text score; they rank by their position in the list they came in.
pub fn rank(items: Vec<Item>, query: &str, order: &[Group], cap: usize, now: i64) -> Ranked {
    let words = words(query);
    let mut by_group: HashMap<Group, Vec<(f32, usize, Item)>> = HashMap::new();
    let mut total = 0;
    for (ix, item) in items.into_iter().enumerate() {
        let score = if item.remote { Some(0.) } else { text_score(&words, &item.title, &item.secondary) };
        let Some(score) = score else { continue };
        total += 1;
        let score = if item.remote { 0. } else { score + bonus(&item, now) };
        by_group.entry(item.group).or_default().push((score, ix, item));
    }
    let mut groups = Vec::new();
    for group in order {
        let Some(mut list) = by_group.remove(group) else { continue };
        list.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.2.time.unwrap_or(i64::MIN).cmp(&a.2.time.unwrap_or(i64::MIN)))
                .then_with(|| if a.2.remote && b.2.remote { a.1.cmp(&b.1) } else { fold(&a.2.title).cmp(&fold(&b.2.title)) })
        });
        list.truncate(cap);
        if !list.is_empty() {
            groups.push(ShownGroup { group: *group, items: list.into_iter().map(|(_, _, i)| i).collect() });
        }
    }
    Ranked { groups, total }
}

/// How well the whole folded `query` names the title: 2 exactly, 1 as its beginning, else 0.
fn name_tier(query: &str, title: &str) -> u8 {
    if query.is_empty() {
        return 0;
    }
    let title = fold(title);
    if title == query {
        2
    } else if title.starts_with(query) {
        1
    } else {
        0
    }
}

/// Ranks commands: like [`rank`], but a group that holds a command whose name is the query (or
/// begins with it) comes before the groups that only match loosely, whatever the group order, so
/// `>save` and Enter runs Save and not a command that merely contains the letters.
pub fn rank_commands(items: Vec<Item>, query: &str, order: &[Group], now: i64) -> Ranked {
    let mut ranked = rank(items, query, order, usize::MAX, now);
    let query = words(query).join(" ");
    ranked.groups.sort_by_key(|g| std::cmp::Reverse(g.items.iter().map(|i| name_tier(&query, &i.title)).max().unwrap_or(0)));
    for g in &mut ranked.groups {
        // Inside a group the exact name also goes first; the sort is stable.
        g.items.sort_by_key(|i| std::cmp::Reverse(name_tier(&query, &i.title)));
    }
    ranked
}

/// Groups the items without ranking them: the order the items came in is kept (the empty query's
/// Recent and Go to).
pub fn keep_order(items: Vec<Item>, order: &[Group]) -> Ranked {
    let mut groups = Vec::new();
    let mut total = 0;
    for group in order {
        let list: Vec<Item> = items.iter().filter(|i| i.group == *group).cloned().collect();
        total += list.len();
        if !list.is_empty() {
            groups.push(ShownGroup { group: *group, items: list });
        }
    }
    Ranked { groups, total }
}

/// The order of the groups of a typed query.
pub const TYPED_ORDER: [Group; 9] = [Group::Agents, Group::Activity, Group::Notes, Group::Tasks, Group::Workflows, Group::Roles, Group::Servers, Group::CodeSettings, Group::Areas];

/// The order of the groups of command mode.
pub const COMMAND_ORDER: [Group; 12] = [
    Group::CmdGoTo,
    Group::CmdPanels,
    Group::CmdAgents,
    Group::CmdNeeds,
    Group::CmdWorkflows,
    Group::CmdAccounts,
    Group::CmdTasks,
    Group::CmdTools,
    Group::CmdCode,
    Group::CmdUsage,
    Group::CmdEditing,
    Group::CmdApp,
];

// ---- the footer ----------------------------------------------------------------------------------

/// What the palette is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Empty query: Recent and Go to.
    Empty,
    /// A typed query: results by kind.
    Typed,
    /// The query starts with `>`: commands.
    Commands,
}

/// The mode of a query text, and the query without the `>`.
pub fn mode_of(text: &str) -> (Mode, &str) {
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        return (Mode::Commands, rest.trim_start());
    }
    if trimmed.trim().is_empty() { (Mode::Empty, "") } else { (Mode::Typed, text.trim()) }
}

/// The key hints under the list.
pub fn footer(mode: Mode, shown: usize, total: usize, partial: bool) -> String {
    match mode {
        Mode::Empty => "\u{2191}\u{2193} move \u{b7} \u{21b5} open \u{b7} \u{21e5} next kind".into(),
        Mode::Typed => format!(
            "\u{2191}\u{2193} move \u{b7} \u{21b5} open \u{b7} \u{2318}\u{21b5} open beside \u{b7} {shown} of {total}{}",
            if partial { "+" } else { "" }
        ),
        Mode::Commands => "\u{2191}\u{2193} move \u{b7} \u{21b5} run \u{b7} \u{232b} on empty: back to search".into(),
    }
}

/// The ranges (in characters) of `text` that any of the folded `words` matches, merged, for the
/// highlight of a title or a snippet.
pub fn match_ranges(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    let folded: Vec<char> = fold(text).chars().collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for word in words.iter().filter(|w| !w.is_empty()) {
        let needle: Vec<char> = word.chars().collect();
        if needle.len() > folded.len() {
            continue;
        }
        let mut at = 0;
        while at + needle.len() <= folded.len() {
            if folded[at..at + needle.len()] == needle[..] {
                ranges.push((at, at + needle.len()));
                at += needle.len();
            } else {
                at += 1;
            }
        }
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Character ranges as byte ranges of `text`.
pub fn byte_ranges(text: &str, ranges: &[(usize, usize)]) -> Vec<std::ops::Range<usize>> {
    let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).collect();
    ranges.iter().filter(|(s, e)| *e < offsets.len() && s < e).map(|(s, e)| offsets[*s]..offsets[*e]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn item(group: Group, key: &str, title: &str) -> Item {
        Item::new(group, key, title, IconSpec::Icon("bot"), Action::Go(Route::Master))
    }

    #[test]
    fn a_detail_with_line_breaks_stays_on_one_line() {
        let it = item(Group::Activity, "a", "Master says").detail("10:09 \u{b7} Status after an hour:\n1. **Developer #2**   has\r\nthe Redis st\u{2026}");
        assert_eq!(it.detail, "10:09 \u{b7} Status after an hour: 1. **Developer #2** has the Redis st\u{2026}");
    }

    #[test]
    fn folding_drops_case_and_accents_letter_for_letter() {
        assert_eq!(fold("Zażółć"), "zazolc");
        assert_eq!(fold("CRÈME Brûlée"), "creme brulee");
        assert_eq!(fold("Straße"), "strase");
        assert_eq!(fold("plain.rs").chars().count(), "plain.rs".chars().count());
        assert_eq!(words("  Redis   Store "), ["redis", "store"]);
    }

    #[test]
    fn each_step_of_the_score_table() {
        assert_eq!(field_score("redis", "redis", true), 100.);
        assert_eq!(field_score("red", "redis store", true), 80.);
        assert_eq!(field_score("store", "redis store", true), 65.);
        assert_eq!(field_score("store", "notes/redis-store.md", true), 65.);
        assert_eq!(field_score("tore", "redis store", true), 45.);
        assert_eq!(field_score("rst", "redis store", true), 20.);
        // A subsequence needs three letters, a short title and the title itself.
        assert_eq!(field_score("rs", "redis store", true), 0.);
        assert_eq!(field_score("rst", "redis store", false), 0.);
        assert_eq!(field_score("rst", &"x".repeat(61), true), 0.);
        assert_eq!(field_score("zzz", "redis", true), 0.);
        for separator in [' ', '/', '-', '_', '.', '#', ':'] {
            assert_eq!(field_score("b", &format!("a{separator}b"), true), 65., "{separator:?}");
        }
    }

    #[test]
    fn every_word_must_match_and_the_score_is_the_mean_of_the_best() {
        let w = words("redis store");
        // "redis" starts the title (80) and "store" starts a word of it (65).
        assert_eq!(text_score(&w, "Redis store", &[]), Some(72.5));
        assert_eq!(text_score(&words("redis store"), "redis store", &["redis store".into()]), Some(72.5));
        // One word in the title (80), one in a secondary field (100 x 0.6 = 60): the mean is 70.
        let only_one = text_score(&w, "redis cache", &["store".into()]).unwrap();
        assert!((only_one - 70.).abs() < 0.01, "{only_one}");
        assert_eq!(text_score(&w, "redis cache", &[]), None);
        assert_eq!(text_score(&[], "anything", &[]), Some(0.));
    }

    #[test]
    fn a_secondary_field_counts_sixty_percent_and_never_matches_by_subsequence() {
        let w = words("guard");
        let s = text_score(&w, "Billing", &["guard".into()]).unwrap();
        assert!((s - 60.).abs() < 0.01);
        assert_eq!(text_score(&words("gad"), "Billing", &["guard".into()]), None);
        assert!(text_score(&words("gad"), "guard", &[]).is_some());
    }

    #[test]
    fn bonuses_add_up() {
        let now = 1_000_000;
        let mut i = item(Group::Agents, "a", "A");
        assert_eq!(bonus(&i, now), 0.);
        i.open = true;
        i.time = Some(now - 600);
        assert_eq!(bonus(&i, now), 18.);
        i.recent = true;
        i.waiting = true;
        assert_eq!(bonus(&i, now), 28.);
        i.time = Some(now - 7200);
        assert_eq!(bonus(&i, now), 20.);
    }

    #[test]
    fn a_live_agent_outranks_a_finished_one_with_the_same_text() {
        let mut live = item(Group::Agents, "live", "Developer #2");
        live.open = true;
        let done = item(Group::Agents, "done", "Developer #2");
        let ranked = rank(vec![done, live], "developer", &TYPED_ORDER, PER_GROUP, 0);
        let keys: Vec<&str> = ranked.rows().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["live", "done"]);
    }

    #[test]
    fn groups_come_in_the_fixed_order_and_are_cut_at_five() {
        let mut items: Vec<Item> = (0..8).map(|n| item(Group::Tasks, &format!("t{n}"), &format!("redis task {n}"))).collect();
        items.push(item(Group::Servers, "s", "redis"));
        items.push(item(Group::Agents, "a", "Redis agent"));
        items.push(item(Group::Notes, "n", "redis.md"));
        let ranked = rank(items, "redis", &TYPED_ORDER, PER_GROUP, 0);
        let order: Vec<Group> = ranked.groups.iter().map(|g| g.group).collect();
        assert_eq!(order, [Group::Agents, Group::Notes, Group::Tasks, Group::Servers]);
        assert_eq!(ranked.groups[2].items.len(), PER_GROUP);
        assert_eq!((ranked.shown(), ranked.total), (8, 11));
        assert_eq!(footer(Mode::Typed, 8, 11, false), "\u{2191}\u{2193} move \u{b7} \u{21b5} open \u{b7} \u{2318}\u{21b5} open beside \u{b7} 8 of 11");
        assert!(footer(Mode::Typed, 8, 11, true).ends_with("8 of 11+"));
    }

    #[test]
    fn ties_are_broken_by_recency_and_then_by_title_and_the_order_is_stable() {
        let mut older = item(Group::Tasks, "old", "same");
        older.time = Some(10);
        let mut newer = item(Group::Tasks, "new", "same");
        newer.time = Some(20);
        let beta = item(Group::Tasks, "b", "same b");
        let alpha = item(Group::Tasks, "a", "same a");
        let ranked = rank(vec![older, newer], "same", &TYPED_ORDER, PER_GROUP, 0);
        assert_eq!(ranked.rows().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        let ranked = rank(vec![beta, alpha], "same", &TYPED_ORDER, PER_GROUP, 0);
        assert_eq!(ranked.rows().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_command_named_by_the_query_outranks_looser_matches_in_earlier_groups() {
        let items = vec![
            item(Group::CmdCode, "switch", "Switch to feature/save-all"),
            item(Group::CmdEditing, "save-as", "Save as\u{2026}"),
            item(Group::CmdEditing, "save", "Save"),
            item(Group::CmdApp, "unsaved", "Show unsaved changes"),
        ];
        let ranked = rank_commands(items.clone(), "save", &super::COMMAND_ORDER, 0);
        let keys: Vec<&str> = ranked.rows().map(|i| i.key.as_str()).collect();
        assert_eq!(keys[0], "save");
        assert_eq!(keys[1], "save-as");
        assert_eq!(keys.len(), 4);
        // Plain `rank` keeps the group order, which is what the fix is about.
        assert_eq!(rank(items, "save", &super::COMMAND_ORDER, usize::MAX, 0).rows().next().map(|i| i.key.as_str()), Some("switch"));
    }

    #[test]
    fn remote_hits_keep_the_order_the_sidecar_gave_them() {
        let mut first = item(Group::Activity, "r1", "Developer #2 says");
        first.remote = true;
        let mut second = item(Group::Activity, "r2", "Another");
        second.remote = true;
        let ranked = rank(vec![first, second], "whatever", &TYPED_ORDER, PER_GROUP, 0);
        assert_eq!(ranked.rows().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["r1", "r2"]);
    }

    #[test]
    fn the_empty_query_keeps_the_order_it_was_given() {
        let items = vec![item(Group::GoTo, "z", "Zed"), item(Group::Recent, "r2", "B"), item(Group::GoTo, "a", "Alpha"), item(Group::Recent, "r1", "A")];
        let r = keep_order(items, &[Group::Recent, Group::GoTo]);
        assert_eq!(r.rows().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["r2", "r1", "z", "a"]);
        assert_eq!(r.total, 4);
    }

    #[test]
    fn modes_follow_the_first_character() {
        assert_eq!(mode_of(""), (Mode::Empty, ""));
        assert_eq!(mode_of("   "), (Mode::Empty, ""));
        assert_eq!(mode_of("redis "), (Mode::Typed, "redis"));
        assert_eq!(mode_of(">"), (Mode::Commands, ""));
        assert_eq!(mode_of("> stop dev"), (Mode::Commands, "stop dev"));
        assert_eq!(mode_of(" >x"), (Mode::Commands, "x"));
        assert_eq!(footer(Mode::Commands, 0, 0, false), "\u{2191}\u{2193} move \u{b7} \u{21b5} run \u{b7} \u{232b} on empty: back to search");
        assert_eq!(footer(Mode::Empty, 0, 0, false), "\u{2191}\u{2193} move \u{b7} \u{21b5} open \u{b7} \u{21e5} next kind");
    }

    fn ranked_of(groups: &[(Group, &[&str])]) -> Ranked {
        let groups = groups
            .iter()
            .map(|(g, keys)| ShownGroup { group: *g, items: keys.iter().map(|k| item(*g, k, k)).collect() })
            .collect();
        Ranked { groups, total: 0 }
    }

    #[test]
    fn tab_jumps_to_the_first_row_of_the_next_kind_and_wraps() {
        let r = ranked_of(&[(Group::Agents, &["a1", "a2"]), (Group::Tasks, &["t1", "t2", "t3"]), (Group::Roles, &["r1"])]);
        assert_eq!(r.jump_group(Some(0), 1), Some(2));
        assert_eq!(r.jump_group(Some(1), 1), Some(2));
        assert_eq!(r.jump_group(Some(3), 1), Some(5));
        assert_eq!(r.jump_group(Some(5), 1), Some(0));
        assert_eq!(r.jump_group(Some(3), -1), Some(0));
        assert_eq!(r.jump_group(Some(0), -1), Some(5));
        assert_eq!(r.jump_group(None, 1), Some(0));
        assert_eq!(Ranked::default().jump_group(None, 1), None);
    }

    #[test]
    fn arrows_wrap_and_skip_rows_that_cannot_run() {
        let mut r = ranked_of(&[(Group::Agents, &["a", "b", "c"])]);
        r.groups[0].items[1].disabled = Some("nothing to do".into());
        assert_eq!(r.step_from(Some(0), 1), Some(2));
        assert_eq!(r.step_from(Some(2), 1), Some(0));
        assert_eq!(r.step_from(Some(0), -1), Some(2));
        assert_eq!(r.step_from(None, 1), Some(0));
        assert_eq!(r.step_from(None, -1), Some(2));
        assert_eq!(r.position("c"), Some(2));
        assert_eq!(r.position("zzz"), None);
    }

    #[test]
    fn highlights_use_the_same_folding_as_the_match() {
        let ranges = match_ranges("Zażółć Redis", &words("zazolc redis"));
        assert_eq!(ranges, [(0, 6), (7, 12)]);
        // Overlapping and touching ranges merge.
        assert_eq!(match_ranges("redis", &words("red dis edi")), [(0, 5)]);
        assert!(match_ranges("abc", &words("x")).is_empty());
        let bytes = byte_ranges("Zażółć Redis", &ranges);
        assert_eq!(&"Zażółć Redis"[bytes[0].clone()], "Zażółć");
        assert_eq!(&"Zażółć Redis"[bytes[1].clone()], "Redis");
    }
}
