// The MCP server registry and the pure decisions around it.
// Layers, later wins by server name: built-in (repo registry/mcp.toml), global (<configRoot>/registry/mcp.toml),
// project (<project>/.metal/mcp.toml).
// Secrets are never in these files; they come from the Keychain (secrets.ts) per account.
import type { McpServerConfig } from "@anthropic-ai/claude-agent-sdk";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { z } from "zod";
import { configRoot, isBillingVariable } from "./env";
import type { McpConnState } from "./protocol";
import { secretAccount, type SecretStore } from "./secrets";

export type RegistrySource = "builtin" | "global" | "project";

export type McpAuth = "none" | "browser" | "token" | "secret";

export interface RegistryServer {
  name: string;
  source: RegistrySource;
  kind: "http" | "sse" | "stdio";
  url: string | null;
  command: string | null;
  args: string[];
  /** Plain environment values (stdio). */
  env: Record<string, string>;
  /** Environment names whose values come from the Keychain (stdio). */
  secretEnv: string[];
  /** The wire value: stdio with `secret_env` is "secret". */
  auth: McpAuth;
  /** Header and prefix for `auth = "token"`. */
  header: string;
  headerPrefix: string;
  file: string;
}

const Entry = z
  .object({
    type: z.enum(["http", "sse", "stdio"]),
    url: z.string().min(1).optional(),
    auth: z.enum(["none", "browser", "token"]).optional(),
    header: z.string().optional(),
    header_prefix: z.string().optional(),
    command: z.string().min(1).optional(),
    args: z.array(z.string()).optional(),
    env: z.record(z.string(), z.string()).optional(),
    secret_env: z.array(z.string()).optional(),
  })
  .strict();

const RegistryFile = z.object({ servers: z.record(z.string(), Entry).default({}) }).strict();

export const RESERVED_SERVER = "metal";
const NAME = /^[A-Za-z][A-Za-z0-9-]*$/;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const HEADER_NAME = /^[A-Za-z0-9-]+$/;

function checkEnvName(file: string, where: string, name: string) {
  if (!ENV_NAME.test(name)) throw new Error(`${file}: ${where}: "${name}" is not a valid environment variable name`);
  if (isBillingVariable(name) || name === "CLAUDE_CONFIG_DIR") {
    throw new Error(`${file}: ${where}: ${name} may not be set for an MCP server (it could move a session off the subscription login)`);
  }
}

/** Parses one registry file. Unknown keys and inconsistent entries are errors that name the file. */
export function parseRegistry(text: string, file: string, source: RegistrySource): RegistryServer[] {
  let raw: unknown;
  try {
    raw = Bun.TOML.parse(text);
  } catch (e) {
    throw new Error(`${file}: ${(e as Error).message}`);
  }
  const parsed = RegistryFile.safeParse(raw);
  if (!parsed.success) throw new Error(`${file}: ${z.prettifyError(parsed.error)}`);
  const out: RegistryServer[] = [];
  for (const [name, e] of Object.entries(parsed.data.servers)) {
    const where = `servers.${name}`;
    const fail = (msg: string): never => {
      throw new Error(`${file}: ${where}: ${msg}`);
    };
    if (name === RESERVED_SERVER) fail(`the name "${RESERVED_SERVER}" is reserved for Metal's own tools`);
    if (!NAME.test(name)) fail("the name must be letters, digits and hyphens, starting with a letter");
    const forbid = (keys: (keyof typeof e)[], why: string) => {
      for (const k of keys) if (e[k] !== undefined) fail(`"${k}" ${why}`);
    };
    if (e.type === "stdio") {
      forbid(["url", "auth", "header", "header_prefix"], "is not allowed for a stdio server");
      if (!e.command) fail('a stdio server needs "command"');
      const env = e.env ?? {};
      const secretEnv = e.secret_env ?? [];
      for (const k of Object.keys(env)) checkEnvName(file, `${where}.env`, k);
      for (const k of secretEnv) checkEnvName(file, `${where}.secret_env`, k);
      for (const k of secretEnv) if (k in env) fail(`${k} is in both "env" and "secret_env"`);
      if (new Set(secretEnv).size !== secretEnv.length) fail('"secret_env" lists a name twice');
      out.push({
        name,
        source,
        kind: "stdio",
        url: null,
        command: e.command!,
        args: e.args ?? [],
        env,
        secretEnv,
        auth: secretEnv.length ? "secret" : "none",
        header: "",
        headerPrefix: "",
        file,
      });
      continue;
    }
    forbid(["command", "args", "env", "secret_env"], "is only for a stdio server");
    if (!e.url) fail(`a ${e.type} server needs "url"`);
    try {
      const u = new URL(e.url!);
      if (u.protocol !== "http:" && u.protocol !== "https:") throw new Error("not http");
    } catch {
      fail('"url" must be an http or https address');
    }
    const auth = e.auth ?? "none";
    if (auth !== "token") forbid(["header", "header_prefix"], 'is only for auth = "token"');
    const header = e.header ?? "Authorization";
    if (!HEADER_NAME.test(header)) fail(`"${header}" is not a valid header name`);
    out.push({
      name,
      source,
      kind: e.type,
      url: e.url!,
      command: null,
      args: [],
      env: {},
      secretEnv: [],
      auth,
      header: auth === "token" ? header : "",
      headerPrefix: auth === "token" ? (e.header_prefix ?? "Bearer ") : "",
      file,
    });
  }
  return out;
}

/** The registry that ships with Metal: registry/mcp.toml at the repo root. */
export function builtinRegistryFile(): string {
  return process.env.METAL_REGISTRY_FILE ?? resolve(import.meta.dir, "..", "..", "registry", "mcp.toml");
}

export function globalRegistryFile(root = configRoot()): string {
  return join(root, "registry", "mcp.toml");
}

export function projectRegistryFile(projectDir: string): string {
  return join(projectDir, ".metal", "mcp.toml");
}

function readRegistryFile(file: string, source: RegistrySource): RegistryServer[] {
  return existsSync(file) ? parseRegistry(readFileSync(file, "utf8"), file, source) : [];
}

/** The three layers, a later one replacing a server of the same name. Missing files are an empty layer. */
export function loadRegistry(projectDir: string | null, root = configRoot(), builtinFile = builtinRegistryFile()): RegistryServer[] {
  const byName = new Map<string, RegistryServer>();
  for (const s of readRegistryFile(builtinFile, "builtin")) byName.set(s.name, s);
  for (const s of readRegistryFile(globalRegistryFile(root), "global")) byName.set(s.name, s);
  if (projectDir) for (const s of readRegistryFile(projectRegistryFile(projectDir), "project")) byName.set(s.name, s);
  return [...byName.values()];
}

/** Names of the Keychain entries the server needs per account: the header name, or environment names. */
export function secretKeys(s: RegistryServer): string[] {
  if (s.auth === "token") return [s.header];
  if (s.auth === "secret") return [...s.secretEnv];
  return [];
}

export function serverAddress(s: RegistryServer): string {
  return s.kind === "stdio" ? [s.command!, ...s.args].join(" ") : s.url!;
}

/** The server's secrets for one account: found values, and the keys that have none. */
export async function readSecrets(store: SecretStore, account: string, s: RegistryServer): Promise<{ values: Record<string, string>; missing: string[] }> {
  const values: Record<string, string> = {};
  const missing: string[] = [];
  for (const key of secretKeys(s)) {
    const v = await store.get(secretAccount(account, s.name, key));
    if (v === null || v === "") missing.push(key);
    else values[key] = v;
  }
  return { values, missing };
}

/** The SDK's definition of a server, with the secrets filled in. `secrets` is keyed like `secretKeys`. */
export function buildSdkServer(s: RegistryServer, secrets: Record<string, string>): McpServerConfig {
  if (s.kind === "stdio") {
    const env: Record<string, string> = { ...s.env };
    for (const k of s.secretEnv) env[k] = secrets[k]!;
    return { type: "stdio", command: s.command!, args: [...s.args], env };
  }
  const base = { type: s.kind, url: s.url! } as const;
  if (s.auth === "token") return { ...base, headers: { [s.header]: s.headerPrefix + secrets[s.header]! } };
  return { ...base };
}

/** Replaces every secret value in a text, so an error line that echoes one cannot leak it. */
export function redactSecrets(text: string, values: Iterable<string>): string {
  let out = text;
  for (const v of values) if (v.length >= 3) out = out.split(v).join("***");
  return out;
}

// ---- spawn pre-flight ----------------------------------------------------------

/** The part of a connection the pre-flight looks at. */
export interface ConnView {
  state: McpConnState;
  detail: string | null;
  missingSecrets: string[];
  /** Epoch milliseconds of the last check; null before the first. */
  checkedAtMs: number | null;
}

export const PREFLIGHT_MAX_AGE_MS = 5 * 60_000;

export interface PreflightPlan {
  /** Servers whose state must be refreshed first: stale, never checked, or not connected. */
  toCheck: string[];
  /** Required servers that are not in the registry; they count as not connected. */
  unknown: string[];
}

/**
 * Which servers need a fresh check before the decision. A required server that is connected and
 * younger than five minutes needs none. An optional server is checked only when it never was.
 */
export function planPreflight(
  servers: readonly { name: string; optional: boolean }[],
  registered: ReadonlySet<string>,
  view: (server: string) => ConnView | undefined,
  nowMs: number,
): PreflightPlan {
  const toCheck: string[] = [];
  const unknown: string[] = [];
  for (const s of servers) {
    if (!registered.has(s.name)) {
      if (!s.optional) unknown.push(s.name);
      continue;
    }
    const v = view(s.name);
    if (s.optional) {
      if (!v || v.state === "unknown") toCheck.push(s.name);
      continue;
    }
    const fresh = v?.state === "connected" && v.checkedAtMs !== null && nowMs - v.checkedAtMs < PREFLIGHT_MAX_AGE_MS;
    if (!fresh) toCheck.push(s.name);
  }
  return { toCheck, unknown };
}

export interface Missing {
  server: string;
  reason: string;
}

/** One plain sentence for the inbox card. */
export function holdReason(agentName: string, server: string, account: string, registered: boolean, v: ConnView | undefined): string {
  const who = `${agentName} needs ${server}`;
  if (!registered) return `${who}, which is not in the MCP registry.`;
  switch (v?.state) {
    case "needs_login":
      return `${who}, which has no sign-in for the ${account} account.`;
    case "connecting":
      return `${who}, whose sign-in for the ${account} account is not finished.`;
    case "not_set_up":
      return `${who}, which still lacks ${v.missingSecrets.join(", ")} for the ${account} account.`;
    case "failing":
      return `${who}, which is not answering for the ${account} account${v.detail ? ` (${v.detail.replace(/\s+/g, " ").slice(0, 100)})` : ""}.`;
    default:
      return `${who}, which is not connected for the ${account} account.`;
  }
}

/** Required servers that are not connected, with the sentence for each. */
export function missingRequired(
  agentName: string,
  account: string,
  servers: readonly { name: string; optional: boolean }[],
  registered: ReadonlySet<string>,
  view: (server: string) => ConnView | undefined,
): Missing[] {
  const out: Missing[] = [];
  for (const s of servers) {
    if (s.optional) continue;
    const v = registered.has(s.name) ? view(s.name) : undefined;
    if (registered.has(s.name) && v?.state === "connected") continue;
    out.push({ server: s.name, reason: holdReason(agentName, s.name, account, registered.has(s.name), v) });
  }
  return out;
}

export const unavailableNote = (server: string) => `Note: the MCP server "${server}" is not available in this session.`;
