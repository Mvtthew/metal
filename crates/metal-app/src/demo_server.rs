//! Demo mode's stand-in for the sidecar (`METAL_DEMO=1`): answers the app's requests from the sample
//! of `demo.rs`, the way the real sidecar would, as protocol lines. Requests whose effect is obvious
//! change the sample (answering a question, resolving an approval, moving a task, pausing an agent,
//! writing to Master); everything else is refused with [`NOTHING_SENT`], which the window shows as a
//! notice. Nothing leaves the process.

use metal_protocol as proto;
use proto::{AgentInfo, AgentStatus, ApprovalDecision, ApprovalStatus, Command, Event, QuestionStatus, TaskStatus};
use serde_json::{Value, json};

use crate::demo::{self, Demo};

/// What a request that does nothing in demo mode is answered with.
pub const NOTHING_SENT: &str = "Demo mode: nothing was sent.";

/// True for the text of the notice above (the window shows it as information, not as an error).
pub fn is_demo_notice(text: &str) -> bool {
    text == NOTHING_SENT
}

/// The handler `Sidecar::demo` runs for every request.
pub fn handler(now: i64) -> crate::sidecar::DemoHandler {
    let mut server = DemoServer::new(demo::build(now), now);
    Box::new(move |id, command| server.handle(id, command))
}

/// The sample as it is now, and what changed in it.
pub struct DemoServer {
    demo: Demo,
    now: i64,
    next_seq: u32,
}

fn line(value: Value) -> String {
    value.to_string()
}

fn ok(id: u64, result: Value) -> String {
    line(json!({ "id": id, "ok": true, "result": result }))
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
        Self { demo, now, next_seq }
    }

    /// The time of a change, now, as the sample writes times.
    fn time(&self) -> String {
        demo::iso_at(self.now, demo::local_offset())
    }

    fn agent_mut(&mut self, id: &str) -> Option<&mut AgentInfo> {
        self.demo.snapshot.agents.iter_mut().find(|a| a.id == id)
    }

    /// Sets an agent's status and reports it.
    fn set_status(&mut self, id: &str, status: AgentStatus, out: &mut Vec<String>) {
        if let Some(agent) = self.agent_mut(id) {
            agent.status = status;
            out.push(event(&Event::AgentUpdated { agent: agent.clone() }));
        }
    }

    /// Adds a line to an agent's transcript and reports it.
    fn say(&mut self, agent_id: &str, kind: proto::EventKind, text: String, out: &mut Vec<String>) {
        let entry = proto::AgentEvent { agent_id: agent_id.to_string(), seq: self.next_seq, time: self.time(), kind, text, tool: None, from: None };
        self.next_seq += 1;
        self.demo.events.entry(agent_id.to_string()).or_default().push(entry.clone());
        out.push(event(&Event::AgentEvent { entry }));
    }

    /// The versions of a note, newest first.
    fn versions(&self, scope: proto::NoteScope, role: Option<String>, path: String) -> Option<&Vec<proto::NoteVersion>> {
        let key = (scope, role, path);
        self.demo.note_versions.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn master_id(&self) -> Option<String> {
        self.demo.snapshot.agents.iter().rev().find(|a| a.parent_id.is_none()).map(|a| a.id.clone())
    }

    /// The lines the sidecar would print for one request.
    pub fn handle(&mut self, id: u64, command: Command) -> Vec<String> {
        let mut out = Vec::new();
        match command {
            Command::Hello {} => out.push(ok(id, json!({}))),
            Command::ProjectOpen { .. } | Command::Snapshot {} => {
                out.push(ok(id, serde_json::to_value(&self.demo.snapshot).expect("the sample serializes")));
            }
            Command::AgentEvents { agent_id } => {
                let events = self.demo.events.get(&agent_id).cloned().unwrap_or_default();
                out.push(ok(id, serde_json::to_value(events).expect("events serialize")));
            }
            Command::MasterSend { text } => {
                if let Some(master) = self.master_id() {
                    self.say(&master, proto::EventKind::User, text, &mut out);
                }
                out.push(ok(id, json!({})));
                out.push(event(&Event::Log { level: proto::LogLevel::Warn, message: NOTHING_SENT.into() }));
            }
            Command::AgentSend { agent_id, text } => {
                self.say(&agent_id, proto::EventKind::User, text, &mut out);
                out.push(ok(id, json!({})));
            }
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
            Command::AccountResume { account } => {
                if let Some(state) = self.demo.snapshot.accounts.iter_mut().find(|a| a.name == account) {
                    state.paused = false;
                    state.pause_reason = None;
                    state.resumes_at = None;
                    out.push(event(&Event::AccountUpdated { account: state.clone() }));
                }
                out.push(ok(id, Value::Null));
            }
            Command::TaskCreate { title, detail } => {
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
                };
                self.demo.snapshot.tasks.push(task.clone());
                out.push(ok(id, json!({ "id": new_id })));
                out.push(event(&Event::TaskUpdated { task }));
            }
            Command::TaskUpdate { id: task_id, title, detail, status, note } => {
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
    fn moving_a_task_works_and_other_requests_are_refused() {
        let mut server = server();
        let todo = server.demo.snapshot.tasks.iter().find(|t| t.status == TaskStatus::Todo).map(|t| t.id).unwrap();
        let lines = server.handle(4, Command::TaskUpdate { id: todo, title: None, detail: None, status: Some(TaskStatus::Doing), note: None });
        assert!(lines.iter().any(|l| l.contains("task.updated")));
        let lines = server.handle(5, Command::RolesReload {});
        assert!(lines[0].contains(NOTHING_SENT) && lines[0].contains("\"ok\":false"));
    }
}
