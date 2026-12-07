import { expect, test } from "bun:test";
import { AgentSession, type AgentHost } from "../src/agent";
import { loadRoles, parseRole } from "../src/roles";

test("spawn_agent lists each spawnable role as name: description, the name alone without one", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  roles.set("bare", parseRole("---\nname: bare\nmodel: m\n---\nP\n", "bare.md", "project"));
  const master = { ...roles.get("master")!, canSpawn: ["explorer", "bare"] };
  const host = { roleDescription: (n: string) => roles.get(n)?.description ?? "" } as unknown as AgentHost;
  const session = new AgentSession(host, {
    id: "a1",
    name: "Master",
    role: master,
    account: { name: "me", configDir: "/x" },
    parent: null,
    persistent: true,
    cwd: "/tmp",
    depth: 0,
    task: "t",
    model: "m",
  } as never) as any;
  expect(session.spawnableRoles()).toBe(`explorer: ${roles.get("explorer")!.description}\nbare`);
  const none = new AgentSession(host, { ...({} as object), id: "a2", name: "X", role: { ...master, canSpawn: [] }, account: { name: "me", configDir: "/x" }, parent: null, persistent: false, cwd: "/tmp", depth: 0, task: "t", model: "m" } as never) as any;
  expect(none.spawnableRoles()).toBe("none");
});
