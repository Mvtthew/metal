// Role definitions: markdown files with YAML frontmatter; the body is the role's prompt.
// Layers, later wins by role name: built-in (repo roles/), global (~/.config/metal/roles), project (.metal/roles).
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { z } from "zod";
import { configRoot } from "./env";

export const METAL_TOOLS = ["spawn_agent", "agent_status", "report_result", "ask_user", "ask_parent", "ask_agent", "reply", "wait_agent", "memory_read", "memory_write", "memory_search", "artifact_put", "artifact_get", "artifact_list", "task_create", "task_update", "task_list", "workflow_list", "workflow_read", "workflow_create", "workflow_update", "workflow_run", "workflow_status"] as const;

const Frontmatter = z
  .object({
    name: z.string().regex(/^[a-z][a-z0-9-]*$/),
    title: z.string().optional(),
    /** One or two sentences on what the role is for; shown to agents that may start it. */
    description: z.string().default(""),
    model: z.string(),
    effort: z.enum(["low", "medium", "high", "xhigh", "max"]).optional(),
    account: z.string().default("inherit"),
    tools: z.array(z.string()).default([]),
    allowed_tools: z.array(z.string()).default([]),
    metal_tools: z.array(z.enum(METAL_TOOLS)).default([]),
    /** Registry servers the role uses. A required one that is not connected holds the agent back. */
    mcp_servers: z.array(z.object({ name: z.string().min(1), optional: z.boolean().default(false) }).strict()).default([]),
    setting_sources: z.array(z.enum(["user", "project", "local"])).default([]),
    can_spawn: z.array(z.string()).default([]),
    isolation: z.enum(["shared", "worktree", "none"]).default("shared"),
    /** append: the role prompt is added to Claude Code's own system prompt. replace: it is the whole prompt. */
    prompt_mode: z.enum(["append", "replace"]).default("append"),
  })
  .strict();

export type RoleSource = "builtin" | "global" | "project";

export interface Role {
  name: string;
  title: string;
  description: string;
  model: string;
  effort: "low" | "medium" | "high" | "xhigh" | "max" | null;
  account: string;
  tools: string[];
  allowedTools: string[];
  metalTools: (typeof METAL_TOOLS)[number][];
  mcpServers: { name: string; optional: boolean }[];
  settingSources: ("user" | "project" | "local")[];
  canSpawn: string[];
  isolation: "shared" | "worktree" | "none";
  promptMode: "append" | "replace";
  prompt: string;
  source: RoleSource;
  file: string;
}

export function parseRole(text: string, file: string, source: RoleSource): Role {
  const m = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/);
  if (!m) throw new Error(`${file}: missing YAML frontmatter`);
  const parsed = Frontmatter.safeParse(Bun.YAML.parse(m[1]!));
  if (!parsed.success) throw new Error(`${file}: ${z.prettifyError(parsed.error)}`);
  const f = parsed.data;
  // wait_agent goes with spawn_agent: whoever can start an agent must be able to wait for it again.
  const metalTools = [...new Set([...f.metal_tools, ...(f.metal_tools.includes("spawn_agent") ? (["wait_agent"] as const) : [])])];
  const seen = new Set<string>();
  for (const u of f.mcp_servers) {
    if (seen.has(u.name)) throw new Error(`${file}: mcp_servers lists "${u.name}" twice`);
    seen.add(u.name);
  }
  const prompt = m[2]!.trim();
  if (!prompt) throw new Error(`${file}: the role has no prompt`);
  return {
    name: f.name,
    title: f.title ?? f.name[0]!.toUpperCase() + f.name.slice(1),
    description: f.description.trim(),
    model: f.model,
    effort: f.effort ?? null,
    account: f.account,
    tools: f.tools,
    allowedTools: f.allowed_tools,
    metalTools,
    mcpServers: f.mcp_servers,
    settingSources: f.setting_sources,
    canSpawn: f.can_spawn,
    isolation: f.isolation,
    promptMode: f.prompt_mode,
    prompt,
    source,
    file,
  };
}

export function builtinRolesDir(): string {
  return process.env.METAL_ROLES_DIR ?? resolve(import.meta.dir, "..", "..", "roles");
}

function readDir(dir: string, source: RoleSource): Role[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => f.endsWith(".md"))
    .sort()
    .map((f) => parseRole(readFileSync(join(dir, f), "utf8"), join(dir, f), source));
}

export function loadRoles(projectDir: string | null, dirs?: { builtin?: string; global?: string }): Map<string, Role> {
  const roles = new Map<string, Role>();
  const layers: Role[][] = [
    readDir(dirs?.builtin ?? builtinRolesDir(), "builtin"),
    readDir(dirs?.global ?? join(configRoot(), "roles"), "global"),
    projectDir ? readDir(join(projectDir, ".metal", "roles"), "project") : [],
  ];
  for (const layer of layers) for (const role of layer) roles.set(role.name, role);
  for (const role of roles.values()) {
    for (const target of role.canSpawn) {
      if (!roles.has(target)) throw new Error(`${role.file}: can_spawn names an unknown role "${target}"`);
    }
  }
  return roles;
}
