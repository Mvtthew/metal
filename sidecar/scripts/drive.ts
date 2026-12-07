// Drives the sidecar from the command line, without the app.
//   bun scripts/drive.ts <project-dir> "<message to Master>" [--approve allow|deny|allow_always] [--say "<agent role>=<text>"] [--answer "<text>"]
//     [--connect <server>[:<account>]]  send mcp.connect when an agent is first held for that server (account from the hold unless given),
//                                       then fetch the returned sign-in address, following redirects: this plays the browser against a fake OAuth server
//     [--skip-holds]                    answer every open hold with hold.skip (the agent starts without the server)
//     [--secret <server>:<account>:<key>=<value>]  send mcp.secret.set right after the project is open
//     [--mcp-only]                      do not message Master (use "-" as the message); exit once no server is being checked
//     [--workflow <name>]               start that workflow as the user, with the message as its input. The sidecar makes an idle Master
//                                       for it when none is open; the driver exits when the run ends
//     [--gate approve|reject]           answer every gate of the run and of its child runs (default approve)
//     [--resume <agentId>]              resume that interrupted agent (and its interrupted descendants) instead of messaging Master; the message is
//                                       then optional (a message after the flags is sent to Master as usual only without --resume). Exits when the agent is idle or closed
//     [--resume-run <runId>]            continue that interrupted workflow run (workflow.resume with no step; a child run continues its top-most
//                                       interrupted ancestor), answer its gates per --gate and exit when the run has ended. The message is optional
//     [--resume-account <seconds>]      that many seconds after the first account is reported paused, send account.resume for it (once) and log a line
//     [--pause "<role>=<seconds>"]      that many seconds after the first agent of that role is seen running, send agent.pause for it and log a line
//     [--unpause <seconds>]             that many seconds after that pause was sent, send agent.resume for the same agent and log a line (needs --pause)
// At start the driver prints the agents of earlier runs: one line per interrupted agent and a count of the rest, then one line per interrupted workflow run.
// Also prints note, task, worktree and workflow changes (lines starting with #). A child run (a workflow step that runs
// another workflow) is printed indented, two spaces per level, under the step that started it.
// Prints one line per event and exits when Master is idle again.
import { resolve } from "node:path";

const args = process.argv.slice(2);
const projectArg = args[0];
const message = args[1] !== undefined && !args[1].startsWith("--") ? args[1] : undefined;
const rest = args.slice(message === undefined ? 1 : 2);
if (!projectArg || (message === undefined && !rest.includes("--resume") && !rest.includes("--resume-run"))) {
  console.error('usage: bun scripts/drive.ts <project-dir> "<message>" [--approve allow|deny|allow_always]   or   bun scripts/drive.ts <project-dir> --resume <agentId>   or   bun scripts/drive.ts <project-dir> --resume-run <runId>');
  process.exit(2);
}
const flag = (name: string) => {
  const i = rest.indexOf(name);
  return i >= 0 ? rest[i + 1] : undefined;
};
const approve = flag("--approve") ?? "allow";
const answer = flag("--answer"); // answers every question addressed to the user
const say = flag("--say"); // e.g. "explorer=Also count the lines."
const connect = flag("--connect"); // e.g. "fake-oauth" or "fake-oauth:personal"
const secret = flag("--secret"); // e.g. "pg:personal:DATABASE_URL=postgres://x"
const skipHolds = rest.includes("--skip-holds");
const skippedAgents = new Set<string>();
const mcpOnly = rest.includes("--mcp-only");
const resumeId = flag("--resume"); // an interrupted agent of an earlier run
if (rest.includes("--resume") && !resumeId) {
  console.error("--resume needs an agent id");
  process.exit(2);
}
const resumeRunId = flag("--resume-run"); // an interrupted workflow run
if (rest.includes("--resume-run") && !resumeRunId) {
  console.error("--resume-run needs a run id");
  process.exit(2);
}
const seconds = (name: string): number | undefined => {
  const v = flag(name);
  if (!rest.includes(name)) return undefined;
  const n = Number(v);
  if (v === undefined || v === "" || !Number.isFinite(n) || n < 0) {
    console.error(`${name} needs a number of seconds`);
    process.exit(2);
  }
  return n;
};
const resumeAccountAfter = seconds("--resume-account"); // seconds after the first paused account
const unpauseAfter = seconds("--unpause"); // seconds after the pause was sent
const pauseSpec = flag("--pause"); // e.g. "explorer=5"
const pauseMatch = pauseSpec === undefined ? null : /^([^=]+)=(\d+(?:\.\d+)?)$/.exec(pauseSpec);
if (rest.includes("--pause") && !pauseMatch) {
  console.error('--pause needs "<role>=<seconds>"');
  process.exit(2);
}
if (unpauseAfter !== undefined && !pauseMatch) {
  console.error("--unpause needs --pause");
  process.exit(2);
}
const pauseRole = pauseMatch?.[1];
const pauseAfter = pauseMatch ? Number(pauseMatch[2]) : undefined;
let accountResumeSent = false;
let pauseScheduled = false;
const workflowName = flag("--workflow");
const gateAnswer = flag("--gate") ?? "approve";
if (gateAnswer !== "approve" && gateAnswer !== "reject") {
  console.error("--gate needs approve or reject");
  process.exit(2);
}

const child = Bun.spawn(["bun", resolve(import.meta.dir, "..", "src", "main.ts")], {
  stdin: "pipe",
  stdout: "pipe",
  stderr: "inherit",
  env: process.env,
});

let nextId = 1;
const waiting = new Map<number, (r: any) => void>();
function call(method: string, params: object = {}): Promise<any> {
  const id = nextId++;
  child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
  return new Promise((res) => waiting.set(id, res));
}

const t0 = Date.now();
const stamp = () => `${((Date.now() - t0) / 1000).toFixed(1).padStart(6)}s`;
const names = new Map<string, string>();
const lastCwd = new Map<string, string>();
const counts = { agents: 0, approvals: 0, toolCalls: 0, questions: 0 };
let masterId: string | null = null;
let resumed = false; // agent.resume was sent
let resumeTop: string | null = null; // the top-level run that --resume-run continues; the driver exits when it has ended
let said = false;
let connected = false;
let lastMcp = "";
let lastNotes = "";
let lastArtifacts = "";
let mcpChecking = false;
const printedChanges = new Set<string>();
const answeredGates = new Set<string>();
const printedItems = new Map<string, string>();
const printedPaused = new Map<string, boolean>();
const depths = new Map<string, number>(); // levels of child runs above each run seen
let finish!: () => void;
const finished = new Promise<void>((r) => (finish = r));

/** --pause: once, when the first agent of the role is running; --unpause then resumes the same agent. */
function schedulePause(agent: any) {
  if (pauseRole === undefined || pauseScheduled || agent.role !== pauseRole || agent.status !== "running") return;
  pauseScheduled = true;
  setTimeout(() => {
    void call("agent.pause", { agentId: agent.id }).then((r) => {
      console.log(`${stamp()}   (paused ${agent.name}: ${r.ok ? "ok" : r.error})`);
      if (unpauseAfter === undefined) return;
      setTimeout(() => {
        void call("agent.resume", { agentId: agent.id }).then((r2) => console.log(`${stamp()}   (resumed ${agent.name}: ${r2.ok ? "ok" : r2.error})`));
      }, unpauseAfter * 1000);
    });
  }, pauseAfter! * 1000);
}

function onEvent(e: any) {
  switch (e.event) {
    case "agent.created":
      counts.agents += 1;
      names.set(e.agent.id, e.agent.name);
      console.log(`${stamp()} + ${e.agent.name} [${e.agent.role}, ${e.agent.account}, ${e.agent.model}] parent=${names.get(e.agent.parentId) ?? "-"} ${e.agent.status} - ${e.agent.now}`);
      schedulePause(e.agent);
      break;
    case "agent.updated":
      schedulePause(e.agent);
      console.log(`${stamp()}   ${e.agent.name}: ${e.agent.status} - ${e.agent.now}${e.agent.branch && e.agent.cwd !== lastCwd.get(e.agent.id) ? ` [branch ${e.agent.branch} in ${e.agent.cwd}]` : ""}`);
      lastCwd.set(e.agent.id, e.agent.cwd);
      if (say && !said && e.agent.status === "running" && e.agent.role === say.split("=")[0]) {
        said = true;
        void call("agent.send", { agentId: e.agent.id, text: say.slice(say.indexOf("=") + 1) }).then((r) => console.log(`${stamp()}   (sent a message to ${e.agent.name}: ${r.ok ? "ok" : r.error})`));
      }
      if (e.agent.id === masterId && (e.agent.status === "idle" || e.agent.status === "error" || e.agent.status === "stopped")) finish();
      if (e.agent.id === resumeId && resumed && ["idle", "done", "error", "stopped"].includes(e.agent.status)) finish();
      break;
    case "agent.event": {
      const x = e.entry;
      if (x.kind === "tool") counts.toolCalls += 1;
      const who = names.get(x.agentId) ?? x.agentId;
      console.log(`${stamp()}   ${who} ${x.kind}${x.from ? ` from ${x.from}` : ""}: ${String(x.text).replace(/\s+/g, " ").slice(0, 220)}`);
      break;
    }
    case "approval.requested":
      counts.approvals += 1;
      console.log(`${stamp()} ? approval for ${e.approval.agentName}: ${e.approval.summary} (${e.approval.reason}) -> ${approve}`);
      void call("approval.resolve", { approvalId: e.approval.id, decision: approve });
      break;
    case "approval.resolved":
      console.log(`${stamp()}   approval ${e.approval.id}: ${e.approval.status === "cancelled" ? `cancelled (${e.approval.agentName} ended): ${e.approval.summary}` : e.approval.status}`);
      break;
    case "question.asked":
      counts.questions += 1;
      console.log(`${stamp()} ? question ${e.question.id} from ${e.question.agentName}: ${e.question.text}${answer !== undefined ? ` -> ${answer}` : " (no --answer given)"}`);
      if (answer !== undefined) void call("question.answer", { questionId: e.question.id, text: answer });
      break;
    case "question.answered":
      console.log(`${stamp()}   question ${e.question.id}: ${e.question.status}${e.question.answer ? ` "${e.question.answer}"` : ""}`);
      break;
    case "account.updated":
      console.log(
        `${stamp()} $ account ${e.account.name}: ok=${e.account.ok} plan=${e.account.plan} ${e.account.problem ?? ""} active=${e.account.active} queued=${e.account.queued}${e.account.paused ? ` PAUSED (${e.account.pauseReason})` : ""} usage=${e.account.usage.map((u: any) => `${u.kind} ${u.percent}%`).join(", ")}`,
      );
      if (resumeAccountAfter !== undefined && !accountResumeSent && e.account.paused) {
        accountResumeSent = true;
        const name = e.account.name;
        setTimeout(() => {
          void call("account.resume", { account: name }).then((r) => console.log(`${stamp()}   (account.resume ${name}: ${r.ok ? "ok" : r.error})`));
        }, resumeAccountAfter * 1000);
      }
      break;
    case "message.logged":
      console.log(`${stamp()}   ${e.message.from} → ${e.message.to} [${e.message.kind}] ${e.message.text}`);
      break;
    case "mcp.updated": {
      mcpChecking = e.servers.some((s: any) => s.connections.some((c: any) => c.state === "checking"));
      const line = e.servers
        .map((s: any) => `${s.name}[${s.connections.map((c: any) => `${c.account}=${c.state}${c.missingSecrets.length ? `(lacks ${c.missingSecrets.join(",")})` : ""}`).join(" ")}]`)
        .join(" ");
      if (line !== lastMcp) console.log(`${stamp()} # mcp ${line}`);
      lastMcp = line;
      break;
    }
    case "holds.updated":
      console.log(`${stamp()} # holds ${e.holds.length ? e.holds.map((h: any) => `${h.id}:${h.agentName}->${h.server}@${h.account}${h.status === "open" ? "" : ` [${h.status}]`} "${h.reason}"`).join("; ") : "none"}`);
      for (const h of e.holds) {
        if (h.status !== "open") continue;
        if (skipHolds) {
          if (skippedAgents.has(h.agentId)) continue;
          skippedAgents.add(h.agentId);
          void call("hold.skip", { agentId: h.agentId }).then((r) => console.log(`${stamp()}   (hold.skip ${h.agentName}: ${r.ok ? "ok" : r.error})`));
          continue;
        }
        if (!connect || connected) continue;
        const [server, account] = connect.split(":");
        if (h.server !== server) continue;
        connected = true;
        void connectAndFollow(server!, account ?? h.account);
      }
      break;
    case "memory.updated": {
      // One line per change: the notes that were written or read since the last list.
      const line = e.notes
        .map((n: any) => `${n.scope === "role" ? `role/${n.role}/` : ""}${n.path} (${n.size}B, written by ${n.writers.map((w: any) => w.name).join(", ") || "-"}, read by ${n.readers.map((w: any) => w.name).join(", ") || "-"})`)
        .join("; ");
      if (line !== lastNotes) console.log(`${stamp()} # notes ${e.notes.length}: ${line}`);
      lastNotes = line;
      break;
    }
    case "artifacts.updated": {
      const line = e.artifacts
        .map((a: any) => `${a.name} [${a.kind}] (${a.size}B, written by ${a.writers.map((w: any) => w.name).join(", ") || "-"}, read by ${a.readers.map((w: any) => w.name).join(", ") || "-"})`)
        .join("; ");
      if (line !== lastArtifacts) console.log(`${stamp()} # artifacts ${e.artifacts.length}: ${line}`);
      lastArtifacts = line;
      break;
    }
    case "task.updated":
      console.log(`${stamp()} # task #${e.task.id} [${e.task.status}] ${e.task.owner ?? "no owner"}${e.task.ownerId ? ` (${e.task.ownerId})` : ""}: ${e.task.title}${e.task.note ? ` - ${e.task.note}` : ""} (by ${e.task.createdBy})`);
      break;
    case "worktrees.updated": {
      const line = e.worktrees.map((w: any) => `${w.branch} ${w.state} ahead=${w.ahead} dirty=${w.dirty} base=${w.base} agent=${w.agent}${w.agentId ? `(${w.agentId})` : ""}`).join("; ");
      console.log(`${stamp()} # worktrees ${e.worktrees.length}${line ? `: ${line}` : ""}`);
      break;
    }
    case "workflows.updated":
      console.log(`${stamp()} # workflows ${e.workflows.length}: ${e.workflows.map((w: any) => `${w.name} (${w.source}${w.error ? `, INVALID: ${w.error}` : `, ${w.steps.length} steps`}${w.review ? `, IN REVIEW: ${w.review.isNew ? "written" : "changed"} by ${w.review.by}` : ""})`).join("; ")}`);
      break;
    case "workflow.updated":
      onRun(e.run);
      break;
    case "log":
      console.log(`${stamp()} ! ${e.level}: ${e.message}`);
      break;
  }
}

async function startWorkflow() {
  const r = await call("workflow.start", { name: workflowName, input: message === undefined || message === "-" ? "" : message });
  if (!r.ok) {
    console.log(`${stamp()} # workflow.start failed: ${r.error}`);
    finish();
    return;
  }
  console.log(`${stamp()} # workflow ${workflowName} started as ${r.result.runId}`);
}

/** Prints the log lines of a run that are new, answers its gates and, when it has ended, prints the results. */
function onRun(run: any) {
  const depth = run.parentRunId ? (depths.get(run.parentRunId) ?? 0) + 1 : 0;
  const first = !depths.has(run.id);
  depths.set(run.id, depth);
  const pad = "  ".repeat(depth);
  const out = (text: string) => console.log(`${stamp()} ${pad}# ${text}`);
  if (first && run.parentRunId) out(`${run.id} ${run.name}: child of ${run.parentRunId} step ${run.parentStepId}${run.parentItem != null ? ` item ${run.parentItem}` : ""}`);
  for (const c of run.changes) {
    const key = `${run.id}|${c.time}|${c.text}`;
    if (printedChanges.has(key)) continue;
    printedChanges.add(key);
    out(`${run.id} ${c.text}`);
  }
  // Pause flags of the run and its steps: one line when one changes.
  for (const [key, paused, what] of [[`${run.id}`, run.paused === true, "run"], ...run.steps.map((st: any) => [`${run.id}/${st.id}`, st.paused === true, `step ${st.id}`])] as [string, boolean, string][]) {
    if ((printedPaused.get(key) ?? false) === paused) continue;
    printedPaused.set(key, paused);
    out(`${run.id} ${what}: ${paused ? "paused" : "resumed"}`);
  }
  // Items of for_each steps: one line per item, printed again when its status changes.
  for (const step of run.steps) {
    for (const item of step.items ?? []) {
      const key = `${run.id}/${step.id}/${item.index}`;
      if (printedItems.get(key) === item.status) continue;
      printedItems.set(key, item.status);
      const text = item.text.replace(/\s+/g, " ");
      out(`${run.id} ${step.id} item ${item.index} [${item.status}]${item.runId ? ` run ${item.runId}` : ""} ${text.length > 60 ? `${text.slice(0, 59)}…` : text}`);
    }
  }
  for (const step of run.steps) {
    const key = `${run.id}/${step.id}`;
    if (step.status !== "gate" || answeredGates.has(key)) continue;
    answeredGates.add(key);
    void call("workflow.gate", { runId: run.id, stepId: step.id, approve: gateAnswer === "approve", note: "answered by the driver" }).then((r) =>
      out(`${run.id} gate ${gateAnswer === "approve" ? "approved" : "rejected"}: step "${step.id}" (${r.ok ? "sent" : r.error})`),
    );
  }
  if (run.status === "running" || run.status === "interrupted") return;
  out(`${run.id} ${run.status}${run.note ? `: ${run.note}` : ""}`);
  for (const step of run.steps) {
    out(`  ${step.id} [${step.status}${step.paused ? ", paused" : ""}]${step.workflow ? ` runs ${step.workflow}${step.childRunIds?.length ? ` as ${step.childRunIds.join(", ")}` : ""}` : ""}${step.note ? ` ${step.note}` : ""}${step.result ? `\n${step.result}` : ""}`);
  }
  if (workflowName && !run.parentRunId) finish(); // the run that was started, not one of its children
  if (resumeTop && run.id === resumeTop) finish();
}

/** mcp.connect, then the browser's part: GET the sign-in address and follow the redirects to the local callback. */
async function connectAndFollow(server: string, account: string) {
  const r = await call("mcp.connect", { server, account });
  if (!r.ok) {
    console.log(`${stamp()} # connect ${server}@${account} failed: ${r.error}`);
    return;
  }
  console.log(`${stamp()} # connect ${server}@${account}: got a sign-in address, fetching it`);
  try {
    const res = await fetch(r.result.authUrl, { redirect: "follow" });
    console.log(`${stamp()} # sign-in page answered ${res.status}`);
  } catch (e) {
    console.log(`${stamp()} # fetching the sign-in address failed: ${(e as Error).message}`);
  }
}

(async () => {
  let buffer = "";
  const decoder = new TextDecoder();
  for await (const chunk of child.stdout) {
    buffer += decoder.decode(chunk, { stream: true });
    let nl: number;
    while ((nl = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, nl);
      buffer = buffer.slice(nl + 1);
      if (!line.trim()) continue;
      const msg = JSON.parse(line);
      if ("event" in msg) onEvent(msg);
      else waiting.get(msg.id)?.(msg);
    }
  }
})();

const opened = await call("project.open", { path: resolve(projectArg) });
if (!opened.ok) {
  console.error("project.open failed:", opened.error);
  process.exit(1);
}
console.log(`${stamp()} project ${opened.result.project}, default account ${opened.result.defaultAccount}, roles ${opened.result.roles.map((r: any) => r.name).join(", ")}`);
// The agents of earlier runs: interrupted ones one by one, the others as a count.
for (const a of opened.result.agents as any[]) names.set(a.id, a.name);
const interrupted = (opened.result.agents as any[]).filter((a) => a.status === "interrupted");
for (const a of interrupted) console.log(`${stamp()} # earlier agent ${a.id} ${a.name} [${a.role}] interrupted (${a.run ?? "?"}${a.createdAt ? `, created ${a.createdAt}` : ""}) session=${a.sessionId ?? "none"} - ${a.task.replace(/\s+/g, " ").slice(0, 80)}`);
console.log(`${stamp()} # earlier agents: ${interrupted.length} interrupted, ${opened.result.agents.length - interrupted.length} other (${opened.result.messages.length} messages)`);
const runsBefore = (opened.result.workflowRuns ?? []) as any[];
for (const r of runsBefore) if (r.status === "interrupted") console.log(`${stamp()} # earlier run ${r.id} ${r.name} interrupted (started ${r.startedAt}${r.parentRunId ? `, child of ${r.parentRunId}` : ""}) - ${r.steps.map((s: any) => `${s.id}:${s.status}`).join(" ")}`);
if (secret) {
  const m = secret.match(/^([^:]+):([^:]+):([^=]+)=(.*)$/s);
  if (!m) {
    console.error("--secret needs <server>:<account>:<key>=<value>");
    process.exit(2);
  }
  const r = await call("mcp.secret.set", { server: m[1], account: m[2], key: m[3], value: m[4] });
  console.log(`${stamp()} # secret ${m[1]}@${m[2]} ${m[3]}: ${r.ok ? "stored" : r.error}`);
}
if (mcpOnly) {
  // Wait until the opening check and anything the flags started have finished.
  await Bun.sleep(1500);
  while (mcpChecking) await Bun.sleep(300);
  await Bun.sleep(1500);
  while (mcpChecking) await Bun.sleep(300);
  console.log(`${stamp()} done (mcp only)`);
  child.stdin.end();
  await child.exited;
  process.exit(0);
}
if (resumeRunId) {
  const known = new Map(runsBefore.map((r) => [r.id, r]));
  if (!known.has(resumeRunId)) {
    console.error(`no workflow run ${resumeRunId} in this project`);
    child.kill();
    process.exit(1);
  }
  let top = known.get(resumeRunId);
  while (top.parentRunId && known.get(top.parentRunId)?.status === "interrupted") top = known.get(top.parentRunId);
  resumeTop = top.parentRunId ? resumeRunId : top.id;
  const r = await call("workflow.resume", { runId: resumeRunId, stepId: null });
  if (!r.ok) {
    console.error("workflow.resume failed:", r.error);
    child.kill();
    process.exit(1);
  }
  console.log(`${stamp()} # resumed run ${resumeRunId}`);
} else if (resumeId) {
  if (!names.has(resumeId)) {
    console.error(`no agent ${resumeId} in this project`);
    child.kill();
    process.exit(1);
  }
  resumed = true;
  const r = await call("agent.resume", { agentId: resumeId });
  if (!r.ok) {
    console.error("agent.resume failed:", r.error);
    child.kill();
    process.exit(1);
  }
  console.log(`${stamp()} # resumed ${resumeId} (${names.get(resumeId)})`);
} else if (workflowName) {
  await startWorkflow();
} else {
  const sent = await call("master.send", { text: message });
  if (!sent.ok) {
    console.error("master.send failed:", sent.error);
    child.kill();
    process.exit(1);
  }
  masterId = sent.result.id;
  names.set(sent.result.id, sent.result.name);
}
await finished;
console.log(`${stamp()} done: ${JSON.stringify(counts)}`);
child.stdin.end();
await child.exited;
