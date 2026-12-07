// MCP server states per account: checks, browser sign-in, secrets. Owned by the orchestrator.
// The SDK is reached only through `McpSessions`, so tests can fake it.
import { query, type McpServerConfig } from "@anthropic-ai/claude-agent-sdk";
import { mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { InputQueue } from "./agent";
import { buildEnv, type Account } from "./env";
import {
  buildSdkServer,
  loadRegistry,
  planPreflight,
  readSecrets,
  redactSecrets,
  secretKeys,
  serverAddress,
  type ConnView,
  type PreflightPlan,
  type RegistryServer,
} from "./mcp";
import { localTime, type McpConnection, type McpConnState, type McpServer } from "./protocol";
import type { Role } from "./roles";
import { checkSecretValue, secretAccount, type SecretStore } from "./secrets";

export interface McpStatusEntry {
  name: string;
  status: "connected" | "failed" | "needs-auth" | "pending" | "disabled";
  error?: string;
  tools: string[];
}

/** One short SDK session that holds some MCP servers and sends no prompt. */
export interface McpProbe {
  status(): Promise<McpStatusEntry[]>;
  /** The sign-in address, or null when the server gave none. */
  authenticate(name: string): Promise<{ authUrl: string | null }>;
  clearAuth(name: string): Promise<void>;
  close(): void;
}

export interface McpSessions {
  open(account: Account, servers: Record<string, McpServerConfig>): Promise<McpProbe>;
}

/** The real thing: a `query()` with `strictMcpConfig`, no settings and no prompt. */
export class SdkMcpSessions implements McpSessions {
  async open(account: Account, servers: Record<string, McpServerConfig>): Promise<McpProbe> {
    const cwd = join(tmpdir(), "metal-probe");
    mkdirSync(cwd, { recursive: true });
    const input = new InputQueue();
    const q: any = query({
      prompt: input,
      options: {
        cwd,
        env: buildEnv(account.configDir),
        settingSources: [],
        strictMcpConfig: true,
        persistSession: false,
        tools: [],
        mcpServers: servers,
      },
    });
    (async () => {
      for await (const _ of q) {
        // no prompt is sent, so nothing arrives; draining keeps the session healthy
      }
    })().catch(() => {});
    const close = () => {
      input.close();
      try {
        q.close();
      } catch {
        // already closed
      }
    };
    try {
      await q.initializationResult();
    } catch (e) {
      close();
      throw e;
    }
    return {
      async status() {
        const list: any[] = await q.mcpServerStatus();
        return list.map((s) => ({
          name: String(s.name),
          status: s.status,
          error: typeof s.error === "string" ? s.error : undefined,
          tools: Array.isArray(s.tools) ? s.tools.map((t: any) => String(t.name)) : [],
        }));
      },
      async authenticate(name) {
        // Untyped in the SDK; see PLAN.md, "MCP servers".
        const r = await q.mcpAuthenticate(name);
        return { authUrl: typeof r?.authUrl === "string" ? r.authUrl : null };
      },
      async clearAuth(name) {
        await q.mcpClearAuth(name);
      },
      close,
    };
  }
}

export interface McpTiming {
  /** How often a check polls the status. */
  pollMs: number;
  /** A check gives up on servers still pending after this long. */
  checkTimeoutMs: number;
  /** How often a sign-in in progress polls. */
  connectPollMs: number;
  /** A sign-in that is not finished by then goes back to needs_login. */
  connectTimeoutMs: number;
}

export const DEFAULT_TIMING: McpTiming = { pollMs: 500, checkTimeoutMs: 20_000, connectPollMs: 1000, connectTimeoutMs: 5 * 60_000 };

export interface McpManagerDeps {
  accounts(): Account[];
  roles(): Iterable<Role>;
  project(): string | null;
  secrets: SecretStore;
  sessions: McpSessions;
  /** A state or the registry changed; the whole list should be sent. */
  onChange(): void;
  /** A browser sign-in finished: running sessions may reconnect. */
  onSignedIn(server: string, account: string): void;
  log(level: "info" | "warn" | "error", message: string): void;
  timing?: Partial<McpTiming>;
  now?: () => number;
  sleep?: (ms: number) => Promise<void>;
}

interface Conn {
  state: McpConnState;
  detail: string | null;
  checkedAt: string | null;
  checkedAtMs: number | null;
  missingSecrets: string[];
}

interface Connect {
  authUrl: Promise<string>;
  cancelled: boolean;
  probe: McpProbe | null;
}

const keyOf = (server: string, account: string) => `${server}\u0000${account}`;
const message = (e: unknown) => ((e as Error)?.message ?? String(e)).replace(/\s+/g, " ").slice(0, 300);

export class McpManager {
  private registry: RegistryServer[] = [];
  private fingerprints = new Map<string, string>();
  private conns = new Map<string, Conn>();
  private tools = new Map<string, string[]>();
  private inflight = new Map<string, Promise<void>>();
  private connects = new Map<string, Connect>();
  private background = new Set<Promise<unknown>>();
  private closed = false;
  private timing: McpTiming;
  private now: () => number;
  private sleep: (ms: number) => Promise<void>;

  constructor(private deps: McpManagerDeps) {
    this.timing = { ...DEFAULT_TIMING, ...deps.timing };
    this.now = deps.now ?? Date.now;
    this.sleep = deps.sleep ?? ((ms) => new Promise((r) => setTimeout(r, ms)));
  }

  // ---- registry ----------------------------------------------------------------

  /** Re-reads both registry files. A server whose definition changed is forgotten (unknown again). Throws on a bad file and keeps the old registry. */
  reload() {
    this.registry = loadRegistry(this.deps.project());
    const next = new Map<string, string>();
    for (const s of this.registry) {
      const { file: _file, source: _source, layers: _layers, ...definition } = s;
      const fp = JSON.stringify(definition);
      next.set(s.name, fp);
      if (this.fingerprints.has(s.name) && this.fingerprints.get(s.name) !== fp) this.forget(s.name);
    }
    for (const name of this.fingerprints.keys()) if (!next.has(name)) this.forget(name);
    this.fingerprints = next;
    this.deps.onChange();
  }

  private forget(server: string) {
    for (const key of [...this.conns.keys()]) if (key.startsWith(server + "\u0000")) this.conns.delete(key);
    this.tools.delete(server);
  }

  registered(): Set<string> {
    return new Set(this.registry.map((s) => s.name));
  }

  server(name: string): RegistryServer | undefined {
    return this.registry.find((s) => s.name === name);
  }

  private need(name: string): RegistryServer {
    const s = this.server(name);
    if (!s) throw new Error(`unknown MCP server "${name}". Registered: ${this.registry.map((r) => r.name).join(", ") || "none"}.`);
    return s;
  }

  private needAccount(name: string): Account {
    const a = this.deps.accounts().find((x) => x.name === name);
    if (!a) throw new Error(`unknown account "${name}"`);
    return a;
  }

  /** Throws for a name that is not a registered server or a known account. Null means all. */
  validate(server: string | null, account: string | null) {
    if (server !== null) this.need(server);
    if (account !== null) this.needAccount(account);
  }

  // ---- state ---------------------------------------------------------------------

  private conn(server: string, account: string): Conn {
    return this.conns.get(keyOf(server, account)) ?? { state: "unknown", detail: null, checkedAt: null, checkedAtMs: null, missingSecrets: [] };
  }

  view(server: string, account: string): ConnView | undefined {
    const c = this.conns.get(keyOf(server, account));
    return c && { state: c.state, detail: c.detail, missingSecrets: c.missingSecrets, checkedAtMs: c.checkedAtMs };
  }

  /** Applies several changes and tells the orchestrator once. */
  private update(changes: { server: string; account: string; state: McpConnState; detail?: string | null; missing?: string[]; checked?: boolean }[]) {
    for (const c of changes) {
      const old = this.conn(c.server, c.account);
      const stamp = c.checked ? { checkedAt: localTime(new Date(this.now())), checkedAtMs: this.now() } : { checkedAt: old.checkedAt, checkedAtMs: old.checkedAtMs };
      this.conns.set(keyOf(c.server, c.account), {
        state: c.state,
        detail: c.detail ?? null,
        missingSecrets: c.missing ?? [],
        ...stamp,
      });
    }
    this.deps.onChange();
  }

  /** The whole registry with its current states, as sent in `mcp.updated`. */
  list(): McpServer[] {
    const accounts = this.deps.accounts();
    const roles = [...this.deps.roles()];
    return this.registry.map((s): McpServer => {
      const usedBy = roles.flatMap((r) => {
        const use = r.mcpServers.find((m) => m.name === s.name);
        return use ? [{ role: r.name, title: r.title, optional: use.optional }] : [];
      });
      const connections = accounts.map((a): McpConnection => {
        const c = this.conn(s.name, a.name);
        return { account: a.name, state: c.state, detail: c.detail, checkedAt: c.checkedAt, missingSecrets: [...c.missingSecrets] };
      });
      return {
        name: s.name,
        source: s.source,
        kind: s.kind,
        address: serverAddress(s),
        auth: s.auth,
        secretKeys: secretKeys(s),
        tools: [...(this.tools.get(s.name) ?? [])],
        usedBy,
        connections,
        layers: [...s.layers],
        path: s.file,
      };
    });
  }

  /** Waits for every background check and sign-in poll that is running. For tests. */
  async settled() {
    while (this.background.size) await Promise.allSettled([...this.background]);
  }

  private track<T>(p: Promise<T>): Promise<T> {
    this.background.add(p);
    const done = () => this.background.delete(p);
    p.then(done, done);
    return p;
  }

  shutdown() {
    this.closed = true;
    for (const c of this.connects.values()) {
      c.cancelled = true;
      c.probe?.close();
    }
    this.connects.clear();
  }

  // ---- checks --------------------------------------------------------------------

  /** Checks servers (null: all) for one account (null: all). Resolves when the results are in. */
  async check(account: string | null, servers: string[] | null): Promise<void> {
    const accounts = account === null ? this.deps.accounts() : [this.needAccount(account)];
    const picked = servers === null ? this.registry : servers.map((n) => this.need(n));
    await Promise.all(accounts.map((a) => this.checkAccount(a, picked)));
  }

  private async checkAccount(account: Account, servers: RegistryServer[]) {
    const waits: Promise<void>[] = [];
    const mine: RegistryServer[] = [];
    for (const s of servers) {
      const key = keyOf(s.name, account.name);
      const running = this.inflight.get(key);
      if (running) waits.push(running);
      else if (!this.connects.has(key)) mine.push(s); // a sign-in in progress is not disturbed
    }
    if (mine.length) {
      this.update(mine.map((s) => ({ server: s.name, account: account.name, state: "checking" as const })));
      const run = this.track(this.runCheck(account, mine));
      for (const s of mine) this.inflight.set(keyOf(s.name, account.name), run);
      run.finally(() => {
        for (const s of mine) this.inflight.delete(keyOf(s.name, account.name));
      });
      waits.push(run);
    }
    await Promise.all(waits);
  }

  private async runCheck(account: Account, servers: RegistryServer[]): Promise<void> {
    const secretValues = new Set<string>();
    const configs: Record<string, McpServerConfig> = {};
    const early: Parameters<McpManager["update"]>[0] = [];
    for (const s of servers) {
      try {
        const { values, missing } = await readSecrets(this.deps.secrets, account.name, s);
        for (const v of Object.values(values)) secretValues.add(v);
        if (missing.length) early.push({ server: s.name, account: account.name, state: "not_set_up", missing, checked: true });
        else configs[s.name] = buildSdkServer(s, values);
      } catch (e) {
        early.push({ server: s.name, account: account.name, state: "failing", detail: `Keychain: ${redactSecrets(message(e), secretValues)}`, checked: true });
      }
    }
    if (early.length) this.update(early);
    const names = Object.keys(configs);
    if (!names.length) return;
    const fail = (why: string) => this.update(names.map((n) => ({ server: n, account: account.name, state: "failing" as const, detail: why, checked: true })));
    let probe: McpProbe;
    try {
      probe = await this.deps.sessions.open(account, configs);
    } catch (e) {
      fail(`Could not open a session: ${redactSecrets(message(e), secretValues)}`);
      return;
    }
    try {
      const entries = await this.settle(probe, names);
      this.update(
        names.map((n) => {
          const e = entries.get(n);
          const base = { server: n, account: account.name, checked: true };
          if (!e || e.status === "pending") return { ...base, state: "failing" as const, detail: `No answer within ${Math.round(this.timing.checkTimeoutMs / 1000)} s.` };
          const s = this.server(n)!;
          switch (e.status) {
            case "connected":
              this.tools.set(n, e.tools);
              return { ...base, state: "connected" as const };
            case "needs-auth":
              if (s.auth === "browser") return { ...base, state: "needs_login" as const, detail: "No sign-in stored for this account." };
              if (s.auth === "token") return { ...base, state: "failing" as const, detail: "The server did not accept the token." };
              return { ...base, state: "failing" as const, detail: 'The server asks for a sign-in, but the registry says auth = "none".' };
            case "disabled":
              return { ...base, state: "failing" as const, detail: "The server is disabled." };
            default:
              return { ...base, state: "failing" as const, detail: redactSecrets(e.error ?? "The server did not start.", secretValues).replace(/\s+/g, " ").slice(0, 300) };
          }
        }),
      );
    } catch (e) {
      fail(redactSecrets(message(e), secretValues));
    } finally {
      probe.close();
    }
  }

  /** Polls until none of `names` is pending, or the check timeout passes. */
  private async settle(probe: McpProbe, names: string[]): Promise<Map<string, McpStatusEntry>> {
    const deadline = this.now() + this.timing.checkTimeoutMs;
    for (;;) {
      const map = new Map((await probe.status()).map((e) => [e.name, e]));
      const waiting = names.some((n) => !map.has(n) || map.get(n)!.status === "pending");
      if (!waiting || this.now() >= deadline || this.closed) return map;
      await this.sleep(this.timing.pollMs);
    }
  }

  /** What the spawn pre-flight must refresh, see `planPreflight`. */
  plan(servers: readonly { name: string; optional: boolean }[], account: string): PreflightPlan {
    return planPreflight(servers, this.registered(), (n) => this.view(n, account), this.now());
  }

  // ---- browser sign-in -----------------------------------------------------------

  /** Starts a sign-in for one account. Returns the address the user opens; the same one while that sign-in is waiting. */
  async connect(server: string, account: string): Promise<{ authUrl: string }> {
    const s = this.need(server);
    const acct = this.needAccount(account);
    if (s.auth !== "browser") throw new Error(`${server} does not use a browser sign-in (auth = "${s.auth}")`);
    const key = keyOf(server, account);
    const existing = this.connects.get(key);
    if (existing) return { authUrl: await existing.authUrl };
    const entry: Connect = { authUrl: undefined as never, cancelled: false, probe: null };
    entry.authUrl = this.openSignIn(s, acct, entry);
    this.connects.set(key, entry);
    // The state is `connecting` as soon as the request is accepted, before the session is open.
    this.update([{ server, account, state: "connecting", detail: "Waiting for the sign-in in the browser." }]);
    try {
      return { authUrl: await entry.authUrl };
    } catch (e) {
      if (this.connects.get(key) === entry) this.connects.delete(key);
      throw e;
    }
  }

  private async openSignIn(s: RegistryServer, account: Account, entry: Connect): Promise<string> {
    const key = keyOf(s.name, account.name);
    const failWith = (state: McpConnState, detail: string | null) => {
      entry.probe?.close();
      this.connects.delete(key);
      this.update([{ server: s.name, account: account.name, state, detail, checked: true }]);
    };
    let probe: McpProbe;
    try {
      probe = await this.deps.sessions.open(account, { [s.name]: buildSdkServer(s, {}) });
    } catch (e) {
      failWith("failing", `Could not open a session: ${message(e)}`);
      throw new Error(`could not open a session: ${message(e)}`);
    }
    entry.probe = probe;
    try {
      const status = (await this.settle(probe, [s.name])).get(s.name);
      if (status?.status === "connected") {
        this.tools.set(s.name, status.tools);
        failWith("connected", null);
        throw new Error(`${s.name} is already signed in for the ${account.name} account`);
      }
      const { authUrl } = await probe.authenticate(s.name);
      if (!authUrl) throw new Error(`the server gave no sign-in address (it is ${status?.status ?? "not reporting"}${status?.error ? `: ${status.error}` : ""})`);
      this.track(this.waitForSignIn(s, account, entry));
      return authUrl;
    } catch (e) {
      if (this.connects.get(key) === entry) failWith("failing", message(e));
      throw e instanceof Error ? e : new Error(message(e));
    }
  }

  private async waitForSignIn(s: RegistryServer, account: Account, entry: Connect) {
    const key = keyOf(s.name, account.name);
    const deadline = this.now() + this.timing.connectTimeoutMs;
    const finish = (state: McpConnState, detail: string | null) => {
      entry.probe?.close();
      if (this.connects.get(key) === entry) this.connects.delete(key);
      this.update([{ server: s.name, account: account.name, state, detail, checked: true }]);
    };
    while (!entry.cancelled && !this.closed) {
      await this.sleep(this.timing.connectPollMs);
      if (entry.cancelled || this.closed) return;
      try {
        const st = (await entry.probe!.status()).find((e) => e.name === s.name);
        if (st?.status === "connected") {
          this.tools.set(s.name, st.tools);
          finish("connected", null);
          this.deps.onSignedIn(s.name, account.name);
          return;
        }
      } catch (e) {
        finish("failing", `The session ended during the sign-in: ${message(e)}`);
        return;
      }
      if (this.now() >= deadline) {
        finish("needs_login", `The sign-in was not finished within ${Math.round(this.timing.connectTimeoutMs / 60_000)} minutes.`);
        return;
      }
    }
  }

  private cancelConnect(server: string, account: string) {
    const c = this.connects.get(keyOf(server, account));
    if (!c) return;
    c.cancelled = true;
    c.probe?.close();
    this.connects.delete(keyOf(server, account));
  }

  // ---- secrets and sign-out ------------------------------------------------------

  /** Stores (or, with null, removes) one Keychain entry, then checks the server again in the background. */
  async setSecret(server: string, account: string, key: string, value: string | null): Promise<void> {
    const s = this.need(server);
    this.needAccount(account);
    if (!secretKeys(s).includes(key)) {
      throw new Error(`"${key}" is not a secret of ${server}. Its secrets: ${secretKeys(s).join(", ") || "none"}.`);
    }
    const entry = secretAccount(account, server, key);
    if (value === null) await this.deps.secrets.delete(entry);
    else {
      checkSecretValue(value);
      await this.deps.secrets.set(entry, value);
    }
    this.recheck(server, account);
  }

  /** Stores several secrets of one server for one account, then checks once. Used by the import. */
  async setSecrets(server: string, account: string, values: Record<string, string>): Promise<void> {
    const s = this.need(server);
    this.needAccount(account);
    for (const key of Object.keys(values)) {
      if (!secretKeys(s).includes(key)) throw new Error(`"${key}" is not a secret of ${server}. Its secrets: ${secretKeys(s).join(", ") || "none"}.`);
      checkSecretValue(values[key]!);
    }
    for (const [key, value] of Object.entries(values)) await this.deps.secrets.set(secretAccount(account, server, key), value);
    this.recheck(server, account);
  }

  /**
   * Checks one pair again in the background. A check that is running already may have read the old
   * secrets, so it is waited for first and its result is not taken as the answer.
   */
  private recheck(server: string, account: string) {
    const running = this.inflight.get(keyOf(server, account));
    void this.track(
      (async () => {
        await running?.catch(() => {});
        await this.check(account, [server]);
      })().catch((e) => this.deps.log("error", `check of ${server} failed: ${message(e)}`)),
    );
  }

  /** Removes the browser sign-in or the Keychain entries of one account, then checks again in the background. */
  async signOut(server: string, account: string): Promise<void> {
    const s = this.need(server);
    const acct = this.needAccount(account);
    if (s.auth === "none") throw new Error(`${server} has no sign-in or secret to remove`);
    this.cancelConnect(server, account);
    if (s.auth === "browser") {
      const probe = await this.deps.sessions.open(acct, { [s.name]: buildSdkServer(s, {}) });
      try {
        await this.settle(probe, [s.name]);
        await probe.clearAuth(s.name);
      } finally {
        probe.close();
      }
    } else {
      for (const key of secretKeys(s)) await this.deps.secrets.delete(secretAccount(account, server, key));
    }
    this.recheck(server, account);
  }

  /** The configs of the servers a role may use in a session on this account, from the stored states. */
  async resolveForRole(role: Role, account: string): Promise<{ servers: Record<string, McpServerConfig>; unavailable: string[] }> {
    const servers: Record<string, McpServerConfig> = {};
    const unavailable: string[] = [];
    for (const use of role.mcpServers) {
      const s = this.server(use.name);
      if (s && this.view(use.name, account)?.state === "connected") {
        const { values, missing } = await readSecrets(this.deps.secrets, account, s);
        if (!missing.length) {
          servers[use.name] = buildSdkServer(s, values);
          continue;
        }
      }
      unavailable.push(use.name);
    }
    return { servers, unavailable };
  }
}
