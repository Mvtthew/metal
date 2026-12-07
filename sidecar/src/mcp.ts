// The MCP server registry and the pure decisions around it.
// Layers, later wins by server name: built-in (repo registry/mcp.toml), global (<configRoot>/registry/mcp.toml),
// project (<project>/.metal/mcp.toml).
// Secrets are never in these files; they come from the Keychain (secrets.ts) per account.
import type { McpServerConfig } from "@anthropic-ai/claude-agent-sdk";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { z } from "zod";
import { configRoot, isBillingVariable } from "./env";
import type { McpConnState, McpServerInput } from "./protocol";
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
  /** The file this definition came from (the effective layer). */
  file: string;
  /** Every layer that defines the name, lowest first; `source` is the last. A parsed file alone gives just its own layer. */
  layers: RegistrySource[];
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
        layers: [source],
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
      layers: [source],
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

/** The servers of one file alone (a missing file is empty). Throws like `parseRegistry`, naming the file. */
export function readRegistryFile(file: string, source: RegistrySource): RegistryServer[] {
  return existsSync(file) ? parseRegistry(readFileSync(file, "utf8"), file, source) : [];
}

/** The three layers, a later one replacing a server of the same name. Missing files are an empty layer. */
export function loadRegistry(projectDir: string | null, root = configRoot(), builtinFile = builtinRegistryFile()): RegistryServer[] {
  const byName = new Map<string, RegistryServer>();
  const add = (list: RegistryServer[]) => {
    for (const s of list) byName.set(s.name, { ...s, layers: [...(byName.get(s.name)?.layers ?? []), s.source] });
  };
  add(readRegistryFile(builtinFile, "builtin"));
  add(readRegistryFile(globalRegistryFile(root), "global"));
  if (projectDir) add(readRegistryFile(projectRegistryFile(projectDir), "project"));
  return [...byName.values()];
}

// ---- writing ----------------------------------------------------------------------

/** Throws for a name the registry would not accept (the rule of `parseRegistry`). */
export function checkServerName(name: string): string {
  if (typeof name !== "string" || !NAME.test(name)) throw new Error(`"${name}" is not a valid server name: use letters, digits and hyphens, starting with a letter`);
  if (name === RESERVED_SERVER) throw new Error(`the name "${RESERVED_SERVER}" is reserved for Metal's own tools`);
  return name;
}

/** A TOML basic string; control characters are escaped, so any text round-trips. */
function tomlString(v: string): string {
  let out = '"';
  for (const ch of v) {
    const c = ch.codePointAt(0)!;
    if (ch === '"') out += '\\"';
    else if (ch === "\\") out += "\\\\";
    else if (ch === "\n") out += "\\n";
    else if (ch === "\t") out += "\\t";
    else if (ch === "\r") out += "\\r";
    else if (c < 0x20 || c === 0x7f) out += `\\u${c.toString(16).padStart(4, "0")}`;
    else out += ch;
  }
  return out + '"';
}

const tomlList = (l: readonly string[]) => `[${l.map(tomlString).join(", ")}]`;

/**
 * A whole registry file: one `[servers.<name>]` table per server, keys in the order type, url, auth, header, header_prefix,
 * command, args, env, secret_env. Defaults (auth "none", header "Authorization", prefix "Bearer ", empty lists) are left out.
 * Comments and formatting of a hand-written file are not kept.
 */
export function registryToml(servers: readonly RegistryServer[]): string {
  const blocks = servers.map((s) => {
    const lines = [`[servers.${s.name}]`, `type = ${tomlString(s.kind)}`];
    if (s.kind === "stdio") {
      lines.push(`command = ${tomlString(s.command ?? "")}`);
      if (s.args.length) lines.push(`args = ${tomlList(s.args)}`);
      const env = Object.entries(s.env);
      if (env.length) lines.push(`env = { ${env.map(([k, v]) => `${k} = ${tomlString(v)}`).join(", ")} }`);
      if (s.secretEnv.length) lines.push(`secret_env = ${tomlList(s.secretEnv)}`);
    } else {
      lines.splice(2, 0, `url = ${tomlString(s.url ?? "")}`);
      if (s.auth !== "none") lines.push(`auth = ${tomlString(s.auth)}`);
      if (s.auth === "token") {
        if (s.header !== "Authorization") lines.push(`header = ${tomlString(s.header)}`);
        if (s.headerPrefix !== "Bearer ") lines.push(`header_prefix = ${tomlString(s.headerPrefix)}`);
      }
    }
    return lines.join("\n");
  });
  return blocks.length ? blocks.join("\n\n") + "\n" : "";
}

/** What is missing from an editor's input before the registry's own checks, in one sentence; null when nothing is. */
export function inputProblem(input: McpServerInput): string | null {
  if (input.type === "stdio") return input.command?.trim() ? null : 'a stdio server needs "command"';
  return input.url?.trim() ? null : `a ${input.type} server needs "url"`;
}

/** The registry entry for an editor's input; whether it is valid is for `parseRegistry` to say. */
export function inputToServer(name: string, input: McpServerInput, source: RegistrySource, file: string): RegistryServer {
  if (input.type === "stdio") {
    return {
      name,
      source,
      kind: "stdio",
      url: null,
      command: input.command ?? "",
      args: [...input.args],
      env: { ...input.env },
      secretEnv: [...input.secretEnv],
      auth: input.secretEnv.length ? "secret" : "none",
      header: "",
      headerPrefix: "",
      file,
      layers: [source],
    };
  }
  const token = input.auth === "token";
  return {
    name,
    source,
    kind: input.type,
    url: input.url ?? "",
    command: null,
    args: [],
    env: {},
    secretEnv: [],
    auth: input.auth,
    header: token ? (input.header ?? "Authorization") : "",
    headerPrefix: token ? (input.headerPrefix ?? "Bearer ") : "",
    file,
    layers: [source],
  };
}

/** The editor's view of an entry. */
export function serverToInput(s: RegistryServer): McpServerInput {
  if (s.kind === "stdio") {
    return { type: "stdio", url: null, auth: "none", header: null, headerPrefix: null, command: s.command, args: [...s.args], env: { ...s.env }, secretEnv: [...s.secretEnv] };
  }
  const token = s.auth === "token";
  return {
    type: s.kind,
    url: s.url,
    auth: s.auth === "secret" ? "none" : s.auth,
    header: token ? s.header : null,
    headerPrefix: token ? s.headerPrefix : null,
    command: null,
    args: [],
    env: {},
    secretEnv: [],
  };
}

// ---- import from a Claude profile ---------------------------------------------------

/** The file with a profile's user-scope `mcpServers`: `<configDir>/.claude.json`, or `~/.claude.json` for the default `~/.claude`. */
export function profileFile(configDir: string, home = homedir()): string {
  return resolve(configDir) === join(home, ".claude") ? join(home, ".claude.json") : join(configDir, ".claude.json");
}

/** The top-level `mcpServers` object of a profile's file; empty for a missing, unreadable or odd file. Per-project entries are ignored. */
export function readProfileServers(file: string): Record<string, unknown> {
  try {
    const raw: unknown = JSON.parse(readFileSync(file, "utf8"));
    const servers = (raw as { mcpServers?: unknown } | null)?.mcpServers;
    return servers && typeof servers === "object" && !Array.isArray(servers) ? (servers as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

export interface ProfileImport {
  name: string;
  kind: string;
  address: string;
  /** Names only. */
  secretKeys: string[];
  /** The registry entry to write; null when there is a problem. */
  input: McpServerInput | null;
  /** Secret values by key. Never put in a file, a log line, an event or an error. */
  secrets: Record<string, string>;
  problem: string | null;
}

const isRecord = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

/** Maps one `mcpServers` entry of a profile to a registry entry, or says why that is not possible. */
export function profileImport(name: string, raw: unknown): ProfileImport {
  const out: ProfileImport = { name, kind: "unknown", address: "", secretKeys: [], input: null, secrets: {}, problem: null };
  const fail = (problem: string): ProfileImport => ({ ...out, input: null, secrets: {}, problem });
  // The kind and the address come first, so an entry that is refused later (its name, say) still shows what it is. Never an env or header value.
  if (isRecord(raw)) {
    if (raw.type === undefined || raw.type === "stdio") {
      out.kind = "stdio";
      if (typeof raw.command === "string" && raw.command !== "") {
        const args = Array.isArray(raw.args) ? raw.args.filter((a): a is string => typeof a === "string") : [];
        out.address = [raw.command, ...args].join(" ");
      }
    } else if (raw.type === "http" || raw.type === "sse") {
      out.kind = raw.type;
      if (typeof raw.url === "string") out.address = raw.url;
    }
  }
  try {
    checkServerName(name);
  } catch (e) {
    return fail(/reserved/.test((e as Error).message) ? (e as Error).message : `"${name}" is not a valid server name`);
  }
  if (!isRecord(raw)) return fail("is not a valid entry");
  const type = raw.type;
  if (type !== undefined && type !== "stdio" && type !== "http" && type !== "sse") return fail(`has the type "${String(type).slice(0, 40)}", which Metal does not support`);
  const storable = (key: string, value: unknown) => {
    if (typeof value !== "string" || !/^[\x20-\x7e]+$/.test(value)) return `the value of ${key} cannot be stored in the Keychain (it must be one line of printable ASCII characters)`;
    return null;
  };
  if (type === undefined || type === "stdio") {
    out.kind = "stdio";
    if (typeof raw.command !== "string" || raw.command === "") return fail('has no "command"');
    const args = raw.args ?? [];
    if (!Array.isArray(args) || args.some((a) => typeof a !== "string")) return fail('"args" is not a list of text');
    const env = raw.env ?? {};
    if (!isRecord(env)) return fail('"env" is not a table of text');
    for (const [k, v] of Object.entries(env)) {
      const bad = storable(k, v);
      if (bad) return fail(bad);
      out.secrets[k] = v as string;
    }
    out.address = [raw.command, ...(args as string[])].join(" ");
    out.secretKeys = Object.keys(env);
    out.input = { type: "stdio", url: null, auth: "none", header: null, headerPrefix: null, command: raw.command, args: [...(args as string[])], env: {}, secretEnv: [...out.secretKeys] };
  } else {
    out.kind = type;
    if (typeof raw.url !== "string" || raw.url === "") return fail('has no "url"');
    out.address = raw.url;
    const headers = raw.headers ?? {};
    if (!isRecord(headers)) return fail('"headers" is not a table of text');
    const names = Object.keys(headers);
    const authName = names.find((n) => n.toLowerCase() === "authorization");
    const others = names.filter((n) => n !== authName);
    if (others.length) return fail(`has headers Metal cannot store: ${others.join(", ")}`);
    if (authName === undefined) {
      out.input = { type, url: raw.url, auth: "browser", header: null, headerPrefix: null, command: null, args: [], env: {}, secretEnv: [] };
    } else {
      const value = headers[authName];
      const bearer = typeof value === "string" && value.startsWith("Bearer ");
      const secret = bearer ? (value as string).slice("Bearer ".length) : value;
      const bad = storable("Authorization", secret);
      if (bad) return fail(bad);
      out.secrets.Authorization = secret as string;
      out.secretKeys = ["Authorization"];
      out.input = { type, url: raw.url, auth: "token", header: "Authorization", headerPrefix: bearer ? "Bearer " : "", command: null, args: [], env: {}, secretEnv: [] };
    }
  }
  // Whatever the registry would refuse is a problem too.
  try {
    parseRegistry(registryToml([inputToServer(name, out.input!, "global", "x")]), "x", "global");
  } catch (e) {
    return fail(((e as Error).message.replace(/^x: /, "").replace(/^servers\.[^:]*: /, "")).slice(0, 200));
  }
  return out;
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
