import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AgentSession } from "../src/agent";
import { Orchestrator } from "../src/orchestrator";
import { Event as EventSchema, type AccountState, type Event } from "../src/protocol";

// The orchestrator's own probe is replaced, as in the other orchestrator tests: no SDK process, no model.

let base: string;
let project: string;
let saved: string | undefined;
let events: Event[];
let o: Orchestrator;
let probes: string[];
const spies: { mockRestore(): void }[] = [];

const usage = (percent: number): AccountState["usage"] => [{ kind: "session", percent, resetsAt: "2099-01-01T00:00:00.000+00:00" }];

function make(probe: (state: AccountState) => Promise<void>) {
  events = [];
  probes = [];
  o = new Orchestrator((e) => events.push(e), {
    probe: async (a, state) => {
      probes.push(a.name);
      await probe(state);
    },
  });
}

const updates = () => events.flatMap((e) => (e.event === "account.updated" ? [e.account] : []));

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "metal-early-"));
  project = join(base, "project");
  mkdirSync(project);
  mkdirSync(join(base, "config"));
  writeFileSync(join(base, "config", "accounts.toml"), `[accounts.me]\nconfig_dir = "${base}"\n\n[accounts.other]\nconfig_dir = "${base}"\n`);
  saved = process.env.METAL_CONFIG_DIR;
  process.env.METAL_CONFIG_DIR = join(base, "config");
  process.env.METAL_REGISTRY_FILE = join(base, "no-builtin-registry.toml");
  // An agent that is created is never started: no SDK session, no model.
  spies.push(spyOn(AgentSession.prototype, "start").mockImplementation(() => {}));
});

afterEach(() => {
  for (const e of events) EventSchema.parse(e);
  o.shutdown();
  for (const s of spies.splice(0)) s.mockRestore();
  if (saved === undefined) delete process.env.METAL_CONFIG_DIR;
  else process.env.METAL_CONFIG_DIR = saved;
  delete process.env.METAL_REGISTRY_FILE;
});

async function waitFor(what: string, f: () => boolean, ms = 3000) {
  const end = Date.now() + ms;
  while (!f()) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(5);
  }
}

test("project.open answers at once; the project's account is checked in the background and its usage is sent, no agent started", async () => {
  make(async (state) => {
    await Bun.sleep(30);
    state.ok = true;
    state.checked = true;
    state.plan = "Claude Max";
    state.usage = usage(42);
  });
  const snap = o.openProject(project);
  expect(snap.accounts.find((a) => a.name === "me")).toMatchObject({ checked: false, usage: [] }); // not waited for
  await waitFor("account.updated with usage", () => updates().some((a) => a.usage.length > 0));
  expect(updates().at(-1)).toMatchObject({ name: "me", ok: true, checked: true, plan: "Claude Max", paused: false, usage: [{ kind: "session", percent: 42 }] });
  expect(o.snapshot().agents).toEqual([]);
  expect(probes).toEqual(["me"]); // only the project's account
  expect(o.snapshot().accounts.find((a) => a.name === "other")).toMatchObject({ checked: false });
});

test("a failing early check does not break project.open; the account shows the problem and the next start checks again", async () => {
  let fail = true;
  make(async (state) => {
    state.checked = true;
    state.ok = !fail;
    state.problem = fail ? "not signed in" : null;
  });
  expect(() => o.openProject(project)).not.toThrow();
  await waitFor("the failed check", () => updates().some((a) => a.problem === "not signed in"));
  expect(updates().at(-1)).toMatchObject({ name: "me", ok: false, checked: true, problem: "not signed in" });
  await expect(o.sendToMaster("hello")).rejects.toThrow(/blocked: not signed in/);
  expect(probes).toEqual(["me", "me"]); // asked again at the start
  fail = false;
  await o.sendToMaster("hello again").catch(() => {}); // the account is fine now (the session itself is not what is tested)
  expect(probes.length).toBe(3);
  expect(o.snapshot().accounts.find((a) => a.name === "me")).toMatchObject({ ok: true, problem: null });
});

test("an account at or over pause_at_percent is paused from the start", async () => {
  make(async (state) => {
    state.ok = true;
    state.checked = true;
    state.usage = usage(97);
  });
  const snap = o.openProject(project);
  expect(snap.limits.pauseAtPercent).toBeLessThanOrEqual(97);
  await waitFor("the pause", () => updates().some((a) => a.paused));
  expect(updates().at(-1)).toMatchObject({ name: "me", paused: true, usage: [{ percent: 97 }] });
  expect(o.snapshot().accounts.find((a) => a.name === "me")!.pauseReason).toBeTruthy();
  expect(o.snapshot().agents).toEqual([]);
});

test("the first agent reuses the early check instead of probing again", async () => {
  make(async (state) => {
    state.ok = true;
    state.checked = true;
  });
  o.openProject(project);
  await waitFor("the check", () => probes.length === 1 && updates().length > 0);
  await o.sendToMaster("hello").catch(() => {});
  expect(probes).toEqual(["me"]);
});
