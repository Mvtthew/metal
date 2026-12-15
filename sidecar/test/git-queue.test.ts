import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { GitQueue } from "../src/git";
import { git, WorktreeManager, type WorktreeStore } from "../src/worktree";
import type { WorktreeRow } from "../src/store";

test("a first job goes after the running job and ahead of the waiting ones; first jobs keep their order", async () => {
  const q = new GitQueue();
  const order: string[] = [];
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const job = (name: string, wait?: Promise<void>) => async () => {
    order.push(name);
    await wait;
    return name;
  };
  const a = q.run(job("A", gate));
  const b = q.run(job("B"));
  const c = q.run(job("C"));
  const d = q.run(job("D"), { first: true });
  const e = q.run(job("E"), { first: true });
  release();
  expect(await Promise.all([a, b, c, d, e])).toEqual(["A", "B", "C", "D", "E"]);
  expect(order).toEqual(["A", "D", "E", "B", "C"]);
});

test("a rejecting job does not block the next; results and rejections reach the caller", async () => {
  const q = new GitQueue();
  const bad = q.run(async () => {
    throw new Error("boom");
  });
  const good = q.run(async () => 7);
  await expect(bad).rejects.toThrow("boom");
  expect(await good).toBe(7);
});

let dir: string;
let project: string;
let rows: Map<string, WorktreeRow>;

beforeEach(async () => {
  dir = mkdtempSync(join(tmpdir(), "metal-gq-"));
  project = join(dir, "project");
  mkdirSync(project);
  rows = new Map();
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

async function g(cwd: string, ...args: string[]) {
  const r = await git(cwd, ["-c", "user.name=Test", "-c", "user.email=test@example.com", ...args]);
  if (r.code !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr}`);
}

test("a first clean-up finishes before a list that is still looking at other worktrees", async () => {
  await g(project, "init", "-b", "main");
  writeFileSync(join(project, "a.txt"), "one\n");
  await g(project, "add", "a.txt");
  await g(project, "commit", "-m", "init");
  const store: WorktreeStore = {
    save: (r) => void rows.set(r.branch, r),
    delete: (b) => void rows.delete(b),
    load: () => [...rows.values()],
  };
  const mgr = new WorktreeManager(project, { runId: "run-1", store, inUse: () => false, idleInspectMs: 0 } as never);
  const kept: string[] = [];
  for (let n = 0; n < 3; n++) {
    const r = await mgr.create("developer", { id: `k${n}`, name: `Developer #${n + 1}` });
    writeFileSync(join(r.path, `f${n}.txt`), "x");
    await g(r.path, "add", `f${n}.txt`);
    await g(r.path, "commit", "-m", `c${n}`);
    writeFileSync(join(r.path, "dirty.txt"), "x");
    kept.push(r.branch);
  }
  const clean = await mgr.create("developer", { id: "c1", name: "Developer #9" });
  const order: string[] = [];
  const list = mgr.list().then((l) => (order.push("list"), l));
  const done = mgr.cleanup(clean.branch, { first: true }).then((r) => (order.push("cleanup"), r));
  expect(await done).toBe("deleted");
  const listed = await list;
  expect(order).toEqual(["cleanup", "list"]);
  expect(listed.map((w) => w.branch)).not.toContain(clean.branch);
  expect(listed.map((w) => w.branch).sort()).toEqual([...kept].sort());
});
