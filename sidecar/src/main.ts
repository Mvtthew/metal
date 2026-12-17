// Sidecar entry point. Speaks the protocol in protocol.ts over stdio, one JSON object per line.
// stdout carries only protocol lines; diagnostics go to stderr.
import { Orchestrator } from "./orchestrator";
import { PROTOCOL_VERSION, Request, type Event, type Response } from "./protocol";

function write(obj: Response | Event) {
  process.stdout.write(JSON.stringify(obj) + "\n");
}

const orchestrator = new Orchestrator(write, { modelOverride: process.env.METAL_MODEL_OVERRIDE || undefined });

async function dispatch(req: Request): Promise<unknown> {
  switch (req.method) {
    case "hello":
      return { protocol: PROTOCOL_VERSION, ...orchestrator.snapshot() };
    case "project.open": {
      orchestrator.openProject(req.params.path);
      await orchestrator.ready(); // the worktree list is part of the snapshot
      return orchestrator.snapshot();
    }
    case "snapshot":
      return orchestrator.snapshot();
    case "master.send":
      return orchestrator.sendToMaster(req.params.text, req.params.attachments, req.params.now);
    case "session.new":
      return orchestrator.newSession();
    case "agent.send":
      return orchestrator.sendToAgent(req.params.agentId, req.params.text, req.params.attachments, req.params.now);
    case "agent.events":
      return orchestrator.eventsOf(req.params.agentId);
    case "agent.interrupt":
      return orchestrator.interrupt(req.params.agentId);
    case "agent.stop":
      return orchestrator.stop(req.params.agentId);
    case "agent.pause":
      return orchestrator.pauseAgent(req.params.agentId);
    case "agent.resume":
      return orchestrator.resumeAgent(req.params.agentId);
    case "approval.resolve":
      return orchestrator.resolveApproval(req.params.approvalId, req.params.decision);
    case "question.answer":
      return orchestrator.answerQuestion(req.params.questionId, req.params.text);
    case "account.resume":
      return orchestrator.resumeAccount(req.params.account);
    case "limits.set":
      return orchestrator.setLimit(req.params.scope, req.params.key, req.params.account, req.params.value);
    case "cleanup.settings_set":
      return orchestrator.setCleanupSetting(req.params.key, req.params.value);
    case "notifications.set":
      return orchestrator.setNotification(req.params.key, req.params.value);
    case "mcp.check":
      return orchestrator.mcpCheck(req.params.server, req.params.account);
    case "mcp.connect":
      return orchestrator.mcpConnect(req.params.server, req.params.account);
    case "mcp.secret.set":
      return orchestrator.mcpSecretSet(req.params.server, req.params.account, req.params.key, req.params.value);
    case "mcp.signout":
      return orchestrator.mcpSignOut(req.params.server, req.params.account);
    case "mcp.reconnect":
      return orchestrator.mcpReconnect(req.params.server);
    case "mcp.read":
      return orchestrator.mcpReadRequest(req.params.name);
    case "mcp.write":
      return orchestrator.mcpWriteRequest(req.params.name, req.params.scope, req.params.server, req.params.baseUpdatedAt);
    case "mcp.delete":
      return orchestrator.mcpDeleteRequest(req.params.name, req.params.scope);
    case "mcp.import.list":
      return orchestrator.mcpImportListRequest();
    case "mcp.import":
      return orchestrator.mcpImportRequest(req.params.account, req.params.names, req.params.scope);
    case "hold.skip":
      return orchestrator.holdSkipRequest(req.params.agentId);
    case "memory.read":
      return orchestrator.memoryReadRequest(req.params.scope, req.params.role, req.params.path);
    case "memory.history":
      return orchestrator.memoryHistoryRequest(req.params.scope, req.params.role, req.params.path);
    case "memory.write":
      return orchestrator.memoryWriteRequest(req.params.scope, req.params.role, req.params.path, req.params.body, req.params.baseUpdatedAt);
    case "artifact.read":
      return orchestrator.artifactReadRequest(req.params.name);
    case "task.create":
      return orchestrator.taskCreateRequest(req.params.title, req.params.detail, req.params);
    case "task.update":
      return orchestrator.taskUpdateRequest(req.params.id, req.params);
    case "task.delete":
      return orchestrator.taskDeleteRequest(req.params.id);
    case "tasks.clear_done":
      return orchestrator.tasksClearDoneRequest();
    case "trash.put":
      return orchestrator.trashPutRequest(req.params.items);
    case "trash.restore":
      return orchestrator.trashRestoreRequest(req.params.ids);
    case "trash.empty":
      return orchestrator.trashEmptyRequest();
    case "cleanup.run":
      return orchestrator.cleanupRunRequest(req.params.target, req.params.role, req.params.mode, req.params.items);
    case "cleanup.undo":
      return orchestrator.cleanupUndoRequest(req.params.id);
    case "pin.set":
      return orchestrator.pinSetRequest(req.params.item, req.params.pinned);
    case "artifact.delete":
      return orchestrator.artifactDeleteRequest(req.params.name);
    case "screenshot.review":
      return orchestrator.screenshotReviewRequest(req.params.id, req.params.decision, req.params.note, req.params.regions);
    case "design.skip":
      return orchestrator.designSkipRequest(req.params.taskId);
    case "screenshot.delete":
      return orchestrator.screenshotDeleteRequest(req.params.id);
    case "project.account.set":
      return orchestrator.projectAccountSet(req.params.account);
    case "worktrees.refresh":
      return orchestrator.worktreesRefresh();
    case "worktree.merge":
      return orchestrator.worktreeMerge(req.params.branch);
    case "worktree.remove":
      return orchestrator.worktreeRemove(req.params.branch, req.params.force);
    case "worktree.setup.approve":
      return orchestrator.worktreeSetupApprove(req.params.command);
    case "workflow.start":
      return orchestrator.workflowStartRequest(req.params.name, req.params.input);
    case "workflow.stop":
      return orchestrator.workflowStopRequest(req.params.runId);
    case "workflow.pause":
      return orchestrator.workflowPauseRequest(req.params.runId, req.params.stepId);
    case "workflow.resume":
      return orchestrator.workflowResumeRequest(req.params.runId, req.params.stepId);
    case "workflow.gate":
      return orchestrator.workflowGateRequest(req.params.runId, req.params.stepId, req.params.approve, req.params.note);
    case "workflows.refresh":
      return orchestrator.workflowsRefresh();
    case "workflow.edit":
      return orchestrator.workflowEditRequest(req.params.runId, req.params.edit);
    case "workflow.review":
      return orchestrator.workflowReviewRequest(req.params.name, req.params.approve);
    case "workflow.write":
      return orchestrator.workflowWriteRequest(req.params.name, req.params.scope, req.params.workflow, req.params.baseUpdatedAt);
    case "workflow.delete":
      return orchestrator.workflowDeleteRequest(req.params.name, req.params.scope);
    case "role.read":
      return orchestrator.roleReadRequest(req.params.name);
    case "role.write":
      return orchestrator.roleWriteRequest(req.params.name, req.params.scope, req.params.role, req.params.baseUpdatedAt);
    case "role.delete":
      return orchestrator.roleDeleteRequest(req.params.name, req.params.scope);
    case "roles.reload":
      return orchestrator.rolesReloadRequest();
    case "usage.report":
      return orchestrator.usageReportRequest(req.params);
    case "usage.export":
      return orchestrator.usageExportRequest(req.params);
    case "usage.prices":
      return orchestrator.usagePricesRequest();
    case "lines.report":
      return orchestrator.linesReportRequest(req.params);
    case "git.status":
      return orchestrator.git().status(req.params.branch);
    case "git.diff":
      return orchestrator.git().diff(req.params.branch, req.params.path, req.params.side, req.params.commit, req.params.context);
    case "git.show":
      return orchestrator.git().show(req.params.branch, req.params.hash);
    case "git.stage":
      return orchestrator.git().stage(req.params.branch, req.params.items);
    case "git.unstage":
      return orchestrator.git().unstage(req.params.branch, req.params.items);
    case "git.commit":
      return orchestrator.git().commit(req.params.branch, req.params.message);
    case "git.discard":
      return orchestrator.git().discard(req.params.branch, req.params.items);
    case "git.log":
      return orchestrator.git().log(req.params.ref, req.params.base, req.params.limit, req.params.cursor);
    case "git.branches":
      return orchestrator.git().branches();
    case "git.switch":
      return orchestrator.git().switchTo(req.params.name);
    case "git.branch.create":
      return orchestrator.git().createBranch(req.params.name, req.params.from);
    case "git.fetch":
      return orchestrator.git().fetch();
    case "git.pull":
      return orchestrator.git().pull();
    case "git.push":
      return orchestrator.git().push(req.params.branch);
    case "git.pr":
      return orchestrator.git().pr(req.params.branch, req.params.base, req.params.title, req.params.body, req.params.draft);
    case "git.refresh":
      return orchestrator.git().refresh();
    case "search.query":
      return orchestrator.searchRequest(req.params);
    case "agent.toolDetail":
      return orchestrator.toolDetailRequest(req.params.agentId, req.params.callId);
    case "queue.edit":
      return orchestrator.queueEditRequest(req.params.agentId, req.params.id, req.params.text);
    case "queue.remove":
      return orchestrator.queueRemoveRequest(req.params.agentId, req.params.id);
    case "queue.sendNow":
      return orchestrator.queueSendNowRequest(req.params.agentId, req.params.id);
    case "background.stop":
      return orchestrator.backgroundStopRequest(req.params.agentId, req.params.taskId, req.params.notify);
    case "agent.restart":
      return orchestrator.agentRestartRequest(req.params.agentId);
  }
}

async function handleLine(line: string) {
  let id = -1;
  try {
    const raw = JSON.parse(line);
    if (typeof raw?.id === "number") id = raw.id;
    const parsed = Request.safeParse(raw);
    if (!parsed.success) throw new Error(`bad request: ${parsed.error.issues.map((i) => `${i.path.join(".")} ${i.message}`).join("; ")}`);
    const result = await dispatch(parsed.data);
    write({ id, ok: true, result: result ?? null });
  } catch (e) {
    write({ id, ok: false, error: (e as Error).message ?? String(e) });
  }
}

function shutdown() {
  orchestrator.shutdown();
  process.exit(0);
}
process.on("SIGTERM", shutdown);
process.on("SIGINT", shutdown);
process.on("unhandledRejection", (e) => {
  console.error("unhandled rejection:", e);
  write({ event: "log", level: "error", message: `internal error: ${(e as Error)?.message ?? e}` });
});

let buffer = "";
const decoder = new TextDecoder();
for await (const chunk of Bun.stdin.stream()) {
  buffer += decoder.decode(chunk, { stream: true });
  let nl: number;
  while ((nl = buffer.indexOf("\n")) >= 0) {
    const line = buffer.slice(0, nl).trim();
    buffer = buffer.slice(nl + 1);
    if (line) void handleLine(line); // requests run concurrently; a long one must not block the rest
  }
}
// stdin closed: the app is gone.
shutdown();
