//! Demo mode's chat (`METAL_DEMO=1`): what the stand-in sidecar does with a message to an agent, the
//! queue of messages for a busy agent and the details of a tool call, so every state of the 1.1.0
//! chat can be seen without the real sidecar. A message to a busy agent is queued; one to an idle
//! agent (or sent with "now") is echoed and answered with a canned reply that streams in as
//! `agent.delta` chunks over about three seconds, followed by the finished `agent.event`.

use std::path::Path;
use std::time::{Duration, Instant};

use metal_protocol as proto;
use proto::{AgentEvent, AgentStatus, Attachment, Event, EventKind, QueuedMessage, ToolDetail};
use serde_json::json;

use crate::demo::Demo;

/// The reply every message is answered with.
const REPLY: &str = "Understood. I will pass that on to **Leader #1** and keep you posted.\n\n1. The change goes into `src/http/limits.rs`, next to the 429 handling.\n2. Developer #2 owns the store, so I will ask for it once that compiles.\n3. Nothing needs a decision from you right now.\n\nI will report here when the tests pass.";

/// Characters in one streamed chunk, and the pause between chunks.
const CHUNK_CHARS: usize = 11;
const CHUNK_MS: u64 = 100;

fn line(event: &Event) -> String {
    serde_json::to_string(event).expect("events always serialize")
}

/// The chat part of the demo server.
pub struct DemoChat {
    /// The stream the window reads; `None` in tests, where everything is returned at once.
    stream: Option<async_channel::Sender<String>>,
    next_block: u32,
    next_queue: u32,
    /// When the reply being streamed to an agent is over: until then a message to it is queued.
    busy_until: std::collections::HashMap<String, Instant>,
}

impl DemoChat {
    pub fn new(stream: Option<async_channel::Sender<String>>) -> Self {
        Self { stream, next_block: 1, next_queue: 2, busy_until: std::collections::HashMap::new() }
    }

    /// Lines for later: sent from a thread at their times (milliseconds from now), or, with no
    /// stream, handed back at once.
    fn schedule(&self, mut steps: Vec<(u64, String)>, out: &mut Vec<String>) {
        steps.sort_by_key(|(at, _)| *at);
        let Some(stream) = self.stream.clone() else {
            out.extend(steps.into_iter().map(|(_, l)| l));
            return;
        };
        std::thread::spawn(move || {
            let start = Instant::now();
            for (at, text) in steps {
                std::thread::sleep(Duration::from_millis(at).saturating_sub(start.elapsed()));
                if stream.send_blocking(text).is_err() {
                    break;
                }
            }
        });
    }

    /// Lines that follow `ms` from now (at once when there is no stream).
    pub fn after(&self, ms: u64, lines: Vec<String>, out: &mut Vec<String>) {
        self.schedule(lines.into_iter().map(|l| (ms, l)).collect(), out);
    }

    fn queue_of<'a>(demo: &'a mut Demo, agent_id: &str) -> &'a mut Vec<QueuedMessage> {
        let queues = &mut demo.snapshot.queues;
        let at = match queues.iter().position(|q| q.agent_id == agent_id) {
            Some(at) => at,
            None => {
                queues.push(proto::AgentQueue { agent_id: agent_id.to_string(), items: Vec::new() });
                queues.len() - 1
            }
        };
        &mut queues[at].items
    }

    fn queue_event(demo: &mut Demo, agent_id: &str) -> String {
        let items = Self::queue_of(demo, agent_id).clone();
        line(&Event::AgentQueue { agent_id: agent_id.to_string(), items })
    }

    /// A message to an agent: queued while it works, else delivered. `now` interrupts first.
    pub fn send(&mut self, demo: &mut Demo, next_seq: &mut u32, time: &str, agent_id: &str, text: String, attachments: Vec<String>, now: bool) -> Vec<String> {
        let Some(agent) = demo.snapshot.agents.iter().find(|a| a.id == agent_id) else { return Vec::new() };
        let mut out = Vec::new();
        let streaming = self.stream.is_some() && self.busy_until.get(agent_id).is_some_and(|until| Instant::now() < *until);
        if (streaming || matches!(agent.status, AgentStatus::Starting | AgentStatus::Running | AgentStatus::Queued | AgentStatus::NeedsApproval)) && !now {
            let id = format!("q{}", self.next_queue);
            self.next_queue += 1;
            let attachments = attachments.iter().map(|p| attachment(p)).collect();
            Self::queue_of(demo, agent_id).push(QueuedMessage { id, text, attachments, time: time.to_string() });
            out.push(Self::queue_event(demo, agent_id));
            return out;
        }
        let mut steps = Vec::new();
        // What waits in the queue stays there until the user edits, removes or sends it: the demo has no
        // clock to deliver it at the end of the reply, and a queue event made now would be stale by then.
        let end = self.deliver(demo, next_seq, time, agent_id, text, attachments, 0, &mut steps);
        self.busy_until.insert(agent_id.to_string(), Instant::now() + Duration::from_millis(end));
        self.schedule(steps, &mut out);
        out
    }

    /// Delivers what waits in the agent's queue, one answer after the other, from `at` ms on.
    fn drain(&mut self, demo: &mut Demo, next_seq: &mut u32, time: &str, agent_id: &str, mut at: u64, steps: &mut Vec<(u64, String)>) -> u64 {
        while !Self::queue_of(demo, agent_id).is_empty() {
            let next = Self::queue_of(demo, agent_id).remove(0);
            steps.push((at, Self::queue_event(demo, agent_id)));
            let paths = next.attachments.into_iter().map(|a| a.path).collect();
            at = self.deliver(demo, next_seq, time, agent_id, next.text, paths, at + 200, steps);
        }
        at
    }

    /// Echoes the message and streams the reply, starting `start` ms from now. Returns when it is over.
    #[allow(clippy::too_many_arguments)]
    fn deliver(&mut self, demo: &mut Demo, next_seq: &mut u32, time: &str, agent_id: &str, text: String, attachments: Vec<String>, start: u64, steps: &mut Vec<(u64, String)>) -> u64 {
        let record = |demo: &mut Demo, next_seq: &mut u32, kind: EventKind, text: String, block: Option<String>, attachments: Vec<Attachment>| {
            let entry = AgentEvent { agent_id: agent_id.to_string(), seq: *next_seq, time: time.to_string(), kind, text, tool: None, from: None, block_id: block, call_id: None, attachments };
            *next_seq += 1;
            demo.events.entry(agent_id.to_string()).or_default().push(entry.clone());
            line(&Event::AgentEvent { entry })
        };
        steps.push((start, record(demo, next_seq, EventKind::User, text, None, attachments.iter().map(|p| attachment(p)).collect())));
        let mut info = demo.snapshot.agents.iter().find(|a| a.id == agent_id).cloned().expect("the agent exists");
        (info.status, info.now, info.now_since) = (AgentStatus::Running, "thinking".into(), Some(time.to_string()));
        steps.push((start + 50, line(&Event::AgentUpdated { agent: info.clone() })));

        let block = format!("demo-block-{}", self.next_block);
        self.next_block += 1;
        let chars: Vec<char> = REPLY.chars().collect();
        let mut at = start + 600;
        // With Reduce motion the reply arrives whole, in one piece.
        let size = if crate::ui::motion::parse_reduce(std::env::var(crate::ui::motion::REDUCE_ENV).ok().as_deref()) == Some(true) { chars.len() } else { CHUNK_CHARS };
        for chunk in chars.chunks(size) {
            steps.push((at, line(&Event::AgentDelta { agent_id: agent_id.to_string(), block_id: block.clone(), text: chunk.iter().collect() })));
            at += CHUNK_MS;
        }
        steps.push((at, record(demo, next_seq, EventKind::Assistant, REPLY.to_string(), Some(block), vec![])));
        (info.status, info.now) = (AgentStatus::Idle, "Idle: answered your message".into());
        steps.push((at + 60, line(&Event::AgentUpdated { agent: info.clone() })));
        if let Some(live) = demo.snapshot.agents.iter_mut().find(|a| a.id == agent_id) {
            *live = info;
        }
        at + 60
    }

    /// `queue.edit`: the text of a queued message changes.
    pub fn queue_edit(&mut self, demo: &mut Demo, agent_id: &str, id: &str, text: String) -> Result<Vec<String>, String> {
        let item = Self::queue_of(demo, agent_id).iter_mut().find(|q| q.id == id).ok_or("That message is no longer queued.")?;
        item.text = text;
        Ok(vec![Self::queue_event(demo, agent_id)])
    }

    /// `queue.remove`.
    pub fn queue_remove(&mut self, demo: &mut Demo, agent_id: &str, id: &str) -> Result<Vec<String>, String> {
        let queue = Self::queue_of(demo, agent_id);
        let before = queue.len();
        queue.retain(|q| q.id != id);
        if queue.len() == before {
            return Err("That message is no longer queued.".into());
        }
        Ok(vec![Self::queue_event(demo, agent_id)])
    }

    /// `queue.sendNow`: the message goes in at once, interrupting the turn; what else waits follows it.
    pub fn queue_send_now(&mut self, demo: &mut Demo, next_seq: &mut u32, time: &str, agent_id: &str, id: &str) -> Result<Vec<String>, String> {
        let queue = Self::queue_of(demo, agent_id);
        let at = queue.iter().position(|q| q.id == id).ok_or("That message is no longer queued.")?;
        let item = queue.remove(at);
        let mut out = vec![Self::queue_event(demo, agent_id)];
        let paths = item.attachments.into_iter().map(|a| a.path).collect();
        let mut steps = Vec::new();
        let end = self.deliver(demo, next_seq, time, agent_id, item.text, paths, 0, &mut steps);
        let end = self.drain(demo, next_seq, time, agent_id, end, &mut steps);
        self.busy_until.insert(agent_id.to_string(), Instant::now() + Duration::from_millis(end));
        self.schedule(steps, &mut out);
        Ok(out)
    }

    /// `agent.toolDetail`: sample input and output for a call of the transcript.
    pub fn tool_detail(demo: &Demo, agent_id: &str, call_id: &str) -> Result<ToolDetail, String> {
        let list = demo.events.get(agent_id).ok_or("That agent has no transcript.")?;
        let call = list.iter().find(|e| e.kind == EventKind::Tool && e.call_id.as_deref() == Some(call_id)).ok_or("That tool call is not stored.")?;
        let result = list.iter().find(|e| matches!(e.kind, EventKind::ToolResult | EventKind::Error) && e.call_id.as_deref() == Some(call_id));
        let tool = call.tool.clone().unwrap_or_default();
        Ok(ToolDetail {
            input: input_of(&tool, &call.text),
            result: result.map(|r| output_of(&tool, &r.text, r.kind == EventKind::Error)),
            is_error: result.is_some_and(|r| r.kind == EventKind::Error),
            truncated: false,
            tool,
        })
    }
}

/// An attachment from a path the composer sent.
fn attachment(path: &str) -> Attachment {
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
    let media = match Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    Attachment { path: path.to_string(), name, media_type: media.to_string() }
}

/// The call's input, as the SDK would have it, pretty-printed.
fn input_of(tool: &str, summary: &str) -> String {
    let argument = summary.split_once(' ').map(|(_, rest)| rest.trim_start_matches(':').trim()).unwrap_or("");
    let value = match tool {
        "Bash" => json!({ "command": argument, "description": "Run the command in the agent's folder", "timeout": 120000 }),
        "Read" | "read_file" => json!({ "file_path": argument }),
        "Grep" => json!({ "pattern": argument.split(" in ").next().unwrap_or(argument), "path": "src", "output_mode": "content", "-n": true }),
        _ => json!({ "request": argument }),
    };
    serde_json::to_string_pretty(&value).expect("sample input serializes")
}

/// The call's output: the summary the transcript has, spelled out.
fn output_of(tool: &str, summary: &str, is_error: bool) -> String {
    match tool {
        "Read" | "read_file" => {
            let lines = (1..=48).map(|i| format!("{i:>5}\t// {summary}: line {i}")).collect::<Vec<_>>();
            lines.join("\n")
        }
        "Bash" if is_error => format!("{summary}\n   --> src/http/errors.rs:41:5\n    |\n 41 |     }}\n    |     ^ expected `;`\n\nerror: aborting due to 1 previous error\n\nFor more information, run `cargo build -v`."),
        "Bash" => format!("{summary}\n\n src/http/errors.rs  | 14 ++++++++++---\n docs/errors.md      |  7 +++++\n"),
        _ => summary.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use metal_protocol::{AgentStatus, Event, EventKind, Incoming, parse_line};

    use super::DemoChat;
    use crate::demo::{self, Demo};

    const NOW: i64 = 1_796_656_800;
    const MASTER: &str = "a14";

    fn events(lines: &[String]) -> Vec<Event> {
        lines.iter().map(|l| match parse_line(l) {
            Ok(Incoming::Event(e)) => e,
            other => panic!("{other:?}"),
        }).collect()
    }

    fn setup() -> (Demo, DemoChat, u32) {
        let demo = demo::build(NOW);
        let next = demo.events.values().flatten().map(|e| e.seq).max().unwrap() + 1;
        (demo, DemoChat::new(None), next)
    }

    #[test]
    fn a_message_to_the_busy_master_is_queued_and_the_queue_can_be_edited_and_emptied() {
        let (mut demo, mut chat, mut seq) = setup();
        assert_eq!(demo.snapshot.queues.iter().find(|q| q.agent_id == MASTER).map(|q| q.items.len()), Some(1), "the sample starts with one queued message");
        let before = demo.events[MASTER].len();
        let out = events(&chat.send(&mut demo, &mut seq, "2026-12-08T10:00:00.000+01:00", MASTER, "Use Redis 7.".into(), vec![], false));
        let [Event::AgentQueue { items, .. }] = out.as_slice() else { panic!("{out:?}") };
        assert_eq!(items.len(), 2);
        assert_eq!(demo.events[MASTER].len(), before, "a queued message is not in the transcript");
        let id = items[1].id.clone();
        let out = events(&chat.queue_edit(&mut demo, MASTER, &id, "Use Redis 7.2.".into()).unwrap());
        let [Event::AgentQueue { items, .. }] = out.as_slice() else { panic!() };
        assert_eq!(items[1].text, "Use Redis 7.2.");
        let out = events(&chat.queue_remove(&mut demo, MASTER, &id).unwrap());
        let [Event::AgentQueue { items, .. }] = out.as_slice() else { panic!() };
        assert_eq!(items.len(), 1);
        assert!(chat.queue_remove(&mut demo, MASTER, &id).is_err());
    }

    #[test]
    fn send_now_delivers_the_message_and_streams_the_reply_before_the_finished_line() {
        let (mut demo, mut chat, mut seq) = setup();
        let out = events(&chat.queue_send_now(&mut demo, &mut seq, "2026-12-08T10:00:00.000+01:00", MASTER, "q1").unwrap());
        assert!(matches!(&out[0], Event::AgentQueue { items, .. } if items.is_empty()));
        let user = out.iter().position(|e| matches!(e, Event::AgentEvent { entry } if entry.kind == EventKind::User)).expect("the user line");
        let deltas: Vec<usize> = out.iter().enumerate().filter(|(_, e)| matches!(e, Event::AgentDelta { .. })).map(|(i, _)| i).collect();
        let done = out.iter().position(|e| matches!(e, Event::AgentEvent { entry } if entry.kind == EventKind::Assistant)).expect("the finished line");
        assert!(deltas.len() > 20 && user < deltas[0] && *deltas.last().unwrap() < done);
        // The deltas add up to the finished text, under the same block id.
        let (mut text, mut block) = (String::new(), None);
        for e in &out {
            if let Event::AgentDelta { block_id, text: t, .. } = e {
                text.push_str(t);
                assert_eq!(*block.get_or_insert(block_id.clone()), *block_id);
            }
        }
        let Event::AgentEvent { entry } = &out[done] else { panic!() };
        assert_eq!((entry.text.as_str(), entry.block_id.as_ref()), (text.as_str(), block.as_ref()));
        // Master was busy, then idle again.
        let statuses: Vec<AgentStatus> = out.iter().filter_map(|e| if let Event::AgentUpdated { agent } = e { Some(agent.status) } else { None }).collect();
        assert_eq!(statuses, [AgentStatus::Running, AgentStatus::Idle]);
        // Now idle, the next message is answered at once, not queued.
        let out = events(&chat.send(&mut demo, &mut seq, "2026-12-08T10:01:00.000+01:00", MASTER, "Thanks".into(), vec![], false));
        assert!(out.iter().any(|e| matches!(e, Event::AgentDelta { .. })));
        assert!(seq > 0);
    }

    #[test]
    fn a_user_line_carries_its_images() {
        let (mut demo, mut chat, mut seq) = setup();
        let path = demo::demo_image_path();
        let out = events(&chat.send(&mut demo, &mut seq, "2026-12-08T10:00:00.000+01:00", MASTER, String::new(), vec![path.clone()], true));
        let Some(Event::AgentEvent { entry }) = out.iter().find(|e| matches!(e, Event::AgentEvent { entry } if entry.kind == EventKind::User)) else { panic!() };
        assert_eq!(entry.attachments.len(), 1);
        assert_eq!((entry.attachments[0].path.as_str(), entry.attachments[0].media_type.as_str()), (path.as_str(), "image/png"));
        assert!(std::path::Path::new(&path).is_file());
    }

    #[test]
    fn a_tool_call_has_sample_input_and_output_by_its_id() {
        let (demo, _, _) = setup();
        let done = DemoChat::tool_detail(&demo, MASTER, "toolu_m04").unwrap();
        assert_eq!(done.tool, "Read");
        assert!(done.input.contains("file_path") && done.result.as_deref().is_some_and(|r| r.lines().count() > 20));
        let failed = DemoChat::tool_detail(&demo, MASTER, "toolu_m07").unwrap();
        assert!(failed.is_error && failed.result.unwrap().contains("expected"));
        // The last call of the sample is still running.
        let running = DemoChat::tool_detail(&demo, MASTER, "toolu_m13").unwrap();
        assert!(running.result.is_none() && !running.is_error);
        assert!(DemoChat::tool_detail(&demo, MASTER, "nope").is_err());
    }
}
