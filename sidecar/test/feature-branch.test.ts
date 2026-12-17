import { beforeEach, expect, test } from "bun:test";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { git } from "../src/worktree";
import { ROLE, inputs, sdk, sessions, until, useChat } from "./chat-harness";

// A Leader (role with `integration: feature`) owns one feature branch. Its Developers' worktrees are cut from it and merged into it
// by the sidecar when they report; a task is done only after a clean merge.

const chat = useChat();

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout;
}

beforeEach(async () => {
  const roles = join(chat.project, ".metal", "roles");
  writeFileSync(join(roles, "master.md"), ROLE("master", "can_spawn: [lead, plain, dev]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "lead.md"), ROLE("lead", "can_spawn: [dev, tester]\nintegration: feature\n", "spawn_agent, report_result, reply, task_create, task_update, task_list"));
  writeFileSync(join(roles, "plain.md"), ROLE("plain", "can_spawn: [dev, tester]\n", "spawn_agent, report_result, reply"));
  writeFileSync(join(roles, "dev.md"), ROLE("dev", "isolation: worktree\n"));
  writeFileSync(join(roles, "tester.md"), ROLE("tester"));
  await g(chat.project, "init", "-b", "main");
  writeFileSync(join(chat.project, ".gitignore"), ".metal/\n");
  writeFileSync(join(chat.project, "a.txt"), "one\ntwo\nthree\n");
  writeFileSync(join(chat.project, "b.txt"), "b\n");
  await g(chat.project, "add", ".");
  await g(chat.project, "commit", "-m", "start");
});

async function withLeader(roleName = "lead") {
  const { o, master } = await chat.withMaster();
  const lead = (await o.spawnChild(master, roleName, "lead the feature")) as AgentSession;
  sdk.init(lead, `sess-${lead.info.id}`);
  return { o, master, lead };
}

async function startDev(o: Orchestrator, lead: AgentSession, taskId?: number) {
  const d = (await o.spawnChild(lead, "dev", "build it", undefined, taskId)) as AgentSession;
  await until("its worktree", () => d.wasOpened);
  sdk.init(d, `sess-${d.info.id}`);
  return d;
}

async function commitIn(d: AgentSession, file: string, text: string) {
  writeFileSync(join(d.info.cwd, file), text);
  await g(d.info.cwd, "add", file);
  await g(d.info.cwd, "commit", "-m", `change ${file}`);
}

async function report(d: AgentSession, text = "built") {
  d.reportResult(text);
  sdk.result(d);
  return await d.finished;
}

const task = (o: Orchestrator, id: number) => o.snapshot().tasks.find((t) => t.id === id)!;
const addTask = (o: Orchestrator, who: AgentSession, input: { title: string; needs?: number[]; files?: string[] }) => Number(/#(\d+)/.exec(o.taskCreate(who, input))![1]);
const feature = (o: Orchestrator, lead: AgentSession) => (o as any).worktrees.featureOf(lead.info.id) as { branch: string; path: string; base: string };
const inbox = (a: AgentSession) => inputs(a).map(String).join("\n");

test("two Developers on different files are merged into the feature branch when they report; the tasks are done", async () => {
  const { o, master, lead } = await withLeader();
  const t1 = addTask(o, master, { title: "A", files: ["a.txt"] });
  const t2 = addTask(o, master, { title: "B", files: ["b.txt"] });
  const d1 = await startDev(o, lead, t1);
  const d2 = await startDev(o, lead, t2);
  const f = feature(o, lead);
  expect(f).toBeDefined();
  expect(o.snapshot().worktrees.find((w) => w.branch === d1.info.branch)).toMatchObject({ parent: f.branch });
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  await commitIn(d2, "b.txt", "B2\n");
  expect(await report(d1)).toContain(`Merged into ${f.branch}.`);
  expect(await report(d2)).toContain(`Merged into ${f.branch}.`);
  expect(task(o, t1).status).toBe("done");
  expect(task(o, t2).status).toBe("done");
  expect(readFileSync(join(f.path, "a.txt"), "utf8")).toBe("ONE\ntwo\nthree\n");
  expect(readFileSync(join(f.path, "b.txt"), "utf8")).toBe("B2\n");
  // The project branch is untouched until the user merges.
  expect(readFileSync(join(chat.project, "a.txt"), "utf8")).toBe("one\ntwo\nthree\n");
});

test("a Developer started afterwards is cut from the feature branch and sees the earlier commits", async () => {
  const { o, lead } = await withLeader();
  const d1 = await startDev(o, lead);
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  await report(d1);
  const d3 = await startDev(o, lead);
  expect(readFileSync(join(d3.info.cwd, "a.txt"), "utf8")).toBe("ONE\ntwo\nthree\n");
});

test("a conflict blocks the task; after the Developer resolves it and reports again the task is done", async () => {
  const { o, master, lead } = await withLeader();
  const t1 = addTask(o, master, { title: "A" });
  const t2 = addTask(o, master, { title: "B" });
  const d1 = await startDev(o, lead, t1);
  const d2 = await startDev(o, lead, t2);
  const f = feature(o, lead);
  await commitIn(d1, "a.txt", "one\nFIRST\nthree\n");
  await commitIn(d2, "a.txt", "one\nSECOND\nthree\n");
  expect(await report(d1)).toContain("Merged into");
  const result = await report(d2);
  expect(result).toContain("NOT merged");
  expect(result).toContain(`conflict with ${f.branch} in a.txt`);
  expect(task(o, t2)).toMatchObject({ status: "blocked" });
  expect(task(o, t2).note).toMatch(/^conflict with /);
  expect(await g(f.path, "status", "--porcelain")).toBe(""); // the feature folder is clean again

  // The Developer merges the feature branch into its own branch, resolves, commits.
  await o.messageChild(lead, d2.info.name, `merge ${f.branch} into your branch`);
  expect(task(o, t2).status).toBe("doing");
  await g(d2.info.cwd, "merge", f.branch).catch(() => {});
  writeFileSync(join(d2.info.cwd, "a.txt"), "one\nFIRST SECOND\nthree\n");
  await g(d2.info.cwd, "add", "a.txt");
  await g(d2.info.cwd, "commit", "-m", "resolve");
  expect(await report(d2, "resolved")).toContain("Merged into");
  expect(task(o, t2).status).toBe("done");
  expect(readFileSync(join(f.path, "a.txt"), "utf8")).toBe("one\nFIRST SECOND\nthree\n");
});

test("'Now free' reaches the Leader only after the merge succeeded", async () => {
  const { o, master, lead } = await withLeader();
  const t1 = addTask(o, master, { title: "First" });
  const t2 = addTask(o, master, { title: "Second", needs: [t1] });
  const other = addTask(o, master, { title: "Other" });
  const d1 = await startDev(o, lead, t1);
  const dx = await startDev(o, lead, other);
  await commitIn(dx, "a.txt", "one\nX\nthree\n");
  await report(dx);
  await commitIn(d1, "a.txt", "one\nY\nthree\n");
  await report(d1);
  await Bun.sleep(20);
  expect(task(o, t1).status).toBe("blocked");
  sdk.result(lead); // the Leader reads both results
  await until("both results", () => inbox(lead).includes("Result from Dev #1"));
  expect(inbox(lead)).not.toContain("Now free");
  await o.messageChild(lead, d1.info.name, "resolve");
  await g(d1.info.cwd, "merge", feature(o, lead).branch).catch(() => {});
  writeFileSync(join(d1.info.cwd, "a.txt"), "one\nXY\nthree\n");
  await g(d1.info.cwd, "add", "a.txt");
  await g(d1.info.cwd, "commit", "-m", "resolve");
  await report(d1);
  sdk.result(lead); // the Leader reads the second result
  await until("the Now free line", () => inbox(lead).includes("Now free: #" + t2));
});

test("a changed path outside the task's files is named in the result", async () => {
  const { o, master, lead } = await withLeader();
  const t1 = addTask(o, master, { title: "A", files: ["a.txt"] });
  const d1 = await startDev(o, lead, t1);
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  await commitIn(d1, "stray.txt", "x\n");
  expect(await report(d1)).toContain("Changed outside its list: stray.txt");
});

test('in_worktree_of "feature" gives the feature folder to a Tester, and is refused for a role without a feature branch', async () => {
  const { o, lead } = await withLeader();
  const t = (await o.spawnChild(lead, "tester", "check it", "feature")) as AgentSession;
  const f = feature(o, lead);
  expect(t.info.branch).toBe(f.branch);
  expect(t.info.cwd).toBe(f.path);
  const plain = await withLeader("plain");
  await expect(plain.o.spawnChild(plain.lead, "tester", "check it", "feature")).rejects.toThrow(/works only for a role with a feature branch/);
});

test("the user's merge of the feature branch brings the work into the project and the package rows go", async () => {
  const { o, lead } = await withLeader();
  const d1 = await startDev(o, lead);
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  await report(d1);
  const f = feature(o, lead);
  await o.worktreeMerge(f.branch);
  expect(readFileSync(join(chat.project, "a.txt"), "utf8")).toBe("ONE\ntwo\nthree\n");
  const left = o.snapshot().worktrees.map((w) => w.branch);
  expect(left).not.toContain(d1.info.branch!);
  expect(left).not.toContain(f.branch);
  expect(existsSync(f.path)).toBe(false);
});

test("a Leader's own report names its feature branch and the commits ahead", async () => {
  const { o, lead } = await withLeader();
  const d1 = await startDev(o, lead);
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  await report(d1);
  sdk.result(lead); // the Leader reads the result of Dev #1
  await until("the result", () => inbox(lead).includes("Result from Dev #1"));
  lead.reportResult("done");
  sdk.result(lead);
  expect(await lead.finished).toMatch(/Feature branch .*: \d+ commits? ahead of main\. The user merges it in the app\./);
});

test("a Developer started by a role without a feature branch has no parent and is not merged", async () => {
  const { o, lead } = await withLeader("plain");
  const d1 = await startDev(o, lead);
  expect(o.snapshot().worktrees.find((w) => w.branch === d1.info.branch)?.parent ?? null).toBeNull();
  await commitIn(d1, "a.txt", "ONE\ntwo\nthree\n");
  const result = await report(d1);
  expect(result).not.toContain("Merged into");
  expect(result).not.toContain("NOT merged");
  expect(sessions(o).size).toBeGreaterThan(0);
});

test("the user's merge keeps a package in conflict: its worktree and branch stay, only the merged package goes", async () => {
  const { o, master, lead } = await withLeader();
  const t1 = addTask(o, master, { title: "A" });
  const t2 = addTask(o, master, { title: "B" });
  const d1 = await startDev(o, lead, t1);
  const d2 = await startDev(o, lead, t2);
  const f = feature(o, lead);
  await commitIn(d1, "a.txt", "one\nFIRST\nthree\n");
  await commitIn(d2, "a.txt", "one\nSECOND\nthree\n");
  expect(await report(d1)).toContain("Merged into");
  expect(await report(d2)).toContain("NOT merged");
  expect((o as any).worktrees.get(d2.info.branch!)).toMatchObject({ integrated: "conflict" });

  await o.worktreeMerge(f.branch);

  expect(readFileSync(join(chat.project, "a.txt"), "utf8")).toBe("one\nFIRST\nthree\n");
  const rows = o.snapshot().worktrees;
  expect(rows.map((w) => w.branch)).not.toContain(d1.info.branch!);
  expect(rows.find((w) => w.branch === d2.info.branch)).toMatchObject({ integrated: "conflict" });
  expect((await git(chat.project, ["rev-parse", "--verify", d2.info.branch!])).code).toBe(0);
  expect(existsSync(d2.info.cwd)).toBe(true);
});
