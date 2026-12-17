//! Demo mode's stand-in for the sidecar (`METAL_DEMO=1`): answers the app's requests from the sample
//! of `demo.rs`, the way the real sidecar would, as protocol lines. Requests whose effect is obvious
//! change the sample (answering a question, resolving an approval, moving a task, pausing an agent,
//! writing to Master); everything else is refused with [`NOTHING_SENT`], which the window shows as a
//! notice. Nothing leaves the process.

use metal_protocol as proto;
use proto::{AgentInfo, AgentStatus, ApprovalDecision, ApprovalStatus, Command, Event, QuestionStatus, TaskStatus};
use serde_json::{Value, json};

use crate::demo::{self, Demo};
use crate::demo_chat::DemoChat;
use crate::demo_git::DemoGit;
use crate::demo_usage;

/// What a request that does nothing in demo mode is answered with.
pub const NOTHING_SENT: &str = "Demo mode: nothing was sent.";

/// True for the text of the notice above (the window shows it as information, not as an error).
pub fn is_demo_notice(text: &str) -> bool {
    text == NOTHING_SENT
}

/// The handler `Sidecar::demo` runs for every request. `stream` is where the window reads lines from, so
/// a reply can arrive over time.
pub fn handler(now: i64, stream: async_channel::Sender<String>) -> crate::sidecar::DemoHandler {
    let mut server = DemoServer::new(demo::build(now), now);
    server.chat = DemoChat::new(Some(stream));
    Box::new(move |id, command| server.handle(id, command))
}

/// The sample as it is now, and what changed in it.
pub struct DemoServer {
    demo: Demo,
    now: i64,
    /// When the sample was built: what happens later is stamped with the time that has passed since.
    started: std::time::Instant,
    next_seq: u32,
    /// How many times the clock has ticked (`Hello`, once per 30 seconds of the window).
    ticks: usize,
    /// The files, logs and branches of the Code area.
    git: DemoGit,
    /// A New session ended the live run: nothing runs, so the figures stop growing.
    quiet: bool,
    /// Messages to agents, their queues and streamed replies.
    chat: DemoChat,
}

fn line(value: Value) -> String {
    value.to_string()
}

fn ok(id: u64, result: Value) -> String {
    line(json!({ "id": id, "ok": true, "result": result }))
}

/// An error answer with the sentence the real sidecar would give.
fn failed(id: u64, error: &str) -> String {
    line(json!({ "id": id, "ok": false, "error": error }))
}

/// An answer that is the result or the error sentence.
fn answer<T: serde::Serialize>(id: u64, result: Result<T, String>) -> String {
    match result {
        Ok(value) => ok(id, serde_json::to_value(value).expect("a git answer serializes")),
        Err(error) => failed(id, &error),
    }
}

fn refused(id: u64) -> String {
    line(json!({ "id": id, "ok": false, "error": NOTHING_SENT }))
}

fn event(event: &Event) -> String {
    serde_json::to_string(event).expect("events always serialize")
}

impl DemoServer {
    pub fn new(demo: Demo, now: i64) -> Self {
        let next_seq = demo.events.values().flatten().map(|e| e.seq).max().unwrap_or(0) + 1;
        let git = DemoGit::new(now, demo::local_offset_of(&demo));
        Self { demo, now, started: std::time::Instant::now(), next_seq, ticks: 0, git, quiet: false, chat: DemoChat::new(None) }
    }

    /// After a change to the project folder or a worktree: the summary and the folder's lines move,
    /// and the app is told what changed (`git.updated`, `lines.updated`), as the sidecar would.
    fn git_changed(&mut self, place: &Option<String>, out: &mut Vec<String>) {
        let (dirty, staged) = self.git.folder_counts();
        let (added, removed, files) = self.git.folder_lines();
        let (ahead, head) = (self.git.folder_ahead(), self.git.folder_head());
        if let Some(summary) = self.demo.snapshot.git.as_mut() {
            (summary.dirty, summary.staged, summary.ahead, summary.head) = (dirty, staged, ahead, Some(head));
            out.push(event(&Event::GitUpdated { summary: summary.clone(), changed: vec![place.clone()] }));
        }
        if let Some(lines) = self.demo.snapshot.lines.as_mut() {
            let figure = &mut lines.project_folder.figure;
            (figure.added, figure.removed, figure.files) = (added as u64, removed as u64, files as u64);
            out.push(event(&Event::LinesUpdated { lines: lines.clone() }));
        }
    }

    /// The time of a change, now, as the sample writes times.
    fn time(&self) -> String {
        demo::iso_at(self.now + self.started.elapsed().as_secs() as i64, demo::local_offset())
    }

    fn agent_mut(&mut self, id: &str) -> Option<&mut AgentInfo> {
        self.demo.snapshot.agents.iter_mut().find(|a| a.id == id)
    }

    /// Sets an agent's status and reports it.
    fn set_status(&mut self, id: &str, status: AgentStatus, out: &mut Vec<String>) {
        if let Some(agent) = self.agent_mut(id) {
            agent.status = status;
            if status == AgentStatus::Stopped {
                agent.ending = Some("stopped".into());
            }
            out.push(event(&Event::AgentUpdated { agent: agent.clone() }));
        }
    }

    /// Adds a line to an agent's transcript and reports it.
    fn say(&mut self, agent_id: &str, kind: proto::EventKind, text: String, out: &mut Vec<String>) {
        let entry = proto::AgentEvent { agent_id: agent_id.to_string(), seq: self.next_seq, time: self.time(), kind, text, tool: None, from: None, block_id: None, call_id: None, attachments: vec![] };
        self.next_seq += 1;
        self.demo.events.entry(agent_id.to_string()).or_default().push(entry.clone());
        out.push(event(&Event::AgentEvent { entry }));
    }

    /// The answer to a queue request: the response, then the events it caused.
    fn chat_answer(id: u64, result: Result<Vec<String>, String>) -> Vec<String> {
        match result {
            Ok(lines) => std::iter::once(ok(id, Value::Null)).chain(lines).collect(),
            Err(error) => vec![failed(id, &error)],
        }
    }

    /// The versions of a note, newest first.
    fn versions(&self, scope: proto::NoteScope, role: Option<String>, path: String) -> Option<&Vec<proto::NoteVersion>> {
        let key = (scope, role, path);
        self.demo.note_versions.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// One tick of the demo clock: the live usage grows a little and is sent as `usage.updated`.
    pub fn tick(&mut self, now: i64) -> Vec<String> {
        let offset = demo::local_offset_of(&self.demo);
        let Some(usage) = self.demo.snapshot.usage.as_mut().filter(|_| !self.quiet) else { return Vec::new() };
        let event_usage = demo_usage::tick(usage, now, offset, self.ticks);
        self.ticks += 1;
        vec![event(&Event::UsageUpdated { usage: event_usage })]
    }

    /// `search.query` over the sample: every word of the query must occur (case folded) in a line of a
    /// transcript, a message, a note or an artifact, newest first. A plain substring scan; the real
    /// sidecar folds accents as well.
    fn search(&self, query: &str, kinds: &[proto::SearchKind], limit: u32, search_id: u32) -> proto::SearchResult {
        use proto::{SearchHit, SearchKind};
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
        let matches = |text: &str| -> bool {
            let folded = text.to_lowercase();
            !words.is_empty() && words.iter().all(|w| folded.contains(w.as_str()))
        };
        let count = |text: &str| -> u32 {
            let folded = text.to_lowercase();
            words.first().map_or(0, |w| folded.matches(w.as_str()).count() as u32)
        };
        // At most 160 characters around the first match, with an ellipsis where the text goes on.
        let snippet = |text: &str| -> String {
            let chars: Vec<char> = text.chars().collect();
            if chars.len() <= 160 {
                return text.to_string();
            }
            let lower: String = text.to_lowercase();
            let first = words.iter().filter_map(|w| lower.find(w.as_str())).min().unwrap_or(0);
            let at = text[..first.min(text.len())].chars().count();
            let from = at.saturating_sub(60);
            let to = (from + 160).min(chars.len());
            format!("{}{}{}", if from > 0 { "\u{2026}" } else { "" }, chars[from..to].iter().collect::<String>(), if to < chars.len() { "\u{2026}" } else { "" })
        };
        let name_of = |agent_id: &str| self.demo.snapshot.agents.iter().find(|a| a.id == agent_id).map(|a| a.name.clone());
        let cap = limit as usize;
        let mut truncated = false;
        let mut hits: Vec<SearchHit> = Vec::new();
        let mut push = |hit: SearchHit, hits: &mut Vec<SearchHit>, kind_count: &mut usize| {
            if *kind_count >= cap {
                truncated = true;
            } else {
                *kind_count += 1;
                hits.push(hit);
            }
        };
        if kinds.contains(&SearchKind::Activity) {
            let mut lines: Vec<&proto::AgentEvent> = self.demo.events.values().flatten().filter(|e| matches(&e.text)).collect();
            lines.sort_by_key(|e| std::cmp::Reverse(e.seq));
            let mut n = 0;
            for e in lines {
                let who = name_of(&e.agent_id);
                let title = format!("{} says", who.clone().unwrap_or_else(|| e.agent_id.clone()));
                push(SearchHit { kind: SearchKind::Activity, agent_id: Some(e.agent_id.clone()), agent_name: who, seq: Some(i64::from(e.seq)), time: Some(e.time.clone()), title, snippet: snippet(&e.text), count: 1, scope: None, role: None, path: None }, &mut hits, &mut n);
            }
        }
        if kinds.contains(&SearchKind::Message) {
            let mut list: Vec<&proto::Message> = self.demo.snapshot.messages.iter().filter(|m| matches(&m.text)).collect();
            list.sort_by_key(|m| std::cmp::Reverse(m.seq));
            let mut n = 0;
            for m in list {
                let title = format!("{} to {} ({})", m.from, m.to, format!("{:?}", m.kind).to_lowercase());
                push(SearchHit { kind: SearchKind::Message, agent_id: m.from_id.clone(), agent_name: Some(m.from.clone()), seq: Some(m.seq), time: Some(m.time.clone()), title, snippet: snippet(&m.text), count: 1, scope: None, role: None, path: None }, &mut hits, &mut n);
            }
        }
        if kinds.contains(&SearchKind::Note) {
            let mut found: Vec<(u32, SearchHit)> = Vec::new();
            for note in &self.demo.snapshot.notes {
                let key = (note.scope, note.role.clone(), note.path.clone());
                let Some(body) = self.demo.note_versions.iter().find(|(k, _)| *k == key).and_then(|(_, v)| v.first()).map(|v| v.body.as_str()) else { continue };
                if matches(body) {
                    let writer = note.writers.last();
                    found.push((count(body), SearchHit { kind: SearchKind::Note, agent_id: writer.and_then(|w| w.agent_id.clone()), agent_name: writer.map(|w| w.name.clone()), seq: None, time: Some(note.updated_at.clone()), title: note.path.clone(), snippet: snippet(body), count: count(body), scope: Some(note.scope), role: note.role.clone(), path: Some(note.path.clone()) }));
                }
            }
            found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
            let mut n = 0;
            for (_, hit) in found {
                push(hit, &mut hits, &mut n);
            }
        }
        if kinds.contains(&SearchKind::Artifact) {
            let mut found: Vec<(u32, SearchHit)> = Vec::new();
            for artifact in &self.demo.snapshot.artifacts {
                let Some(body) = self.demo.artifact_bodies.get(&artifact.name) else { continue };
                if matches(body) {
                    let writer = artifact.writers.last();
                    found.push((count(body), SearchHit { kind: SearchKind::Artifact, agent_id: writer.and_then(|w| w.agent_id.clone()), agent_name: writer.map(|w| w.name.clone()), seq: None, time: Some(artifact.updated_at.clone()), title: artifact.name.clone(), snippet: snippet(body), count: count(body), scope: None, role: None, path: Some(artifact.name.clone()) }));
                }
            }
            found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
            let mut n = 0;
            for (_, hit) in found {
                push(hit, &mut hits, &mut n);
            }
        }
        proto::SearchResult { query: query.to_string(), search_id, took_ms: 2, partial: false, truncated, hits }
    }

    fn master_id(&self) -> Option<String> {
        self.demo.snapshot.agents.iter().rev().find(|a| a.parent_id.is_none()).map(|a| a.id.clone())
    }

    /// "New session" on the sample, as the sidecar does it: the open agents of the run stop, children first, what waits
    /// on them ends, the workflow runs they started stop, and the next run starts with its figures at zero. The agents
    /// move to Past (the app splits the Crew by status), the centre empties.
    fn new_session(&mut self, out: &mut Vec<String>) -> proto::SessionReset {
        let snapshot = &self.demo.snapshot;
        let mut open: Vec<(u32, String)> =
            crate::view::shell::crew_split(&snapshot.agents).live.iter().filter(|a| a.status.is_open()).map(|a| (a.depth, a.id.clone())).collect();
        open.sort_by(|a, b| b.0.cmp(&a.0));
        let ids: Vec<String> = open.into_iter().map(|(_, id)| id).collect();
        let now = self.time();
        for id in &ids {
            if let Some(agent) = self.agent_mut(id) {
                agent.status = AgentStatus::Stopped;
                agent.ending = Some("stopped".into());
                agent.now = "stopped by the user".into();
                out.push(event(&Event::AgentUpdated { agent: agent.clone() }));
            }
        }
        let mine = |id: &str| ids.iter().any(|i| i == id);
        for approval in self.demo.snapshot.approvals.iter_mut().filter(|a| a.status == ApprovalStatus::Pending && mine(&a.agent_id)) {
            approval.status = ApprovalStatus::Cancelled;
            out.push(event(&Event::ApprovalResolved { approval: approval.clone() }));
        }
        for question in self.demo.snapshot.questions.iter_mut().filter(|q| q.status == QuestionStatus::Pending && mine(&q.agent_id)) {
            question.status = QuestionStatus::Expired;
            out.push(event(&Event::QuestionAnswered { question: question.clone() }));
        }
        let mut held = false;
        for hold in self.demo.snapshot.holds.iter_mut().filter(|h| h.status == proto::HoldStatus::Open && mine(&h.agent_id)) {
            hold.status = proto::HoldStatus::Cancelled;
            hold.resolved_at = Some(now.clone());
            held = true;
        }
        if held {
            out.push(event(&Event::HoldsUpdated { holds: self.demo.snapshot.holds.clone() }));
        }
        // What the stopped agents left in the background ends with them.
        let tasks_before = self.demo.snapshot.background_tasks.len();
        self.demo.snapshot.background_tasks.retain(|t| !mine(&t.agent_id));
        if self.demo.snapshot.background_tasks.len() != tasks_before {
            out.push(event(&Event::BackgroundChanged { tasks: self.demo.snapshot.background_tasks.clone() }));
        }
        let mut stopped_runs = Vec::new();
        for run in self.demo.snapshot.workflow_runs.iter_mut().filter(|r| matches!(r.status, proto::RunStatus::Running | proto::RunStatus::Interrupted)) {
            if !run.parent_agent_id.as_deref().is_some_and(mine) {
                continue;
            }
            for step in run.steps.iter_mut().filter(|s| matches!(s.status, proto::StepStatus::Pending | proto::StepStatus::Running | proto::StepStatus::Gate)) {
                step.status = proto::StepStatus::Stopped;
            }
            run.status = proto::RunStatus::Stopped;
            run.ended_at = Some(now.clone());
            run.note = Some("Master closed".into());
            stopped_runs.push(run.id.clone());
            out.push(event(&Event::WorkflowUpdated { run: run.clone() }));
        }
        // No agent holds a slot or waits for one any more.
        for account in self.demo.snapshot.accounts.iter_mut() {
            (account.active, account.queued) = (0, 0);
            out.push(event(&Event::AccountUpdated { account: account.clone() }));
        }
        // The run is over: the next one starts with nothing counted in it.
        self.quiet = true;
        if let Some(usage) = self.demo.snapshot.usage.as_mut() {
            usage.run = proto::RunUsage { id: format!("run-{}", usage.run.number + 1), number: usage.run.number + 1, started_at: Some(now.clone()), totals: proto::UsageTotals::default() };
            (usage.by_role, usage.by_model, usage.by_account, usage.per_minute) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            // The figures of the agents stay (they are in Past now); the event carries only what changed.
            out.push(event(&Event::UsageUpdated { usage: proto::UsageLive { agents: Vec::new(), ..usage.clone() } }));
        }
        if let Some(lines) = self.demo.snapshot.lines.as_mut() {
            lines.run = proto::RunLines { added: 0, removed: 0, files: 0, commits: 0, branches: 0, source: proto::LinesSource::Git, stale: false };
            out.push(event(&Event::LinesUpdated { lines: lines.clone() }));
        }
        let run = self.demo.snapshot.usage.as_ref().map(|u| u.run.id.clone()).unwrap_or_default();
        proto::SessionReset { run, agents: ids, workflow_runs: stopped_runs }
    }

    /// The lines the sidecar would print for one request.
    pub fn handle(&mut self, id: u64, command: Command) -> Vec<String> {
        let mut out = Vec::new();
        match command {
            // The window's heartbeat in demo mode: the busiest agent's turn grows, so the live figures move.
            Command::Hello {} => {
                out.push(ok(id, json!({})));
                out.extend(self.tick(crate::resume_time::now_epoch()));
            }
            Command::UsageReport { from, to, bucket, scope, account, breakdown, limit_kind, .. } => {
                let (Some(usage), params) = (self.demo.snapshot.usage.clone(), demo_usage::ReportParams { from, to, bucket, scope, account, breakdown, limit_kind }) else {
                    return vec![refused(id)];
                };
                let report = demo_usage::report(self.now, demo::local_offset_of(&self.demo), &params, &usage, &self.demo.snapshot.accounts);
                out.push(ok(id, serde_json::to_value(report).expect("a report serializes")));
            }
            Command::SearchQuery { query, kinds, limit, search_id } => {
                let result = self.search(&query, &kinds, limit, search_id);
                out.push(ok(id, serde_json::to_value(result).expect("a search result serializes")));
            }
            Command::UsagePrices {} => out.push(ok(id, serde_json::to_value(demo_usage::prices()).expect("prices serialize"))),
            Command::LinesReport { from, to, bucket, scope, .. } => {
                let report = demo_usage::lines_report(self.now, demo::local_offset_of(&self.demo), &from, &to, bucket, scope);
                out.push(ok(id, serde_json::to_value(report).expect("a report serializes")));
            }
            Command::ProjectOpen { .. } | Command::Snapshot {} => {
                out.push(ok(id, serde_json::to_value(&self.demo.snapshot).expect("the sample serializes")));
            }
            Command::AgentEvents { agent_id } => {
                let events = self.demo.events.get(&agent_id).cloned().unwrap_or_default();
                out.push(ok(id, serde_json::to_value(events).expect("events serialize")));
            }
            Command::SessionNew {} => {
                let reset = self.new_session(&mut out);
                out.push(ok(id, serde_json::to_value(reset).expect("a reset serializes")));
            }
            Command::MasterSend { text, attachments, now } => {
                // Only an open Master takes a message; after a New session the next real one would start a new Master.
                match self.master_id().filter(|m| self.demo.snapshot.agents.iter().any(|a| &a.id == m && a.status.is_open())) {
                    Some(master) => {
                        out.push(ok(id, json!({})));
                        let time = self.time();
                        out.extend(self.chat.send(&mut self.demo, &mut self.next_seq, &time, &master, text, attachments, now));
                    }
                    None => {
                        out.push(ok(id, json!({})));
                        out.push(event(&Event::Log { level: proto::LogLevel::Warn, message: NOTHING_SENT.into() }));
                    }
                }
            }
            Command::AgentSend { agent_id, text, attachments, now } => {
                out.push(ok(id, json!({})));
                let time = self.time();
                out.extend(self.chat.send(&mut self.demo, &mut self.next_seq, &time, &agent_id, text, attachments, now));
            }
            Command::QueueEdit { agent_id, id: queued, text } => out.extend(Self::chat_answer(id, self.chat.queue_edit(&mut self.demo, &agent_id, &queued, text))),
            Command::QueueRemove { agent_id, id: queued } => out.extend(Self::chat_answer(id, self.chat.queue_remove(&mut self.demo, &agent_id, &queued))),
            Command::QueueSendNow { agent_id, id: queued } => {
                let time = self.time();
                let sent = self.chat.queue_send_now(&mut self.demo, &mut self.next_seq, &time, &agent_id, &queued);
                out.extend(Self::chat_answer(id, sent));
            }
            Command::AgentToolDetail { agent_id, call_id } => out.push(answer(id, DemoChat::tool_detail(&self.demo, &agent_id, &call_id))),
            Command::AgentPause { agent_id } => {
                self.set_status(&agent_id, AgentStatus::Paused, &mut out);
                out.push(ok(id, Value::Null));
            }
            Command::AgentResume { agent_id } => {
                self.set_status(&agent_id, AgentStatus::Running, &mut out);
                out.push(ok(id, Value::Null));
            }
            Command::AgentInterrupt { agent_id } => {
                self.set_status(&agent_id, AgentStatus::Idle, &mut out);
                out.push(ok(id, Value::Null));
            }
            Command::AgentStop { agent_id } => {
                self.set_status(&agent_id, AgentStatus::Stopped, &mut out);
                out.push(ok(id, Value::Null));
            }
            Command::BackgroundStop { agent_id, task_id, notify } => {
                let tasks = &mut self.demo.snapshot.background_tasks;
                match tasks.iter().position(|t| t.agent_id == agent_id && t.task_id == task_id) {
                    Some(at) => {
                        let task = tasks.remove(at);
                        let left = tasks.clone();
                        out.push(ok(id, Value::Null));
                        // The real task takes a moment to end: the row says "stopping\u{2026}" until then.
                        self.chat.after(1200, vec![event(&Event::BackgroundChanged { tasks: left })], &mut out);
                        if notify {
                            let note = format!("You stopped my background task \u{2018}{}\u{2019}.", task.description);
                            self.say(&agent_id, proto::EventKind::System, note, &mut out);
                        }
                    }
                    None => out.push(failed(id, "That background task has already ended.")),
                }
            }
            Command::AgentRestart { agent_id } => match self.demo.snapshot.agents.iter().find(|a| a.id == agent_id) {
                Some(agent) if agent.status.is_open() => {
                    if let Some(agent) = self.agent_mut(&agent_id) {
                        agent.role_stale = false;
                        out.push(event(&Event::AgentUpdated { agent: agent.clone() }));
                    }
                    // The session ends and starts again: what it started in the background ends with it.
                    let before = self.demo.snapshot.background_tasks.len();
                    self.demo.snapshot.background_tasks.retain(|t| t.agent_id != agent_id);
                    out.push(ok(id, Value::Null));
                    if self.demo.snapshot.background_tasks.len() != before {
                        out.push(event(&Event::BackgroundChanged { tasks: self.demo.snapshot.background_tasks.clone() }));
                    }
                }
                _ => out.push(failed(id, "Only an open agent can be restarted.")),
            },
            Command::ApprovalResolve { approval_id, decision } => {
                let status = if decision == ApprovalDecision::Deny { ApprovalStatus::Denied } else { ApprovalStatus::Allowed };
                let found = self.demo.snapshot.approvals.iter_mut().find(|a| a.id == approval_id).map(|a| {
                    a.status = status;
                    (a.clone(), a.agent_id.clone())
                });
                match found {
                    Some((approval, agent_id)) => {
                        out.push(event(&Event::ApprovalResolved { approval }));
                        self.set_status(&agent_id, AgentStatus::Running, &mut out);
                        out.push(ok(id, Value::Null));
                    }
                    None => out.push(refused(id)),
                }
            }
            Command::QuestionAnswer { question_id, text } => {
                let found = self.demo.snapshot.questions.iter_mut().find(|q| q.id == question_id).map(|q| {
                    q.status = QuestionStatus::Answered;
                    q.answer = Some(text);
                    (q.clone(), q.agent_id.clone())
                });
                match found {
                    Some((question, agent_id)) => {
                        out.push(event(&Event::QuestionAnswered { question }));
                        self.set_status(&agent_id, AgentStatus::Running, &mut out);
                        out.push(ok(id, Value::Null));
                    }
                    None => out.push(refused(id)),
                }
            }
            // Looking at the worktrees again changes nothing in the sample.
            Command::WorktreesRefresh {} => out.push(ok(id, Value::Null)),
            // Approving the setup command: it is approved for good, as in the sidecar, and the app is told.
            Command::WorktreeSetupApprove { command } => match self.demo.snapshot.worktree_setup.as_mut() {
                Some(setup) if setup.command.as_deref() == Some(command.as_str()) => {
                    setup.approved = true;
                    out.push(event(&Event::WorktreeSetupUpdated { setup: setup.clone() }));
                    out.push(ok(id, Value::Null));
                }
                _ => out.push(failed(id, "The setup command in .metal/project.toml has changed. Review it and approve again.")),
            },
            // The Code area: reads come from the sample; stage, unstage, commit and discard change it.
            Command::GitRefresh {} => out.push(ok(id, Value::Null)),
            Command::GitStatus { branch } => out.push(answer(id, self.git.status(&branch))),
            Command::GitDiff { branch, path, side, .. } => out.push(answer(id, self.git.diff(&branch, &path, side))),
            Command::GitShow { hash, .. } => out.push(answer(id, self.git.show(&hash))),
            Command::GitLog { reference, base, limit, cursor } => out.push(answer(id, Ok::<_, String>(self.git.log(&reference, base.as_deref(), limit, cursor.as_deref())))),
            Command::GitBranches {} => out.push(answer(id, Ok::<_, String>(self.git.branches()))),
            Command::GitStage { branch, items } => {
                let result = self.git.stage(&branch, &items);
                out.push(answer(id, result.clone()));
                if result.is_ok() {
                    self.git_changed(&branch, &mut out);
                }
            }
            Command::GitUnstage { branch, items } => {
                let result = self.git.unstage(&branch, &items);
                out.push(answer(id, result.clone()));
                if result.is_ok() {
                    self.git_changed(&branch, &mut out);
                }
            }
            Command::GitDiscard { branch, items } => {
                let result = self.git.discard(&branch, &items);
                let good = result.is_ok();
                out.push(answer(id, result));
                if good {
                    self.git_changed(&branch, &mut out);
                }
            }
            Command::GitCommit { branch, message } => {
                let result = self.git.commit(&branch, &message, crate::resume_time::now_epoch(), demo::local_offset_of(&self.demo));
                let good = result.is_ok();
                out.push(answer(id, result));
                if good {
                    self.git_changed(&branch, &mut out);
                }
            }
            // Everything that leaves the machine, and moving HEAD, is refused with the demo notice.
            Command::GitSwitch { .. } | Command::GitBranchCreate { .. } | Command::GitFetch {} | Command::GitPull {} | Command::GitPush { .. } | Command::GitPr { .. } => out.push(refused(id)),
            Command::AccountResume { account } => {
                if let Some(state) = self.demo.snapshot.accounts.iter_mut().find(|a| a.name == account) {
                    state.paused = false;
                    state.pause_reason = None;
                    state.resumes_at = None;
                    out.push(event(&Event::AccountUpdated { account: state.clone() }));
                }
                out.push(ok(id, Value::Null));
            }
            Command::TaskCreate { title, detail, .. } => {
                let new_id = self.demo.snapshot.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
                let time = self.time();
                let task = proto::Task {
                    id: new_id,
                    title,
                    detail: Some(detail).filter(|d| !d.trim().is_empty()),
                    status: TaskStatus::Todo,
                    owner_id: None,
                    owner: None,
                    created_by: "You".into(),
                    note: None,
                    created_at: time.clone(),
                    updated_at: time,
                    needs: Vec::new(),
                    files: Vec::new(),
                    tier: None,
                    design: Default::default(),
                    needs_design: false,
                };
                self.demo.snapshot.tasks.push(task.clone());
                out.push(ok(id, json!({ "id": new_id })));
                out.push(event(&Event::TaskUpdated { task }));
            }
            Command::TaskUpdate { id: task_id, title, detail, status, note, .. } => {
                let time = self.time();
                match self.demo.snapshot.tasks.iter_mut().find(|t| t.id == task_id) {
                    Some(task) => {
                        if let Some(title) = title {
                            task.title = title;
                        }
                        if let Some(detail) = detail {
                            task.detail = Some(detail).filter(|d| !d.trim().is_empty());
                        }
                        if let Some(status) = status {
                            task.status = status;
                        }
                        if let Some(note) = note {
                            task.note = Some(note);
                        }
                        task.updated_at = time;
                        out.push(ok(id, json!({})));
                        out.push(event(&Event::TaskUpdated { task: task.clone() }));
                    }
                    None => out.push(refused(id)),
                }
            }
            Command::TaskDelete { id: task_id } => {
                self.demo.snapshot.tasks.retain(|t| t.id != task_id);
                out.push(ok(id, json!({})));
                out.push(event(&Event::TasksRemoved { ids: vec![task_id] }));
            }
            Command::TasksClearDone {} => {
                let ids: Vec<u64> = self.demo.snapshot.tasks.iter().filter(|t| t.status == TaskStatus::Done).map(|t| t.id).collect();
                self.demo.snapshot.tasks.retain(|t| t.status != TaskStatus::Done);
                out.push(ok(id, json!({ "removed": ids.len() })));
                out.push(event(&Event::TasksRemoved { ids }));
            }
            // Reading is harmless: notes, their history, artifacts and role prompts come from the sample.
            Command::MemoryRead { scope, role, path } => match self.versions(scope, role, path).and_then(|v| v.first()) {
                Some(version) => out.push(ok(id, json!({ "body": version.body }))),
                None => out.push(refused(id)),
            },
            Command::MemoryHistory { scope, role, path } => match self.versions(scope, role, path) {
                Some(versions) => out.push(ok(id, json!({ "versions": versions }))),
                None => out.push(refused(id)),
            },
            Command::ArtifactRead { name } => match self.demo.artifact_bodies.get(&name) {
                Some(body) => out.push(ok(id, json!({ "body": body, "truncated": false }))),
                None => out.push(refused(id)),
            },
            Command::DesignSkip { task_id } => {
                let time = self.time();
                match self.demo.snapshot.tasks.iter_mut().find(|t| t.id == task_id) {
                    Some(task) => {
                        task.design = metal_protocol::TaskDesign::Skipped;
                        task.updated_at = time.clone();
                        out.push(ok(id, json!({})));
                        out.push(event(&Event::TaskUpdated { task: task.clone() }));
                        for shot in self.demo.snapshot.screenshots.iter_mut().filter(|s| s.kind == metal_protocol::ScreenshotKind::Mockup && s.status == metal_protocol::ScreenshotStatus::Pending && s.task_ids.contains(&task_id)) {
                            shot.status = metal_protocol::ScreenshotStatus::Skipped;
                            shot.waiting = false;
                            shot.decided_at = Some(time.clone());
                        }
                        out.push(event(&Event::ScreenshotsUpdated { screenshots: self.demo.snapshot.screenshots.clone() }));
                    }
                    None => out.push(refused(id)),
                }
            }
            Command::ScreenshotReview { id: shot_id, decision, note, regions } => {
                let time = self.time();
                match self.demo.snapshot.screenshots.iter_mut().find(|s| s.id == shot_id) {
                    Some(shot) => {
                        shot.status = if decision == metal_protocol::ScreenshotDecision::Approve { metal_protocol::ScreenshotStatus::Approved } else { metal_protocol::ScreenshotStatus::Rejected };
                        shot.verdict_note = note.unwrap_or_default();
                        shot.regions = regions;
                        shot.decided_at = Some(time);
                        shot.waiting = false;
                        out.push(ok(id, json!({})));
                        out.push(event(&Event::ScreenshotsUpdated { screenshots: self.demo.snapshot.screenshots.clone() }));
                    }
                    None => out.push(refused(id)),
                }
            }
            Command::ScreenshotDelete { id: shot_id } => {
                self.demo.snapshot.screenshots.retain(|s| s.id != shot_id);
                let deleted_at = self.time();
                self.demo.snapshot.trash.push(proto::TrashItem { id: format!("trash-{shot_id}"), kind: proto::TrashKind::Screenshot, scope: None, role: None, path: shot_id.clone(), size: 0, deleted_at, by: "You".into(), reason: "deleted".into(), cleanup_id: None });
                out.push(ok(id, json!({})));
                out.push(event(&Event::TrashUpdated { trash: self.demo.snapshot.trash.clone() }));
                out.push(event(&Event::ScreenshotsUpdated { screenshots: self.demo.snapshot.screenshots.clone() }));
            }
            Command::RoleRead { name } => match self.demo.role_prompts.get(&name) {
                Some(prompt) => out.push(ok(id, json!({ "prompt": prompt, "updatedAt": self.time() }))),
                None => out.push(refused(id)),
            },
            // Reads of the tool server registry: the form of "Edit" and the list of "Import from Claude profiles".
            Command::McpRead { name } => match self.demo.snapshot.mcp.iter().find(|m| m.name == name) {
                Some(server) => {
                    let (url, command, args) = match server.kind {
                        proto::McpKind::Stdio => (None, Some(server.address.clone()), Vec::new()),
                        _ => (Some(server.address.clone()), None, Vec::new()),
                    };
                    let input = proto::McpServerInput {
                        kind: server.kind,
                        url,
                        auth: server.auth,
                        header: None,
                        header_prefix: None,
                        command,
                        args,
                        env: Default::default(),
                        secret_env: server.secret_keys.clone(),
                    };
                    let read = proto::McpRead { server: input, scope: server.source, updated_at: Some(self.time()) };
                    out.push(ok(id, serde_json::to_value(read).expect("a read always serializes")));
                }
                None => out.push(refused(id)),
            },
            Command::McpImportList {} => {
                let entry = |name: &str, kind: proto::McpKind, address: &str, problem: Option<&str>| proto::McpImportServer {
                    name: name.to_string(),
                    kind: Some(kind),
                    address: address.to_string(),
                    secret_keys: Vec::new(),
                    exists: false,
                    problem: problem.map(String::from),
                };
                let list = proto::McpImportList {
                    profiles: vec![
                        proto::McpImportProfile {
                            account: "personal".into(),
                            servers: vec![
                                entry("chrome-devtools", proto::McpKind::Stdio, "npx chrome-devtools-mcp@latest", None),
                                entry("figma", proto::McpKind::Http, "https://mcp.figma.example/mcp", None),
                                entry("acme-internal", proto::McpKind::Stdio, "~/work/bin/mcp-wrap.sh", Some("runs ~/work/bin/mcp-wrap.sh, outside this Mac user's home folder rules")),
                            ],
                        },
                        proto::McpImportProfile {
                            account: "work".into(),
                            servers: vec![
                                entry("datadog", proto::McpKind::Http, "https://mcp.datadog.example/mcp", None),
                                entry("okta-mcp", proto::McpKind::Http, "https://mcp.okta.example/mcp", Some("its sign-in uses a client secret Claude Desktop encrypts")),
                            ],
                        },
                    ],
                };
                out.push(ok(id, serde_json::to_value(list).expect("a list always serializes")));
            }
            // Everything else would change something outside the sample: the app is told so.
            _ => out.push(refused(id)),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{DemoServer, NOTHING_SENT};
    use crate::demo;
    use core::prelude::v1::test;
    use metal_protocol::{ApprovalDecision, Command, Incoming, QuestionStatus, TaskStatus, parse_line};

    fn server() -> DemoServer {
        DemoServer::new(demo::build_with_offset(1_796_656_800, 3600), 1_796_656_800)
    }

    fn search(server: &mut DemoServer, query: &str) -> metal_protocol::SearchResult {
        use metal_protocol::SearchKind::{Activity, Artifact, Message, Note};
        let lines = server.handle(40, Command::SearchQuery { query: query.into(), kinds: vec![Activity, Message, Note, Artifact], limit: 30, search_id: 9 });
        let Ok(Incoming::Response(response)) = parse_line(&lines[0]) else { panic!("a response") };
        assert!(response.ok);
        serde_json::from_value(response.result).expect("a search result")
    }

    #[test]
    fn the_demo_answers_search_query_from_the_sample() {
        use metal_protocol::SearchKind;
        let mut server = server();
        let found = search(&mut server, "redis");
        assert_eq!((found.search_id, found.query.as_str(), found.partial), (9, "redis", false));
        let kinds: std::collections::HashSet<SearchKind> = found.hits.iter().map(|h| h.kind).collect();
        assert!(kinds.contains(&SearchKind::Activity), "the transcripts mention redis: {kinds:?}");
        assert!(kinds.contains(&SearchKind::Message) || kinds.contains(&SearchKind::Note) || kinds.contains(&SearchKind::Artifact));
        for hit in &found.hits {
            assert!(hit.snippet.chars().count() <= 162 && !hit.title.is_empty());
            if hit.kind == SearchKind::Activity {
                assert!(hit.agent_id.is_some() && hit.seq.is_some());
            }
        }
        // Every word must occur, in any order, in any case.
        assert!(search(&mut server, "REDIS store").hits.len() <= found.hits.len());
        assert!(search(&mut server, "zzzzzz-nothing").hits.is_empty());
        assert!(search(&mut server, "   ").hits.is_empty());
    }

    #[test]
    fn approving_the_setup_command_flips_it_and_announces_it() {
        let variants = demo::Variants { setup_unapproved: true, ..Default::default() };
        let mut server = DemoServer::new(demo::build_with(1_796_656_800, 3600, variants), 1_796_656_800);
        let command = server.demo.snapshot.worktree_setup.as_ref().and_then(|s| s.command.clone()).unwrap();
        assert!(!server.demo.snapshot.worktree_setup.as_ref().unwrap().approved);
        // Another command than the one in the file is refused.
        let lines = server.handle(5, Command::WorktreeSetupApprove { command: "rm -rf /".into() });
        let Ok(Incoming::Response(response)) = parse_line(&lines[0]) else { panic!("a response") };
        assert!(!response.ok && !server.demo.snapshot.worktree_setup.as_ref().unwrap().approved);
        let lines = server.handle(6, Command::WorktreeSetupApprove { command });
        let Ok(Incoming::Event(metal_protocol::Event::WorktreeSetupUpdated { setup })) = parse_line(&lines[0]) else { panic!("the update comes first") };
        assert!(setup.approved);
        let Ok(Incoming::Response(response)) = parse_line(&lines[1]) else { panic!("then the answer") };
        assert!(response.ok);
    }

    #[test]
    fn the_snapshot_arrives_as_the_response_to_project_open() {
        let mut server = server();
        let lines = server.handle(1, Command::ProjectOpen { path: demo::PROJECT.into() });
        let Ok(Incoming::Response(response)) = parse_line(&lines[0]) else { panic!("a response comes first") };
        assert!(response.ok && response.result.get("roles").is_some());
    }

    #[test]
    fn answering_a_question_and_resolving_an_approval_change_the_sample() {
        let mut server = server();
        let approval = server.demo.snapshot.approvals.iter().find(|a| a.status == metal_protocol::ApprovalStatus::Pending).map(|a| a.id.clone()).unwrap();
        let lines = server.handle(2, Command::ApprovalResolve { approval_id: approval.clone(), decision: ApprovalDecision::Allow });
        assert!(lines.iter().any(|l| l.contains("approval.resolved")));
        let question = server.demo.snapshot.questions.iter().find(|q| q.status == QuestionStatus::Pending).map(|q| q.id.clone()).unwrap();
        let lines = server.handle(3, Command::QuestionAnswer { question_id: question.clone(), text: "Per IP".into() });
        assert!(lines.iter().any(|l| l.contains("question.answered")));
        assert!(server.demo.snapshot.questions.iter().all(|q| q.id != question || q.status == QuestionStatus::Answered));
    }

    #[test]
    fn a_new_session_stops_the_live_run_children_first_and_starts_the_next_one() {
        use crate::view::shell::{crew_split, current_master};
        use metal_protocol::{AgentStatus, ApprovalStatus, Event, RunStatus};
        let mut server = server();
        let before = server.demo.snapshot.clone();
        let run = before.usage.as_ref().unwrap().run.id.clone();
        let live: Vec<String> = crew_split(&before.agents).live.iter().filter(|a| a.status.is_open()).map(|a| a.id.clone()).collect();
        assert!(live.len() > 3, "the sample has a live run");
        let lines = server.handle(50, Command::SessionNew {});
        let reset: metal_protocol::SessionReset = serde_json::from_value(git_answer(&lines.iter().rev().take(1).cloned().collect::<Vec<_>>()).result).expect("a reset");
        assert_eq!(reset.run, "run-8");
        assert_eq!(reset.agents.last().map(String::as_str), Some("a14"), "Master goes last");
        let mut sorted = reset.agents.clone();
        sorted.sort();
        let mut want = live.clone();
        want.sort();
        assert_eq!(sorted, want);
        // The events tell the app so, and the usage event starts the next run at zero.
        assert!(lines.iter().filter(|l| l.contains("agent.updated")).count() >= live.len());
        let usage = lines.iter().find_map(|l| match parse_line(l) {
            Ok(Incoming::Event(Event::UsageUpdated { usage })) => Some(usage),
            _ => None,
        });
        let usage = usage.expect("a usage.updated");
        assert_eq!((usage.run.id.as_str(), usage.run.totals.input, usage.run.totals.cache_write), ("run-8", 0, 0));
        assert!(usage.per_minute.is_empty());
        let after = &server.demo.snapshot;
        // The old run's agents are stopped and stay listed; the window now shows no Master.
        assert!(live.iter().all(|id| after.agents.iter().any(|a| &a.id == id && a.status == AgentStatus::Stopped)));
        assert_eq!(after.agents.len(), before.agents.len());
        assert!(current_master(&after.agents, Some("run-8")).is_none());
        assert!(crew_split(&after.agents).live.is_empty());
        assert_ne!(run, "run-8");
        // What waited for the user from those agents ended, and the running workflow run stopped.
        assert!(after.approvals.iter().all(|a| a.status != ApprovalStatus::Pending));
        assert!(after.questions.iter().all(|q| q.status != QuestionStatus::Pending));
        assert!(after.workflow_runs.iter().all(|r| !matches!(r.status, RunStatus::Running)));
        // A message to Master is no longer added to the old one, and the figures stay at zero.
        let events_before = server.demo.events.values().map(Vec::len).sum::<usize>();
        server.handle(51, Command::MasterSend { text: "hello".into(), attachments: vec![], now: false });
        assert_eq!(server.demo.events.values().map(Vec::len).sum::<usize>(), events_before);
        assert!(server.tick(server.now).is_empty());
        // Asking again changes nothing.
        let again = server.handle(52, Command::SessionNew {});
        let again: metal_protocol::SessionReset = serde_json::from_value(git_answer(&again.iter().rev().take(1).cloned().collect::<Vec<_>>()).result).expect("a reset");
        assert!(again.agents.is_empty());
    }

    fn git_answer(lines: &[String]) -> metal_protocol::Response {
        let Ok(Incoming::Response(response)) = parse_line(&lines[0]) else { panic!("a response comes first") };
        response
    }

    #[test]
    fn the_git_requests_read_from_and_change_the_sample() {
        use metal_protocol::{GitCommitted, GitDiff, GitDiffSide, GitItem, GitLog, GitStatus};
        let mut server = server();
        let status: GitStatus = serde_json::from_value(git_answer(&server.handle(20, Command::GitStatus { branch: None })).result).expect("a status");
        assert_eq!((status.files.len(), status.ahead, status.can_write), (4, 2, true));
        let item = |path: &str| GitItem { path: path.into(), hunk: None, diff_hash: None };
        // Staging moves the summary and tells the window what changed.
        let lines = server.handle(21, Command::GitStage { branch: None, items: vec![item("docs/api.md")] });
        assert!(git_answer(&lines).ok);
        let updated = lines.iter().find(|l| l.contains("git.updated")).expect("git.updated follows a write");
        let Ok(Incoming::Event(metal_protocol::Event::GitUpdated { summary, changed })) = parse_line(updated) else { panic!("an event") };
        assert_eq!((summary.staged, summary.dirty, changed), (3, 3, vec![None]));
        assert!(lines.iter().any(|l| l.contains("lines.updated")));
        // The diff the app asks for has the hash a hunk request needs.
        let diff: GitDiff = serde_json::from_value(git_answer(&server.handle(22, Command::GitDiff { branch: None, path: "src/http/mod.rs".into(), side: GitDiffSide::Unstaged, commit: None, context: 3 })).result).expect("a diff");
        assert_eq!(diff.hunks.len(), 1);
        // Commit: the log grows and ahead with it.
        let done: GitCommitted = serde_json::from_value(git_answer(&server.handle(23, Command::GitCommit { branch: None, message: "Wire it".into() })).result).expect("a commit");
        assert_eq!(done.status.ahead, 3);
        let log: GitLog = serde_json::from_value(git_answer(&server.handle(24, Command::GitLog { reference: "main".into(), base: None, limit: 50, cursor: None })).result).expect("a log");
        assert_eq!(log.commits[0].subject, "Wire it");
        assert_eq!(server.demo.snapshot.git.as_ref().map(|g| (g.ahead, g.staged)), Some((3, 0)));
        // A write in the worktree an agent works in is refused with the sentence of the sidecar.
        let blocked = git_answer(&server.handle(25, Command::GitStage { branch: Some("metal/run-7/developer-2".into()), items: vec![item("src/limits/store.rs")] }));
        assert!(!blocked.ok);
        assert!(blocked.error.unwrap().ends_with("Metal changes nothing there while an agent works in it."));
        // Remote actions and moving HEAD answer with the demo notice.
        for command in [
            Command::GitPush { branch: None },
            Command::GitPull {},
            Command::GitFetch {},
            Command::GitSwitch { name: "release/0.13".into() },
            Command::GitBranchCreate { name: "x".into(), from: None },
            Command::GitPr { branch: "b".into(), base: "main".into(), title: "t".into(), body: String::new(), draft: false },
        ] {
            let lines = server.handle(30, command);
            assert!(lines[0].contains(NOTHING_SENT) && lines[0].contains("\"ok\":false"));
        }
        assert!(git_answer(&server.handle(31, Command::GitRefresh {})).ok);
    }

    #[test]
    fn the_sample_has_two_background_tasks_on_two_agents_and_one_stale_role() {
        let server = server();
        let tasks = &server.demo.snapshot.background_tasks;
        assert_eq!(tasks.len(), 2);
        assert_ne!(tasks[0].agent_id, tasks[1].agent_id);
        assert_eq!(server.demo.snapshot.agents.iter().filter(|a| a.role_stale).count(), 1);
    }

    #[test]
    fn stopping_a_background_task_removes_it_and_says_so() {
        let mut server = server();
        let task = server.demo.snapshot.background_tasks[0].clone();
        let lines = server.handle(60, Command::BackgroundStop { agent_id: task.agent_id.clone(), task_id: task.task_id.clone(), notify: false });
        assert!(lines[0].contains("\"ok\":true"));
        assert!(lines.iter().any(|l| l.contains("background.changed")));
        assert_eq!(server.demo.snapshot.background_tasks.len(), 1);
        // A task that is gone cannot be stopped again.
        let again = server.handle(61, Command::BackgroundStop { agent_id: task.agent_id, task_id: task.task_id, notify: true });
        assert!(again[0].contains("\"ok\":false"));
    }

    #[test]
    fn a_restart_clears_the_stale_role_and_ends_the_background_tasks_of_that_agent() {
        let mut server = server();
        let stale = server.demo.snapshot.agents.iter().find(|a| a.role_stale).map(|a| a.id.clone()).unwrap();
        let lines = server.handle(62, Command::AgentRestart { agent_id: stale.clone() });
        assert!(lines.iter().any(|l| l.contains("agent.updated") && l.contains("\"roleStale\":false")));
        assert!(lines.iter().any(|l| l.contains("background.changed")));
        assert!(server.demo.snapshot.agents.iter().all(|a| !a.role_stale));
        assert!(server.demo.snapshot.background_tasks.iter().all(|t| t.agent_id != stale));
        // An agent that is over cannot restart.
        let done = server.demo.snapshot.agents.iter().find(|a| !a.status.is_open()).map(|a| a.id.clone()).unwrap();
        assert!(server.handle(63, Command::AgentRestart { agent_id: done })[0].contains("\"ok\":false"));
    }

    #[test]
    fn moving_a_task_works_and_other_requests_are_refused() {
        let mut server = server();
        let todo = server.demo.snapshot.tasks.iter().find(|t| t.status == TaskStatus::Todo).map(|t| t.id).unwrap();
        let lines = server.handle(4, Command::TaskUpdate { id: todo, title: None, detail: None, status: Some(TaskStatus::Doing), note: None, needs: None, files: None, tier: None });
        assert!(lines.iter().any(|l| l.contains("task.updated")));
        let lines = server.handle(5, Command::RolesReload {});
        assert!(lines[0].contains(NOTHING_SENT) && lines[0].contains("\"ok\":false"));
    }

    fn result_of(lines: &[String]) -> metal_protocol::Response {
        let Ok(Incoming::Response(response)) = parse_line(&lines[0]) else { panic!("a response comes first") };
        response
    }

    #[test]
    fn the_server_answers_the_usage_requests_and_refuses_the_export() {
        use metal_protocol::{ExportGranularity, LimitKind, LinesReport, ReportBucket, ReportScope, UsageBreakdown, UsagePrices, UsageReport, UsageStack};
        let mut server = server();
        let report = server.handle(
            6,
            Command::UsageReport {
                from: "2026-11-24".into(),
                to: "2026-12-07".into(),
                bucket: ReportBucket::Day,
                scope: ReportScope::All,
                account: None,
                stack: UsageStack::Account,
                breakdown: UsageBreakdown::Model,
                limit_kind: LimitKind::Session,
                limit_hours: 12,
            },
        );
        let response = result_of(&report);
        assert!(response.ok);
        let parsed: UsageReport = serde_json::from_value(response.result).expect("a usage report");
        assert_eq!(parsed.series.len(), 28);
        assert!(!parsed.breakdown.is_empty());
        let prices: UsagePrices = serde_json::from_value(result_of(&server.handle(7, Command::UsagePrices {})).result).expect("prices");
        assert!(!prices.unpriced.is_empty());
        let lines: LinesReport = serde_json::from_value(
            result_of(&server.handle(8, Command::LinesReport { from: "2026-12-01".into(), to: "2026-12-07".into(), bucket: ReportBucket::Day, scope: ReportScope::Project, group_by: metal_protocol::LinesGroup::Role })).result,
        )
        .expect("a lines report");
        assert_eq!(lines.buckets.len(), 7);
        let export = server.handle(9, Command::UsageExport { from: "a".into(), to: "b".into(), scope: ReportScope::All, account: None, granularity: ExportGranularity::Day, path: "/tmp/x.csv".into(), overwrite: true });
        assert!(export[0].contains(NOTHING_SENT) && export[0].contains("\"ok\":false"));
    }

    #[test]
    fn the_heartbeat_moves_the_live_figures_and_sends_only_the_changed_agent() {
        let mut server = server();
        let before = server.demo.snapshot.usage.as_ref().map(|u| crate::view::figures::tokens_all(&u.run.totals)).unwrap();
        let lines = server.handle(10, Command::Hello {});
        let update = lines.iter().find(|l| l.contains("usage.updated")).expect("a usage.updated follows the answer");
        let Ok(Incoming::Event(metal_protocol::Event::UsageUpdated { usage })) = parse_line(update) else { panic!("an event") };
        assert_eq!(usage.agents.len(), 1);
        let after = server.demo.snapshot.usage.as_ref().map(|u| crate::view::figures::tokens_all(&u.run.totals)).unwrap();
        assert!(after > before);
        assert_eq!(crate::view::figures::tokens_all(&usage.run.totals), after);
    }
}
