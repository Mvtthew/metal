import { mkdtempSync, mkdirSync } from "node:fs";
import { join } from "node:path";

export const ROOT = "/private/tmp/claude-502/s/898162802480/scratchpad/spike-ext";

// Allowlisted environment only. No API keys, no auth tokens, no CLAUDE_CODE_USE_*.
export function sessionEnv(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const k of ["PATH", "HOME", "TMPDIR", "LANG", "USER", "SHELL"]) {
    const v = process.env[k];
    if (v !== undefined) env[k] = v;
  }
  env.CLAUDE_CONFIG_DIR = "/Users/mat/.claude";
  return env;
}

export function emptyCwd(): string {
  mkdirSync(join(ROOT, "cwds"), { recursive: true });
  return mkdtempSync(join(ROOT, "cwds", "cwd-"));
}

export type ReqLog = { method: string; path: string; rpc?: string; spike?: string | null; hasAuthz: boolean };

// Local HTTP MCP endpoints:
//   /ok/mcp     minimal streamable-HTTP MCP server; records X-Spike-Token
//   /auth/mcp   always 401 + WWW-Authenticate (no OAuth metadata served)
//   /auth2/mcp  always 401 + WWW-Authenticate, with RFC 9728 / RFC 8414 metadata served
//               (no registration endpoint, so no client can be registered)
export function startHttp() {
  const log: ReqLog[] = [];
  const server: ReturnType<typeof Bun.serve> = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req: Request): Promise<Response> {
      const url = new URL(req.url);
      const base = `http://127.0.0.1:${server.port}`;
      const entry: ReqLog = {
        method: req.method,
        path: url.pathname,
        spike: req.headers.get("x-spike-token"),
        hasAuthz: req.headers.has("authorization"),
      };
      log.push(entry);
      const json = (o: unknown, status = 200, headers: Record<string, string> = {}) =>
        new Response(JSON.stringify(o), { status, headers: { "content-type": "application/json", ...headers } });

      if (url.pathname === "/auth/mcp") {
        return new Response("unauthorized", {
          status: 401,
          headers: { "WWW-Authenticate": 'Bearer realm="spike", error="invalid_token"' },
        });
      }
      if (url.pathname === "/auth2/mcp") {
        return new Response("unauthorized", {
          status: 401,
          headers: {
            "WWW-Authenticate": `Bearer realm="spike", resource_metadata="${base}/.well-known/oauth-protected-resource/auth2/mcp"`,
          },
        });
      }
      if (url.pathname === "/.well-known/oauth-protected-resource/auth2/mcp") {
        return json({ resource: `${base}/auth2/mcp`, authorization_servers: [`${base}/as`] });
      }
      if (url.pathname === "/.well-known/oauth-authorization-server/as") {
        return json({
          issuer: `${base}/as`,
          authorization_endpoint: `${base}/as/authorize`,
          token_endpoint: `${base}/as/token`,
          response_types_supported: ["code"],
          code_challenge_methods_supported: ["S256"],
        });
      }
      if (url.pathname === "/ok/mcp") {
        if (req.method !== "POST") return new Response(null, { status: 405 });
        const body = (await req.json()) as any;
        entry.rpc = body?.method;
        if (body.id === undefined) return new Response(null, { status: 202 });
        if (body.method === "initialize") {
          return json({ jsonrpc: "2.0", id: body.id, result: {
            protocolVersion: body.params?.protocolVersion ?? "2025-03-26",
            capabilities: { tools: {} },
            serverInfo: { name: "spike-http", version: "0.0.1" },
          } });
        }
        if (body.method === "tools/list") {
          return json({ jsonrpc: "2.0", id: body.id, result: { tools: [
            { name: "http_tool", description: "Returns ok", inputSchema: { type: "object", properties: {} } },
          ] } });
        }
        if (body.method === "ping") return json({ jsonrpc: "2.0", id: body.id, result: {} });
        return json({ jsonrpc: "2.0", id: body.id, error: { code: -32601, message: "Method not found" } });
      }
      return new Response("not found", { status: 404 });
    },
  });
  return { server, log, base: `http://127.0.0.1:${server.port}` };
}

// A prompt stream we control: nothing is sent to the model until push() is called.
export function controlledPrompt() {
  const queue: string[] = [];
  let wake: (() => void) | null = null;
  let closed = false;
  async function* gen() {
    while (true) {
      while (queue.length === 0 && !closed) await new Promise<void>((r) => (wake = r));
      if (queue.length === 0 && closed) return;
      const text = queue.shift()!;
      yield {
        type: "user" as const,
        message: { role: "user" as const, content: text },
        parent_tool_use_id: null,
        session_id: "",
      };
    }
  }
  return {
    stream: gen(),
    push(t: string) { queue.push(t); wake?.(); },
    close() { closed = true; wake?.(); },
  };
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// Print only our own servers by name; summarise anything else by source/status only.
export function summarise(statuses: any[], mine: Set<string>) {
  const own = statuses
    .filter((s) => mine.has(s.name))
    .map((s) => ({
      name: s.name, status: s.status, error: s.error, scope: s.scope, source: s.source,
      serverInfo: s.serverInfo, tools: s.tools?.map((t: any) => t.name),
    }));
  const others: Record<string, number> = {};
  for (const s of statuses.filter((s) => !mine.has(s.name))) {
    const k = `${s.source ?? s.scope ?? "?"}:${s.status}`;
    others[k] = (others[k] ?? 0) + 1;
  }
  return { own, othersBySourceAndStatus: others };
}
