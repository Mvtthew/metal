//! Demo mode's git (round3.md 3f): the project folder on `main` two commits ahead of `origin/main`
//! with four changed files, Developer #2's worktree (an agent works in it, so it is read only),
//! Developer #3's clean worktree, the logs and the branch list. Stage, unstage, commit and discard
//! change the sample the way the real sidecar would; the remote actions are refused by the server.
//! Pure: times are given, nothing is read from the machine.

use std::collections::HashMap;

use metal_protocol::{
    GitAuthorKind, GitBranch, GitBranches, GitCommit, GitCommitted, GitDiff, GitDiffLine, GitDiffSide, GitDiscardFailure, GitDiscarded, GitFile, GitHunk, GitItem, GitLastCommit,
    GitLineKind, GitLinesCount, GitLog, GitLost, GitShow, GitStatus, GitWorkingAgent,
};

use crate::demo::iso_at;

/// A place: `None` is the project folder, otherwise the branch of a worktree.
pub type Place = Option<String>;

/// The branch of the worktree an agent works in.
pub const DEV2_BRANCH: &str = "metal/run-7/developer-2";
/// The branch of the interrupted agent's worktree, which nobody works in.
pub const DEV3_BRANCH: &str = "metal/run-6/developer-3";
pub const DEV4_BRANCH: &str = "metal/run-6/developer-4";

/// The sentence of the sidecar when an agent holds the worktree.
fn held(agent: &str, branch: &str) -> String {
    format!("{agent} is working in {branch}. Metal changes nothing there while an agent works in it.")
}

/// A hunk from its lines (`' '` context, `'+'` added, `'-'` removed); the numbers follow from them.
fn hunk(old_start: u32, new_start: u32, section: &str, lines: &[(char, &str)]) -> GitHunk {
    let (mut old, mut new) = (old_start, new_start);
    let mut out = Vec::new();
    let (mut old_lines, mut new_lines) = (0, 0);
    for (sign, text) in lines {
        let line = match sign {
            '+' => {
                new_lines += 1;
                new += 1;
                GitDiffLine { kind: GitLineKind::Add, old: None, new: Some(new - 1), text: (*text).into() }
            }
            '-' => {
                old_lines += 1;
                old += 1;
                GitDiffLine { kind: GitLineKind::Del, old: Some(old - 1), new: None, text: (*text).into() }
            }
            _ => {
                old_lines += 1;
                new_lines += 1;
                old += 1;
                new += 1;
                GitDiffLine { kind: GitLineKind::Context, old: Some(old - 1), new: Some(new - 1), text: (*text).into() }
            }
        };
        out.push(line);
    }
    let tail = if section.is_empty() { String::new() } else { format!(" {section}") };
    let header = format!("@@ -{old_start},{old_lines} +{new_start},{new_lines} @@{tail}");
    GitHunk { index: 0, header, old_start, old_lines, new_start, new_lines, section: section.into(), lines: out }
}

/// A new file as one hunk of added lines.
fn new_file(lines: &[&str]) -> GitHunk {
    let all: Vec<(char, &str)> = lines.iter().map(|l| ('+', *l)).collect();
    hunk(0, 1, "", &all)
}

fn counts(hunks: &[GitHunk]) -> (u32, u32) {
    hunks.iter().flat_map(|h| &h.lines).fold((0, 0), |(a, r), l| match l.kind {
        GitLineKind::Add => (a + 1, r),
        GitLineKind::Del => (a, r + 1),
        _ => (a, r),
    })
}

/// The hash of a diff: twelve hex characters of what its hunks say, so a hunk request can be checked.
fn diff_hash(hunks: &[GitHunk]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for hunk in hunks {
        for line in std::iter::once(hunk.header.as_str()).chain(hunk.lines.iter().map(|l| l.text.as_str())) {
            for b in line.bytes().chain(std::iter::once(b'\n')) {
                h ^= b as u64;
                h = h.wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    format!("{h:016x}")[..12].to_string()
}

fn reindexed(hunks: &[GitHunk]) -> Vec<GitHunk> {
    hunks.iter().enumerate().map(|(i, h)| GitHunk { index: i as u32, ..h.clone() }).collect()
}

/// One changed file: what is staged and what is not.
#[derive(Clone, Debug)]
struct DFile {
    path: String,
    /// Not in the last commit: an untracked file until something of it is staged.
    new: bool,
    binary: bool,
    staged: Vec<GitHunk>,
    unstaged: Vec<GitHunk>,
    agents: Vec<String>,
}

impl DFile {
    fn modified(path: &str, staged: Vec<GitHunk>, unstaged: Vec<GitHunk>) -> Self {
        Self { path: path.into(), new: false, binary: false, staged, unstaged, agents: Vec::new() }
    }

    fn untracked(path: &str, hunks: Vec<GitHunk>) -> Self {
        Self { path: path.into(), new: true, binary: false, staged: Vec::new(), unstaged: hunks, agents: Vec::new() }
    }

    fn by(mut self, agent: &str) -> Self {
        self.agents.push(agent.into());
        self
    }

    fn letters(&self) -> (String, String) {
        let index = if self.staged.is_empty() { "" } else if self.new { "A" } else { "M" };
        let worktree = if self.unstaged.is_empty() && !self.binary { "" } else if self.new && self.staged.is_empty() { "?" } else { "M" };
        (index.into(), worktree.into())
    }

    fn lines(&self) -> (u32, u32) {
        let (a, r) = counts(&self.staged);
        let (a2, r2) = counts(&self.unstaged);
        (a + a2, r + r2)
    }

    fn git_file(&self) -> GitFile {
        let (index, worktree) = self.letters();
        let (added, removed) = self.lines();
        GitFile { path: self.path.clone(), old_path: None, index, worktree, added, removed, binary: self.binary, agents: self.agents.clone() }
    }

    fn changed(&self) -> bool {
        !self.staged.is_empty() || !self.unstaged.is_empty() || self.binary
    }
}

/// The files of one place and what is true of it.
struct Tree {
    place: Place,
    current: String,
    head: String,
    upstream: Option<String>,
    ahead: u32,
    base: Option<String>,
    ahead_of_base: u32,
    files: Vec<DFile>,
    working: Vec<GitWorkingAgent>,
    /// Why nothing can be changed here; `None` when it can.
    blocked: Option<String>,
}

impl Tree {
    fn status(&self) -> GitStatus {
        let mut files: Vec<GitFile> = self.files.iter().filter(|f| f.changed()).map(DFile::git_file).collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        GitStatus {
            branch: self.place.clone(),
            repo: true,
            reason: None,
            current: Some(self.current.clone()),
            detached: false,
            head: Some(self.head.clone()),
            upstream: self.upstream.clone(),
            ahead: self.ahead,
            behind: 0,
            base: self.base.clone(),
            ahead_of_base: self.ahead_of_base,
            operation: None,
            total_files: files.len() as u32,
            files,
            truncated: false,
            working_agents: self.working.clone(),
            can_write: self.blocked.is_none(),
            write_blocked_reason: self.blocked.clone(),
        }
    }

    fn file_mut(&mut self, path: &str) -> Option<&mut DFile> {
        self.files.iter_mut().find(|f| f.path == path && f.changed())
    }
}

/// What the sample holds: the places, the commits and the branches.
pub struct DemoGit {
    trees: Vec<Tree>,
    logs: HashMap<String, Vec<GitCommit>>,
    branches: Vec<GitBranch>,
    /// Commits made in this session, for their hashes.
    made: u32,
}

/// The full hash of a commit of the sample: its short hash and 33 more hex digits that follow from
/// it (so every commit has its own, the same on every run, and `git.show` finds it).
pub fn full_hash(short: &str) -> String {
    let mut state: u64 = 0xcbf2_9ce4_8422_2325;
    for b in short.bytes() {
        state ^= b as u64;
        state = state.wrapping_mul(0x100_0000_01b3);
    }
    let mut tail = String::new();
    for _ in 0..3 {
        // splitmix64
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        tail.push_str(&format!("{:016x}", z ^ (z >> 31)));
    }
    format!("{short}{}", &tail[..33])
}

fn commit(short: &str, subject: &str, author: Option<(&str, &str, &str)>, time: String, lines: (u32, u32), files: u32, merge: bool) -> GitCommit {
    let (author_kind, agent_id, agent_name, run_id) = match author {
        Some((id, name, run)) => (GitAuthorKind::Agent, Some(id.to_string()), Some(name.to_string()), Some(run.to_string())),
        None => (GitAuthorKind::User, None, None, None),
    };
    GitCommit {
        hash: full_hash(short),
        short: short.into(),
        subject: subject.into(),
        author: "Mat".into(),
        author_kind,
        agent_id,
        agent_name,
        run_id,
        time,
        added: lines.0,
        removed: lines.1,
        files,
        merge,
    }
}

impl DemoGit {
    /// The sample at `now` (Unix seconds), times written in `offset`.
    pub fn new(now: i64, offset: i32) -> Self {
        let at = |secs: i64| iso_at(now - secs, offset);
        let min = |n: i64| n * 60;
        let hour = |n: i64| n * 3600;

        let cargo = DFile::modified(
            "Cargo.toml",
            vec![hunk(
                22,
                22,
                "[dependencies]",
                &[
                    (' ', "tokio = { version = \"1\", features = [\"full\"] }"),
                    (' ', "tower = \"0.5\""),
                    (' ', "tower-http = { version = \"0.6\", features = [\"trace\"] }"),
                    ('+', "redis = { version = \"0.27\", features = [\"tokio-comp\"] }"),
                    (' ', "serde = { version = \"1\", features = [\"derive\"] }"),
                    (' ', "serde_json = \"1\""),
                    (' ', "tracing = \"0.1\""),
                ],
            )],
            vec![],
        );
        let api = DFile::modified(
            "docs/api.md",
            vec![],
            vec![hunk(
                31,
                31,
                "## Rate limits",
                &[
                    (' ', "## Rate limits"),
                    (' ', ""),
                    ('-', "Requests over the limit get a 429."),
                    ('+', "Requests over the limit get a 429 with a `Retry-After` header."),
                    ('+', "The limit is per API key, 100 requests per minute by default."),
                    ('+', "Health checks (`/healthz`) are not limited."),
                    (' ', ""),
                    (' ', "## Errors"),
                ],
            )],
        );
        let router = hunk(
            14,
            14,
            "pub fn router(state: AppState) -> Router",
            &[
                (' ', "pub fn router(state: AppState) -> Router {"),
                (' ', "    let api = Router::new()"),
                (' ', "        .route(\"/v1/events\", get(events::list))"),
                ('-', "        .route(\"/v1/orders\", get(orders::list));"),
                ('-', "    Router::new().nest(\"/v1\", api).with_state(state)"),
                ('+', "        .route(\"/v1/orders\", get(orders::list))"),
                ('+', "        .layer(RateLimitLayer::new(state.limits.clone()));"),
                ('+', ""),
                ('+', "    // Health checks stay open: they are not under /v1."),
                ('+', "    Router::new()"),
                ('+', "        .route(\"/healthz\", get(health::ok))"),
                ('+', "        .nest(\"/v1\", api)"),
                ('+', "        .with_state(state)"),
                (' ', "}"),
                (' ', ""),
                (' ', "#[cfg(test)]"),
                (' ', "mod tests {"),
            ],
        );
        let router_test = hunk(
            41,
            47,
            "mod tests",
            &[(' ', "    #[tokio::test]"), (' ', "    async fn health_is_open() {"), ('+', "        let app = router(test_state());"), ('+', "        assert_eq!(get(&app, \"/healthz\").await.status(), 200);"), (' ', "    }")],
        );
        let http = DFile::modified("src/http/mod.rs", vec![router_test], vec![router]).by("Leader #1");
        let scratch = DFile::untracked(
            "notes/scratch.md",
            vec![new_file(&[
                "# Scratch",
                "",
                "- 429 body: match the wording in docs/api.md",
                "- Retry-After in seconds, not a date",
                "- ask Leader #1 whether /admin needs its own limit",
                "",
                "Open questions",
                "",
                "1. per IP or per key for anonymous calls?",
                "2. do health checks count?",
                "",
                "(delete when the limiter lands)",
            ])],
        );

        let store = DFile::modified(
            "src/limits/store.rs",
            vec![],
            vec![hunk(
                41,
                41,
                "impl CounterStore for RedisStore",
                &[
                    (' ', "    async fn hit(&self, key: &str, window: u64) -> Result<u32> {"),
                    ('-', "        let n: u32 = self.conn.incr(key, 1).await?;"),
                    ('-', "        self.conn.expire(key, window as i64).await?;"),
                    ('-', "        Ok(n)"),
                    ('+', "        let (n, _): (u32, bool) = redis::pipe()"),
                    ('+', "            .atomic()"),
                    ('+', "            .incr(key, 1)"),
                    ('+', "            .expire(key, window as i64 + jitter())"),
                    ('+', "            .query_async(&mut self.conn.clone())"),
                    ('+', "            .await?;"),
                    ('+', "        Ok(n)"),
                    (' ', "    }"),
                ],
            )],
        );
        let limits_mod = DFile::modified(
            "src/limits/mod.rs",
            vec![],
            vec![hunk(1, 1, "", &[(' ', "mod store;"), ('+', "mod jitter;"), (' ', ""), ('-', "pub use store::MemoryStore;"), ('+', "pub use store::{MemoryStore, RedisStore};"), (' ', "")])],
        );
        let jitter = DFile::untracked(
            "src/limits/jitter.rs",
            vec![new_file(&[
                "use rand::Rng;",
                "",
                "/// Up to 10% extra seconds on an expiry, so keys written together do not expire together.",
                "pub fn jitter() -> i64 {",
                "    rand::thread_rng().gen_range(0..=6)",
                "}",
            ])],
        );
        let mut image = DFile::untracked("assets/limits.png", vec![]);
        image.binary = true;

        let folder = Tree {
            place: None,
            current: "main".into(),
            head: "3b1f6c0".into(),
            upstream: Some("origin/main".into()),
            ahead: 2,
            base: None,
            ahead_of_base: 0,
            files: vec![cargo, api, http, scratch],
            working: vec![GitWorkingAgent { agent_id: "a14".into(), name: "Master".into() }, GitWorkingAgent { agent_id: "a15".into(), name: "Leader #1".into() }],
            blocked: None,
        };
        let dev2 = Tree {
            place: Some(DEV2_BRANCH.into()),
            current: DEV2_BRANCH.into(),
            head: "a41c9e2".into(),
            upstream: None,
            ahead: 0,
            base: Some("main".into()),
            ahead_of_base: 2,
            files: vec![store, limits_mod, jitter, image],
            working: vec![GitWorkingAgent { agent_id: "a19".into(), name: "Developer #2".into() }],
            blocked: Some("Developer #2 is working in this folder. Its changes are shown, but only the agent can change them while it works.".into()),
        };
        let dev3 = Tree {
            place: Some(DEV3_BRANCH.into()),
            current: DEV3_BRANCH.into(),
            head: "c0ffee1".into(),
            upstream: None,
            ahead: 0,
            base: Some("main".into()),
            ahead_of_base: 1,
            files: vec![],
            working: vec![],
            blocked: None,
        };
        let readme = DFile::modified(
            "README.md",
            vec![],
            vec![hunk(12, 12, "## Limits", &[(' ', ""), ('-', "Requests are not limited."), ('+', "Requests are limited per API key; see `docs/limits.md`."), ('+', "Over the limit you get a 429 with a Retry-After header."), (' ', "")])],
        );
        let dev4 = Tree {
            place: Some(DEV4_BRANCH.into()),
            current: DEV4_BRANCH.into(),
            head: "3b1f6c0".into(),
            upstream: None,
            ahead: 0,
            base: Some("main".into()),
            ahead_of_base: 0,
            files: vec![readme],
            working: vec![],
            blocked: None,
        };

        let mut logs: HashMap<String, Vec<GitCommit>> = HashMap::new();
        let dev2_commit = |short: &str, subject: &str, ago: i64, lines, files| commit(short, subject, Some(("a19", "Developer #2", "run-7")), at(ago), lines, files, false);
        logs.insert(
            DEV2_BRANCH.into(),
            vec![dev2_commit("a41c9e2", "RedisStore: INCR + EXPIRE in one MULTI", min(11), (88, 12), 2), dev2_commit("7fd03b1", "Add the CounterStore trait", min(46), (71, 0), 2)],
        );
        logs.insert(DEV3_BRANCH.into(), vec![commit("c0ffee1", "Document 429 responses", Some(("a13", "Developer #3", "run-6")), at(hour(20)), (40, 0), 1, false)]);
        let main_log = vec![
            commit("3b1f6c0", "Merge cursor pagination for /v1/orders", None, at(hour(20) + min(10)), (212, 40), 9, true),
            commit("88d0e41", "Cursor pagination for GET /v1/orders", Some(("a13", "Developer #3", "run-6")), at(hour(21)), (198, 36), 7, false),
            commit("5e10ab2", "Bump tower to 0.5", None, at(hour(72)), (3, 3), 2, false),
            commit("7a02f6d", "Write the 0.13 release notes", Some(("a7", "Leader #1", "run-5")), at(hour(75)), (62, 8), 1, false),
            commit("9aa4d10", "Release 0.13.2", None, at(hour(150)), (4, 4), 3, false),
            commit("d3f7a21", "Fix CORS preflight for credentialed requests", None, at(hour(160)), (22, 5), 2, false),
            commit("1b6e0c4", "Add /healthz", None, at(hour(240)), (31, 0), 3, false),
            commit("0e9d2a7", "Initial import", None, at(hour(900)), (1840, 0), 41, false),
        ];
        logs.insert("release/0.13".into(), main_log[4..].to_vec());
        logs.insert(DEV4_BRANCH.into(), main_log.clone());
        logs.insert("fix/cors-preflight".into(), vec![commit("2c8e5b9", "Allow credentials on preflight", None, at(hour(70)), (9, 2), 1, false), main_log[6].clone(), main_log[7].clone()]);
        logs.insert("main".into(), main_log);

        let last = |c: &GitCommit| GitLastCommit { short: c.short.clone(), subject: c.subject.clone(), time: c.time.clone() };
        let branch = |name: &str, current: bool, upstream: Option<&str>, ahead: u32| {
            let newest = logs[name].first().expect("every branch has a commit");
            GitBranch {
                name: name.into(),
                current,
                upstream: upstream.map(str::to_string),
                ahead,
                behind: 0,
                ahead_of_base: None,
                base: None,
                agent_id: None,
                agent_name: None,
                worktree_path: None,
                in_use: false,
                last_commit: last(newest),
                lines: None,
            }
        };
        let agent_branch = |name: &str, id: &str, agent: &str, ahead: u32, in_use: bool, lines: (u32, u32), path: &str| GitBranch {
            ahead_of_base: Some(ahead),
            base: Some("main".into()),
            agent_id: Some(id.into()),
            agent_name: Some(agent.into()),
            worktree_path: Some(format!("{}/.metal/worktrees/{path}", crate::demo::PROJECT)),
            in_use,
            lines: Some(GitLinesCount { added: lines.0, removed: lines.1 }),
            ..branch(name, false, None, 0)
        };
        let branches = vec![
            branch("main", true, Some("origin/main"), 2),
            agent_branch(DEV2_BRANCH, "a19", "Developer #2", 2, true, (214, 38), "run-7-developer-2"),
            agent_branch(DEV3_BRANCH, "a13", "Developer #3", 1, false, (40, 0), "run-6-developer-3"),
            GitBranch { agent_id: None, ..agent_branch(DEV4_BRANCH, "", "Developer #4", 0, false, (2, 1), "run-6-developer-4") },
            branch("release/0.13", false, Some("origin/release/0.13"), 0),
            branch("fix/cors-preflight", false, None, 0),
        ];
        Self { trees: vec![folder, dev2, dev3, dev4], logs, branches, made: 0 }
    }

    fn tree(&self, place: &Place) -> Result<&Tree, String> {
        self.trees.iter().find(|t| t.place == *place).ok_or_else(|| format!("there is no worktree for branch {}", place.as_deref().unwrap_or("")))
    }

    fn tree_mut(&mut self, place: &Place) -> Result<&mut Tree, String> {
        self.trees.iter_mut().find(|t| t.place == *place).ok_or_else(|| format!("there is no worktree for branch {}", place.as_deref().unwrap_or("")))
    }

    /// A write is refused where an agent works.
    fn writable(&mut self, place: &Place) -> Result<&mut Tree, String> {
        let tree = self.tree_mut(place)?;
        match (&tree.blocked, tree.working.first(), &tree.place) {
            (Some(_), Some(agent), Some(branch)) => Err(held(&agent.name, branch)),
            _ => Ok(tree),
        }
    }

    pub fn status(&self, place: &Place) -> Result<GitStatus, String> {
        Ok(self.tree(place)?.status())
    }

    /// The numbers behind the folder's summary: tracked files with changes, files with something staged.
    pub fn folder_counts(&self) -> (u32, u32) {
        let folder = self.trees.iter().find(|t| t.place.is_none()).expect("the folder");
        let tracked = folder.files.iter().filter(|f| f.changed() && !(f.new && f.staged.is_empty())).count() as u32;
        (tracked, folder.files.iter().filter(|f| !f.staged.is_empty()).count() as u32)
    }

    /// `(added, removed, files)` of the project folder, untracked files included.
    pub fn folder_lines(&self) -> (u32, u32, u32) {
        let folder = self.trees.iter().find(|t| t.place.is_none()).expect("the folder");
        folder.files.iter().filter(|f| f.changed()).fold((0, 0, 0), |(a, r, n), f| {
            let (fa, fr) = f.lines();
            (a + fa, r + fr, n + 1)
        })
    }

    /// The short hash of the project folder's HEAD.
    pub fn folder_head(&self) -> String {
        self.trees.iter().find(|t| t.place.is_none()).map(|t| t.head.clone()).unwrap_or_default()
    }

    /// How far the project folder is ahead of its remote.
    pub fn folder_ahead(&self) -> u32 {
        self.trees.iter().find(|t| t.place.is_none()).map_or(0, |t| t.ahead)
    }

    pub fn diff(&self, place: &Place, path: &str, side: GitDiffSide) -> Result<GitDiff, String> {
        let tree = self.tree(place)?;
        let file = tree.files.iter().find(|f| f.path == path && f.changed()).ok_or_else(|| format!("{path} has no changes."))?;
        let hunks = match side {
            GitDiffSide::Unstaged => reindexed(&file.unstaged),
            GitDiffSide::Staged => reindexed(&file.staged),
            GitDiffSide::Commit => return Err("Demo mode has no commit diffs.".into()),
        };
        let (added, removed) = counts(&hunks);
        let binary = file.binary;
        Ok(GitDiff {
            branch: place.clone(),
            path: path.into(),
            old_path: None,
            side,
            commit: None,
            binary,
            added,
            removed,
            truncated: false,
            too_large: false,
            hash: diff_hash(&hunks),
            notice: binary.then(|| "Binary file: not shown.".to_string()),
            hunks: if binary { vec![] } else { hunks },
        })
    }

    /// Moves hunks between the sides: whole files, or the hunks the items name.
    fn move_hunks(&mut self, place: &Place, items: &[GitItem], stage: bool) -> Result<GitStatus, String> {
        let tree = self.writable(place)?;
        for item in items {
            let file = tree.file_mut(&item.path).ok_or_else(|| format!("{} has no changes to {}.", item.path, if stage { "stage" } else { "unstage" }))?;
            let (from, to) = if stage { (&mut file.unstaged, &mut file.staged) } else { (&mut file.staged, &mut file.unstaged) };
            match item.hunk {
                None => {
                    to.append(from);
                    to.sort_by_key(|h| h.old_start);
                }
                Some(n) => {
                    let wanted = item.diff_hash.as_deref().unwrap_or("");
                    if diff_hash(&reindexed(from)) != wanted {
                        return Err(format!("{} changed since you looked at it. Reload the diff.", item.path));
                    }
                    if n as usize >= from.len() {
                        return Err(format!("{} has no hunk {}. Reload the diff.", item.path, n + 1));
                    }
                    let moved = from.remove(n as usize);
                    to.push(moved);
                    to.sort_by_key(|h| h.old_start);
                }
            }
        }
        Ok(tree.status())
    }

    pub fn stage(&mut self, place: &Place, items: &[GitItem]) -> Result<GitStatus, String> {
        self.move_hunks(place, items, true)
    }

    pub fn unstage(&mut self, place: &Place, items: &[GitItem]) -> Result<GitStatus, String> {
        self.move_hunks(place, items, false)
    }

    /// Throws the named changes away. Every path is checked before the first is touched.
    pub fn discard(&mut self, place: &Place, items: &[GitItem]) -> Result<GitDiscarded, String> {
        let tree = self.writable(place)?;
        for item in items {
            if tree.files.iter().all(|f| f.path != item.path || !f.changed()) {
                return Err(format!("{} has no changes to discard (the list was out of date). Nothing was discarded.", item.path));
            }
            if let Some(n) = item.hunk {
                let file = tree.files.iter().find(|f| f.path == item.path).expect("checked");
                if item.diff_hash.as_deref() != Some(diff_hash(&reindexed(&file.unstaged)).as_str()) || n as usize >= file.unstaged.len() {
                    return Err(format!("{} changed since you looked at it. Reload the diff.", item.path));
                }
            }
        }
        let mut lost = Vec::new();
        for item in items {
            let file = tree.file_mut(&item.path).expect("checked");
            match item.hunk {
                Some(n) => {
                    let gone = file.unstaged.remove(n as usize);
                    let (added, removed) = counts(std::slice::from_ref(&gone));
                    lost.push(GitLost { path: item.path.clone(), added, removed });
                }
                None => {
                    let (added, removed) = file.lines();
                    lost.push(GitLost { path: item.path.clone(), added, removed });
                    file.staged.clear();
                    file.unstaged.clear();
                    file.binary = false;
                }
            }
        }
        tree.files.retain(|f| f.changed());
        Ok(GitDiscarded { discarded: lost.len() as u32, failed: Vec::<GitDiscardFailure>::new(), lost, status: tree.status() })
    }

    /// Commits what is staged: the staged hunks leave the files, the log grows and so does `ahead`.
    pub fn commit(&mut self, place: &Place, message: &str, now: i64, offset: i32) -> Result<GitCommitted, String> {
        let time = iso_at(now, offset);
        let tree = self.writable(place)?;
        let staged: Vec<&DFile> = tree.files.iter().filter(|f| !f.staged.is_empty()).collect();
        if staged.is_empty() {
            return Err("nothing is staged".into());
        }
        let (added, removed) = staged.iter().fold((0, 0), |(a, r), f| {
            let (fa, fr) = counts(&f.staged);
            (a + fa, r + fr)
        });
        let files = staged.len() as u32;
        self.made += 1;
        let short = format!("e7d3a{:02x}", 0x91 + self.made);
        let subject = message.lines().next().unwrap_or("").trim().to_string();
        let made = commit(&short, &subject, None, time, (added, removed), files, false);
        let tree = self.tree_mut(place)?;
        for file in &mut tree.files {
            if !file.staged.is_empty() {
                file.staged.clear();
                file.new = false;
            }
        }
        tree.files.retain(|f| f.changed());
        tree.head = short;
        match place {
            None => tree.ahead += 1,
            Some(_) => tree.ahead_of_base += 1,
        }
        let reference = place.clone().unwrap_or_else(|| "main".into());
        let status = tree.status();
        self.logs.entry(reference.clone()).or_default().insert(0, made.clone());
        if let Some(branch) = self.branches.iter_mut().find(|b| b.name == reference) {
            branch.last_commit = GitLastCommit { short: made.short.clone(), subject: made.subject.clone(), time: made.time.clone() };
            if place.is_none() {
                branch.ahead += 1;
            }
        }
        Ok(GitCommitted { commit: made, status })
    }

    /// A page of a log: `cursor` is `<head>:<skip>`.
    pub fn log(&self, reference: &str, base: Option<&str>, limit: u32, cursor: Option<&str>) -> GitLog {
        let all = self.logs.get(reference).cloned().unwrap_or_default();
        let hidden: Vec<String> = base.and_then(|b| self.logs.get(b)).map(|l| l.iter().map(|c| c.hash.clone()).collect()).unwrap_or_default();
        let mut own: Vec<GitCommit> = all.into_iter().filter(|c| !hidden.contains(&c.hash)).collect();
        // The remote's own log is not in the sample: "not on origin/main" is the commits the folder is ahead by.
        if base.is_some_and(|b| b.starts_with("origin/")) {
            own.truncate(self.folder_ahead() as usize);
        }
        let skip = cursor.and_then(|c| c.rsplit_once(':')).and_then(|(_, n)| n.parse::<usize>().ok()).unwrap_or(0);
        let page: Vec<GitCommit> = own.iter().skip(skip).take(limit as usize).cloned().collect();
        let head = own.first().map(|c| c.hash.clone()).unwrap_or_default();
        let next = (skip + page.len() < own.len()).then(|| format!("{head}:{}", skip + page.len()));
        GitLog { reference: reference.into(), head, base: base.map(str::to_string), commits: page, next_cursor: next }
    }

    pub fn branches(&self) -> GitBranches {
        GitBranches { current: Some("main".into()), detached: false, remotes: vec!["origin".into()], branches: self.branches.clone(), truncated: false }
    }

    /// One commit with a plausible list of files that add up to its figures.
    pub fn show(&self, hash: &str) -> Result<GitShow, String> {
        let found = self.logs.values().flatten().find(|c| c.hash == hash).cloned().ok_or_else(|| format!("there is no commit {hash}"))?;
        let first = found.added / found.files.max(1);
        let file = |path: &str, added: u32, removed: u32| GitFile { path: path.into(), old_path: None, index: "M".into(), worktree: String::new(), added, removed, binary: false, agents: vec![] };
        let files = vec![file("src/http/mod.rs", first, found.removed / 2), file("docs/api.md", found.added - first, found.removed - found.removed / 2)];
        Ok(GitShow { commit: found, body: String::new(), files, truncated: false })
    }
}

#[cfg(test)]
mod tests {
    use super::{DEV2_BRANCH, DEV3_BRANCH, DEV4_BRANCH, DemoGit, Place, diff_hash, reindexed};
    use core::prelude::v1::test;
    use metal_protocol::{GitDiffSide, GitItem};

    fn demo() -> DemoGit {
        DemoGit::new(1_796_656_800, 3600)
    }

    fn whole(path: &str) -> GitItem {
        GitItem { path: path.into(), hunk: None, diff_hash: None }
    }

    #[test]
    fn the_folder_matches_the_design_sample() {
        let git = demo();
        let status = git.status(&None).unwrap();
        let rows: Vec<(&str, &str, &str)> = status.files.iter().map(|f| (f.path.as_str(), f.index.as_str(), f.worktree.as_str())).collect();
        assert_eq!(rows, [("Cargo.toml", "M", ""), ("docs/api.md", "", "M"), ("notes/scratch.md", "", "?"), ("src/http/mod.rs", "M", "M")]);
        let mod_rs = status.files.iter().find(|f| f.path == "src/http/mod.rs").unwrap();
        assert_eq!((mod_rs.added, mod_rs.removed), (10, 2));
        assert_eq!(mod_rs.agents, ["Leader #1"]);
        assert_eq!((status.ahead, status.upstream.as_deref(), status.current.as_deref()), (2, Some("origin/main"), Some("main")));
        assert!(status.can_write && status.working_agents.len() == 2);
        assert_eq!(git.folder_counts(), (3, 2));
        assert_eq!(git.folder_lines(), (26, 3, 4));
    }

    #[test]
    fn the_worktree_of_the_working_agent_is_read_only_and_the_other_is_clean() {
        let git = demo();
        let status = git.status(&Some(DEV2_BRANCH.into())).unwrap();
        assert!(!status.can_write);
        assert_eq!((status.base.as_deref(), status.ahead_of_base), (Some("main"), 2));
        assert_eq!(status.files.len(), 4);
        assert!(status.files.iter().any(|f| f.binary && f.worktree == "?"));
        let clean = git.status(&Some(DEV3_BRANCH.into())).unwrap();
        assert!(clean.can_write && clean.files.is_empty());
        assert_eq!(git.status(&Some("nope".into())).unwrap_err(), "there is no worktree for branch nope");
        let mut git = demo();
        let err = git.stage(&Some(DEV2_BRANCH.into()), &[whole("src/limits/store.rs")]).unwrap_err();
        assert_eq!(err, "Developer #2 is working in metal/run-7/developer-2. Metal changes nothing there while an agent works in it.");
        assert!(git.discard(&Some(DEV2_BRANCH.into()), &[whole("src/limits/store.rs")]).is_err());
    }

    #[test]
    fn diffs_have_numbered_lines_and_a_hash_that_follows_the_content() {
        let git = demo();
        let diff = git.diff(&None, "src/http/mod.rs", GitDiffSide::Unstaged).unwrap();
        assert_eq!(diff.hunks.len(), 1);
        assert_eq!(diff.hunks[0].header, "@@ -14,9 +14,15 @@ pub fn router(state: AppState) -> Router");
        assert_eq!((diff.added, diff.removed), (8, 2));
        let staged = git.diff(&None, "src/http/mod.rs", GitDiffSide::Staged).unwrap();
        assert_eq!((staged.hunks.len(), staged.added, staged.removed), (1, 2, 0));
        assert_ne!(diff.hash, staged.hash);
        assert_eq!(diff.hash.len(), 12);
        let image = git.diff(&Some(DEV2_BRANCH.into()), "assets/limits.png", GitDiffSide::Unstaged).unwrap();
        assert!(image.binary && image.hunks.is_empty() && image.notice.as_deref() == Some("Binary file: not shown."));
        assert_eq!(diff_hash(&reindexed(&[])), diff_hash(&[]));
    }

    #[test]
    fn staging_and_unstaging_move_files_and_hunks() {
        let mut git = demo();
        let status = git.stage(&None, &[whole("docs/api.md")]).unwrap();
        let api = status.files.iter().find(|f| f.path == "docs/api.md").unwrap();
        assert_eq!((api.index.as_str(), api.worktree.as_str()), ("M", ""));
        let status = git.unstage(&None, &[whole("Cargo.toml")]).unwrap();
        let cargo = status.files.iter().find(|f| f.path == "Cargo.toml").unwrap();
        assert_eq!((cargo.index.as_str(), cargo.worktree.as_str()), ("", "M"));
        // The untracked file is added to the index and back.
        let status = git.stage(&None, &[whole("notes/scratch.md")]).unwrap();
        assert_eq!(status.files.iter().find(|f| f.path == "notes/scratch.md").unwrap().index, "A");
        let status = git.unstage(&None, &[whole("notes/scratch.md")]).unwrap();
        assert_eq!(status.files.iter().find(|f| f.path == "notes/scratch.md").unwrap().worktree, "?");
        // A hunk with the right hash moves; a stale hash is refused.
        let diff = git.diff(&None, "src/http/mod.rs", GitDiffSide::Unstaged).unwrap();
        let stale = GitItem { path: "src/http/mod.rs".into(), hunk: Some(0), diff_hash: Some("000000000000".into()) };
        assert_eq!(git.stage(&None, &[stale]).unwrap_err(), "src/http/mod.rs changed since you looked at it. Reload the diff.");
        let item = GitItem { path: "src/http/mod.rs".into(), hunk: Some(0), diff_hash: Some(diff.hash) };
        let status = git.stage(&None, &[item]).unwrap();
        let file = status.files.iter().find(|f| f.path == "src/http/mod.rs").unwrap();
        assert_eq!((file.index.as_str(), file.worktree.as_str()), ("M", ""));
        assert_eq!(git.diff(&None, "src/http/mod.rs", GitDiffSide::Staged).unwrap().hunks.len(), 2);
        assert!(git.stage(&None, &[whole("nothing.rs")]).is_err());
    }

    #[test]
    fn a_commit_takes_the_staged_files_and_grows_the_log() {
        let mut git = demo();
        let before = git.log("main", None, 50, None).commits.len();
        let done = git.commit(&None, "Wire RateLimitLayer into the public router\n\nLimits only /v1/*.", 1_796_656_800, 3600).unwrap();
        assert_eq!(done.commit.subject, "Wire RateLimitLayer into the public router");
        assert_eq!((done.commit.files, done.commit.added, done.commit.removed), (2, 3, 0));
        assert_eq!(done.status.ahead, 3);
        let paths: Vec<&str> = done.status.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["docs/api.md", "notes/scratch.md", "src/http/mod.rs"]);
        assert!(done.status.files.iter().all(|f| f.index.is_empty()));
        let log = git.log("main", None, 50, None);
        assert_eq!(log.commits.len(), before + 1);
        assert_eq!(log.commits[0].short, done.commit.short);
        assert_eq!(git.branches().branches[0].ahead, 3);
        assert_eq!(git.commit(&None, "again", 1_796_656_800, 3600).unwrap_err(), "nothing is staged");
        assert_eq!(git.folder_ahead(), 3);
    }

    #[test]
    fn discard_checks_every_path_first_and_says_what_was_lost() {
        let mut git = demo();
        let err = git.discard(&None, &[whole("docs/api.md"), whole("docs/old.md")]).unwrap_err();
        assert_eq!(err, "docs/old.md has no changes to discard (the list was out of date). Nothing was discarded.");
        assert!(git.status(&None).unwrap().files.iter().any(|f| f.path == "docs/api.md"));
        let done = git.discard(&None, &[whole("docs/api.md"), whole("notes/scratch.md")]).unwrap();
        assert_eq!(done.discarded, 2);
        assert_eq!(done.lost.iter().map(|l| (l.path.as_str(), l.added, l.removed)).collect::<Vec<_>>(), [("docs/api.md", 3, 1), ("notes/scratch.md", 12, 0)]);
        assert_eq!(done.status.files.len(), 2);
        // A hunk goes alone.
        let diff = git.diff(&None, "src/http/mod.rs", GitDiffSide::Unstaged).unwrap();
        let item = GitItem { path: "src/http/mod.rs".into(), hunk: Some(0), diff_hash: Some(diff.hash) };
        let done = git.discard(&None, &[item]).unwrap();
        assert_eq!(done.lost[0].added, 8);
        let file = done.status.files.iter().find(|f| f.path == "src/http/mod.rs").unwrap();
        assert_eq!((file.index.as_str(), file.worktree.as_str(), file.added), ("M", "", 2));
    }

    #[test]
    fn logs_page_with_a_cursor_and_exclude_the_base() {
        let git = demo();
        let first = git.log("main", None, 3, None);
        assert_eq!(first.commits.len(), 3);
        let cursor = first.next_cursor.clone().expect("more");
        assert!(cursor.ends_with(":3"));
        let second = git.log("main", None, 3, Some(&cursor));
        assert_eq!(second.commits[0].short, "7a02f6d");
        let last = git.log("main", None, 50, Some("x:6"));
        assert_eq!(last.commits.len(), 2);
        assert!(last.next_cursor.is_none());
        // An agent branch against main lists only its own commits.
        let own = git.log(DEV2_BRANCH, Some("main"), 50, None);
        assert_eq!(own.commits.len(), 2);
        assert_eq!(own.commits[0].agent_name.as_deref(), Some("Developer #2"));
        assert_eq!(own.commits[0].run_id.as_deref(), Some("run-7"));
        assert!(git.log("nothing", None, 50, None).commits.is_empty());
        let unpushed = git.log("main", Some("origin/main"), 3, None);
        assert_eq!(unpushed.commits.iter().map(|c| c.short.as_str()).collect::<Vec<_>>(), ["3b1f6c0", "88d0e41"]);
    }

    #[test]
    fn every_commit_of_the_sample_has_its_own_hash() {
        let git = demo();
        let mut seen = std::collections::HashSet::new();
        for (branch, log) in &git.logs {
            for c in log {
                assert!(c.hash.len() == 40 && c.hash.chars().all(|ch| ch.is_ascii_hexdigit()), "{} is not a hash", c.hash);
                assert!(c.hash.starts_with(&c.short), "{} does not start with {}", c.hash, c.short);
                // The same commit shared by two branches (main's tail under fix/cors-preflight) is one hash.
                if !seen.insert(c.hash.clone()) {
                    assert!(git.logs.iter().filter(|(b, _)| *b != branch).any(|(_, l)| l.iter().any(|o| o.hash == c.hash && o.subject == c.subject)), "duplicate {}", c.hash);
                }
            }
        }
        let unique: std::collections::HashSet<&str> = git.logs.values().flatten().map(|c| c.short.as_str()).collect();
        assert_eq!(unique.len(), seen.len(), "one hash per short hash, and the other way round");
        assert!(seen.len() >= 10);
    }

    #[test]
    fn the_branches_are_the_worktrees_and_two_plain_ones() {
        let git = demo();
        let branches = git.branches();
        assert_eq!(branches.branches.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["main", DEV2_BRANCH, DEV3_BRANCH, DEV4_BRANCH, "release/0.13", "fix/cors-preflight"]);
        assert!(branches.branches[1].in_use && !branches.branches[2].in_use);
        assert_eq!(branches.branches[1].lines.map(|l| (l.added, l.removed)), Some((214, 38)));
        let place: Place = None;
        assert!(git.show(&git.log("main", None, 1, None).commits[0].hash).is_ok());
        assert!(git.show("nope").is_err());
        let _ = place;
    }
}
