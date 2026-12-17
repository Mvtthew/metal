// Role definitions: markdown files with YAML frontmatter; the body is the role's prompt.
// Layers, later wins by role name: built-in (repo roles/), global (~/.config/metal/roles), project (.metal/roles).
import { existsSync, lstatSync, readdirSync, readFileSync, realpathSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { z } from "zod";
import { configRoot } from "./env";
import { noteUpdatedAt } from "./memory";

export const METAL_TOOLS = ["spawn_agent", "agent_status", "report_result", "ask_user", "ask_parent", "ask_agent", "reply", "stop_agent", "message_agent", "memory_read", "memory_write", "memory_search", "memory_delete", "artifact_put", "artifact_get", "artifact_list", "screenshot_submit", "screenshot_url", "screenshot_window", "screenshot_list", "mockup_submit", "mockup_wait", "mockup_list", "task_create", "task_update", "task_list", "workflow_list", "workflow_read", "workflow_create", "workflow_update", "workflow_run", "workflow_status", "wait"] as const;

/** What a role name looks like; the file is `<name>.md`. */
export const ROLE_NAME = /^[a-z][a-z0-9-]*$/;

const EffortEnum = z.enum(["low", "medium", "high", "xhigh", "max"]);
const TierSpecFm = z.object({ model: z.string().min(1), effort: EffortEnum.optional() }).strict();
const TiersFm = z.object({ mechanical: TierSpecFm.optional(), hard: TierSpecFm.optional() }).strict();

const Frontmatter = z
  .object({
    name: z.string().regex(ROLE_NAME),
    title: z.string().optional(),
    /** A kebab-case icon name (Lucide) shown next to the role in the app. */
    icon: z.string().regex(/^[a-z0-9-]+$/).optional(),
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
    /** Tasks flagged needs_design hold back this role's agents until the design review is decided. */
    waits_for_design: z.boolean().default(false),
    /** Model (and effort) for the mechanical and hard tiers; a tier left out uses the role's own model. */
    tiers: TiersFm.default({}),
    /** feature: the agents this role starts work on branches cut from one feature branch. */
    integration: z.enum(["none", "feature"]).default("none"),
    /** append: the role prompt is added to Claude Code's own system prompt. replace: it is the whole prompt. */
    prompt_mode: z.enum(["append", "replace"]).default("append"),
  })
  .strict();

export type RoleSource = "builtin" | "global" | "project";

export interface Role {
  name: string;
  title: string;
  icon?: string;
  description: string;
  model: string;
  effort: "low" | "medium" | "high" | "xhigh" | "max" | null;
  account: string;
  tools: string[];
  allowedTools: string[];
  metalTools: (typeof METAL_TOOLS)[number][];
  /** `metal_tools` as the file lists them, without the tools added for `spawn_agent` and without a `wait_agent` an old file still lists. */
  writtenMetalTools: (typeof METAL_TOOLS)[number][];
  mcpServers: { name: string; optional: boolean }[];
  settingSources: ("user" | "project" | "local")[];
  canSpawn: string[];
  isolation: "shared" | "worktree" | "none";
  waitsForDesign: boolean;
  tiers: { mechanical?: { model: string; effort?: "low" | "medium" | "high" | "xhigh" | "max" }; hard?: { model: string; effort?: "low" | "medium" | "high" | "xhigh" | "max" } };
  integration: "none" | "feature";
  promptMode: "append" | "replace";
  prompt: string;
  source: RoleSource;
  file: string;
}

export function parseRole(text: string, file: string, source: RoleSource): Role {
  const m = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/);
  if (!m) throw new Error(`${file}: missing YAML frontmatter`);
  const raw = Bun.YAML.parse(m[1]!) as unknown;
  // wait_agent is gone: a file that still lists it (an old global or project role) loads without it.
  if (raw && typeof raw === "object" && Array.isArray((raw as Record<string, unknown>).metal_tools)) {
    const r = raw as Record<string, unknown[]>;
    r.metal_tools = r.metal_tools!.filter((t) => t !== "wait_agent");
  }
  const parsed = Frontmatter.safeParse(raw);
  if (!parsed.success) throw new Error(`${file}: ${z.prettifyError(parsed.error)}`);
  const f = parsed.data;
  // stop_agent, message_agent and agent_status go with spawn_agent: whoever can start an agent can also stop it, write to it and list it.
  // wait goes with report_result: whoever can finish with a result can also wait for something without spending tokens.
  const metalTools = [
    ...new Set([
      ...f.metal_tools,
      ...(f.metal_tools.includes("spawn_agent") ? (["stop_agent", "message_agent", "agent_status"] as const) : []),
      ...(f.metal_tools.includes("report_result") ? (["wait"] as const) : []),
    ]),
  ];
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
    icon: f.icon,
    description: f.description.trim(),
    model: f.model,
    effort: f.effort ?? null,
    account: f.account,
    tools: f.tools,
    allowedTools: f.allowed_tools,
    metalTools,
    writtenMetalTools: f.metal_tools,
    mcpServers: f.mcp_servers,
    settingSources: f.setting_sources,
    canSpawn: f.can_spawn,
    isolation: f.isolation,
    waitsForDesign: f.waits_for_design,
    tiers: f.tiers,
    integration: f.integration,
    promptMode: f.prompt_mode,
    prompt,
    source,
    file,
  };
}

export function builtinRolesDir(): string {
  return process.env.METAL_ROLES_DIR ?? resolve(import.meta.dir, "..", "..", "roles");
}

export type RoleLayers = Record<RoleSource, Map<string, Role>>;

/** A role file that could not be loaded: its absolute path and one message (without the path). */
export interface RoleFileError {
  file: string;
  error: string;
}

export interface RoleSet {
  /** The role of each name that is in effect: the highest layer that has a valid file. */
  roles: Map<string, Role>;
  errors: RoleFileError[];
  /** For each name in `roles`, every layer with a valid file for it, lowest first. */
  layers: Map<string, RoleSource[]>;
  /** The valid files of each layer, also those that another layer overrides. */
  byLayer: RoleLayers;
}

const LAYERS: readonly RoleSource[] = ["builtin", "global", "project"];

/** The message of an error from `parseRole` without its leading `<file>: `. */
export function withoutFile(message: string, file: string): string {
  return message.startsWith(`${file}: `) ? message.slice(file.length + 2) : message;
}

function readDir(dir: string, source: RoleSource, errors: RoleFileError[]): Map<string, Role> {
  const found = new Map<string, Role>();
  if (!existsSync(dir)) return found;
  let names: string[];
  try {
    names = readdirSync(dir).filter((f) => f.endsWith(".md")).sort();
  } catch (e) {
    errors.push({ file: dir, error: (e as Error).message });
    return found;
  }
  for (const f of names) {
    const file = join(dir, f);
    try {
      const role = parseRole(readFileSync(file, "utf8"), file, source);
      found.set(role.name, role); // two files of one name in a layer: the later wins
    } catch (e) {
      errors.push({ file, error: withoutFile((e as Error).message, file) });
    }
  }
  return found;
}

/**
 * Reads the three layers. A file that cannot be loaded is skipped and listed in `errors`; the role of
 * that name in a lower layer stays in effect. A role whose `can_spawn` names a role that does not
 * exist is an error of its file in the same way (this can repeat: skipping a role can leave another one dangling).
 */
export function loadRoleSet(projectDir: string | null, dirs?: { builtin?: string; global?: string }): RoleSet {
  const errors: RoleFileError[] = [];
  const byLayer: RoleLayers = {
    builtin: readDir(dirs?.builtin ?? builtinRolesDir(), "builtin", errors),
    global: readDir(dirs?.global ?? join(configRoot(), "roles"), "global", errors),
    project: projectDir ? readDir(join(projectDir, ".metal", "roles"), "project", errors) : new Map(),
  };
  const stacks = new Map<string, Role[]>();
  for (const source of LAYERS) {
    for (const role of byLayer[source].values()) {
      const stack = stacks.get(role.name) ?? [];
      stack.push(role);
      stacks.set(role.name, stack);
    }
  }
  const layers = new Map<string, RoleSource[]>([...stacks].map(([name, stack]) => [name, stack.map((r) => r.source)]));
  for (;;) {
    let dangling: { role: Role; target: string } | null = null;
    for (const stack of stacks.values()) {
      const role = stack.at(-1)!;
      const target = role.canSpawn.find((t) => !stacks.has(t));
      if (target !== undefined) {
        dangling = { role, target };
        break;
      }
    }
    if (!dangling) break;
    errors.push({ file: dangling.role.file, error: `can_spawn names an unknown role "${dangling.target}"` });
    const stack = stacks.get(dangling.role.name)!;
    stack.pop();
    if (!stack.length) stacks.delete(dangling.role.name);
  }
  const roles = new Map([...stacks].map(([name, stack]) => [name, stack.at(-1)!]));
  for (const name of [...layers.keys()]) if (!roles.has(name)) layers.delete(name);
  return { roles, errors, layers, byLayer };
}

/** Like `loadRoleSet`, but the first file that cannot be loaded is an error. */
export function loadRoles(projectDir: string | null, dirs?: { builtin?: string; global?: string }): Map<string, Role> {
  const set = loadRoleSet(projectDir, dirs);
  const first = set.errors[0];
  if (first) throw new Error(`${first.file}: ${first.error}`);
  return set.roles;
}

/** A role file as the app shows it: relative to the project for a project file, otherwise with the home folder written as `~`. */
export function displayPath(file: string, project: string | null): string {
  if (project) {
    const rel = relative(project, file);
    if (rel !== "" && !rel.startsWith("..") && !isAbsolute(rel)) return rel;
  }
  const home = homedir();
  const rel = relative(home, file);
  if (rel !== "" && !rel.startsWith("..") && !isAbsolute(rel)) return `~/${rel}`;
  return file;
}

// ---- writing ----------------------------------------------------------------

/** What the editor sends for `role.write`: every key of a role file except its name, and the prompt. */
export interface RoleInput {
  title: string;
  icon?: string;
  description: string;
  model: string;
  effort: string | null;
  account: string;
  tools: string[];
  allowedTools: string[];
  metalTools: string[];
  mcpServers: { name: string; optional: boolean }[];
  settingSources: string[];
  canSpawn: string[];
  isolation: string;
  waitsForDesign?: boolean;
  tiers?: { mechanical?: { model: string; effort?: string | null }; hard?: { model: string; effort?: string | null } };
  integration?: string;
  promptMode: string;
  prompt: string;
}

const YAML_WORDS = new Set(["true", "false", "null", "yes", "no", "on", "off", "y", "n", "~"]);

/** A YAML scalar: plain when that is safe (as the built-in files write them), otherwise double-quoted. */
export function scalar(s: string, flow: boolean): string {
  const plain =
    /^[A-Za-z]/.test(s) &&
    !YAML_WORDS.has(s.toLowerCase()) &&
    !/[\n\r\t"]/.test(s) &&
    !s.includes(": ") &&
    !s.includes(" #") &&
    !s.endsWith(":") &&
    s === s.trim() &&
    !(flow && !/^[A-Za-z][A-Za-z0-9_.-]*$/.test(s)); // in a list only names are bare, as in the built-in files
  return plain ? s : JSON.stringify(s);
}

export const flowList = (items: readonly string[]) => `[${items.map((i) => scalar(i, true)).join(", ")}]`;

/**
 * The text of a role file: frontmatter in the key order and the style of the built-in files (lists in flow
 * style; `effort`, `mcp_servers` and `prompt_mode` left out when they have no value or the default), then the prompt.
 */
export function roleFileText(name: string, r: RoleInput): string {
  const lines = ["---", `name: ${scalar(name, false)}`];
  if (r.title !== "") lines.push(`title: ${scalar(r.title, false)}`);
  if (r.icon) lines.push(`icon: ${scalar(r.icon, false)}`);
  if (r.description.trim() !== "") lines.push(`description: ${scalar(r.description.trim(), false)}`);
  lines.push(`model: ${scalar(r.model, false)}`);
  if (r.effort !== null) lines.push(`effort: ${scalar(r.effort, false)}`);
  lines.push(`account: ${scalar(r.account, false)}`);
  lines.push(`tools: ${flowList(r.tools)}`);
  lines.push(`allowed_tools: ${flowList(r.allowedTools)}`);
  if (r.mcpServers.length) lines.push(`mcp_servers: [${r.mcpServers.map((m) => `{name: ${scalar(m.name, true)}, optional: ${m.optional}}`).join(", ")}]`);
  lines.push(`metal_tools: ${flowList(r.metalTools)}`);
  lines.push(`setting_sources: ${flowList(r.settingSources)}`);
  lines.push(`can_spawn: ${flowList(r.canSpawn)}`);
  lines.push(`isolation: ${scalar(r.isolation, false)}`);
  if (r.waitsForDesign) lines.push("waits_for_design: true");
  if (r.tiers && (r.tiers.mechanical || r.tiers.hard)) {
    lines.push("tiers:");
    for (const t of ["mechanical", "hard"] as const) {
      const spec = r.tiers[t];
      if (spec) lines.push(`  ${t}: {model: ${scalar(spec.model, true)}${spec.effort ? `, effort: ${scalar(spec.effort, true)}` : ""}}`);
    }
  }
  if (r.integration && r.integration !== "none") lines.push(`integration: ${scalar(r.integration, false)}`);
  if (r.promptMode !== "append") lines.push(`prompt_mode: ${scalar(r.promptMode, false)}`);
  lines.push("---", r.prompt.trim(), "");
  return lines.join("\n");
}

function isInside(dir: string, file: string): boolean {
  const rel = relative(dir, file);
  return rel !== "" && !rel.startsWith("..") && !isAbsolute(rel);
}

function exists(path: string): boolean {
  try {
    lstatSync(path);
    return true;
  } catch {
    return false;
  }
}

/** Checks that `file` is inside `dir`, also through symlinks (the deepest existing part is resolved; a dangling link is refused). */
export function guardRoleFile(dir: string, file: string, what = "role"): string {
  const d = resolve(dir);
  const f = resolve(file);
  const outside = () => new Error(`the ${what} file would be outside the ${what}s folder`);
  if (!isInside(d, f)) throw outside();
  let probe = f;
  while (probe !== d && !exists(probe)) probe = dirname(probe);
  if (exists(probe) && existsSync(d)) {
    let real: string;
    try {
      real = realpathSync(probe);
    } catch {
      throw outside(); // a link that leads nowhere
    }
    const realDir = realpathSync(d);
    if (real !== realDir && !isInside(realDir, real)) throw outside();
  }
  return f;
}

export function checkRoleName(name: string): string {
  if (typeof name !== "string" || !ROLE_NAME.test(name)) throw new Error(`"${name}" is not a role name: use lowercase letters, digits and dashes, starting with a letter`);
  return name;
}

/** The file `<name>.md` of a roles folder. */
export function roleFileIn(dir: string, name: string): string {
  return guardRoleFile(dir, join(dir, `${checkRoleName(name)}.md`));
}

/** The version of a role file as the app sees it (the same string as a note's `updatedAt`). */
export function roleVersion(file: string): string {
  return noteUpdatedAt(statSync(file).mtimeMs);
}

/** Writes the file; its version always differs from the one before the write. */
export function writeRoleFile(file: string, text: string): void {
  let before: number | null = null;
  try {
    before = Math.floor(statSync(file).mtimeMs);
  } catch {
    // a new file
  }
  writeFileSync(file, text);
  if (before !== null && Math.floor(statSync(file).mtimeMs) <= before) {
    const bumped = new Date(before + 1);
    utimesSync(file, bumped, bumped);
  }
}
