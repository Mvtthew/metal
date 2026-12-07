// needs-auth / mcpAuthenticate test against a local fake OAuth-protected MCP server.
// Everything is local and uses dummy values. No browser is opened by this script.
// Usage: bun oauth-test.ts <phase>
//   status        fresh session: report status only
//   login-submit  authenticate, complete via mcpSubmitOAuthCallbackUrl
//   login-get     authenticate, complete by GETting the localhost callback (what a browser would do)
//   clear         fresh session: report status, call mcpClearAuth, report status
import { query } from "@anthropic-ai/claude-agent-sdk";
import { sessionEnv, emptyCwd, controlledPrompt, sleep } from "./common";

const phase = process.argv[2] ?? "status";
const PORT = 47831;
const BASE = `http://127.0.0.1:${PORT}`;
const NAME = "spike-oauth";
const log: string[] = [];

const json = (o: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(o), { status, headers: { "content-type": "application/json", ...headers } });

const server = Bun.serve({
  port: PORT,
  hostname: "127.0.0.1",
  async fetch(req) {
    const url = new URL(req.url);
    const authz = req.headers.get("authorization") ?? "";
    let note = authz ? " [Authorization sent]" : "";
    const done = (r: Response) => { log.push(`${req.method} ${url.pathname}${note} -> ${r.status}`); return r; };

    if (url.pathname === "/.well-known/oauth-protected-resource/oauth/mcp") {
      return done(json({ resource: `${BASE}/oauth/mcp`, authorization_servers: [BASE] }));
    }
    if (url.pathname === "/.well-known/oauth-authorization-server") {
      return done(json({
        issuer: BASE,
        authorization_endpoint: `${BASE}/authorize`,
        token_endpoint: `${BASE}/token`,
        registration_endpoint: `${BASE}/register`,
        response_types_supported: ["code"],
        grant_types_supported: ["authorization_code", "refresh_token"],
        code_challenge_methods_supported: ["S256"],
        token_endpoint_auth_methods_supported: ["none"],
      }));
    }
    if (url.pathname === "/register" && req.method === "POST") {
      const body = (await req.json()) as any;
      note += ` body keys=${Object.keys(body).join(",")} redirect_uris=${JSON.stringify(body.redirect_uris)}`;
      return done(json({ ...body, client_id: "spike-dummy-client", client_id_issued_at: Math.floor(Date.now() / 1000), token_endpoint_auth_method: "none" }, 201));
    }
    if (url.pathname === "/authorize") {
      const redirect = new URL(url.searchParams.get("redirect_uri")!);
      redirect.searchParams.set("code", "dummy-code");
      const state = url.searchParams.get("state");
      if (state) redirect.searchParams.set("state", state);
      note += ` params=${[...url.searchParams.keys()].join(",")}`;
      return done(new Response(null, { status: 302, headers: { location: redirect.toString() } }));
    }
    if (url.pathname === "/token" && req.method === "POST") {
      const form = new URLSearchParams(await req.text());
      note += ` grant_type=${form.get("grant_type")}`;
      return done(json({ access_token: "dummy-access-1", token_type: "Bearer", expires_in: 3600, refresh_token: "dummy-refresh-1" }));
    }
    if (url.pathname === "/oauth/mcp") {
      if (!authz.startsWith("Bearer dummy-access")) {
        return done(new Response("unauthorized", {
          status: 401,
          headers: { "WWW-Authenticate": `Bearer resource_metadata="${BASE}/.well-known/oauth-protected-resource/oauth/mcp"` },
        }));
      }
      if (req.method !== "POST") return done(new Response(null, { status: 405 }));
      const body = (await req.json()) as any;
      note += ` rpc=${body?.method}`;
      if (body.id === undefined) return done(new Response(null, { status: 202 }));
      if (body.method === "initialize") {
        return done(json({ jsonrpc: "2.0", id: body.id, result: {
          protocolVersion: body.params?.protocolVersion ?? "2025-03-26",
          capabilities: { tools: {} }, serverInfo: { name: "spike-oauth", version: "0.0.1" } } }));
      }
      if (body.method === "tools/list") {
        return done(json({ jsonrpc: "2.0", id: body.id, result: { tools: [
          { name: "oauth_tool", description: "Returns ok", inputSchema: { type: "object", properties: {} } }] } }));
      }
      if (body.method === "ping") return done(json({ jsonrpc: "2.0", id: body.id, result: {} }));
      return done(json({ jsonrpc: "2.0", id: body.id, error: { code: -32601, message: "Method not found" } }));
    }
    return done(new Response("not found", { status: 404 }));
  },
});

// Hide ephemeral values (state, PKCE challenge, code) when printing URLs.
function redactUrl(u: string) {
  try {
    const x = new URL(u);
    for (const k of [...x.searchParams.keys()]) {
      if (!["redirect_uri", "client_id", "response_type", "code_challenge_method", "resource", "scope"].includes(k)) x.searchParams.set(k, "<redacted>");
    }
    return decodeURIComponent(x.toString());
  } catch { return "<unparseable>"; }
}
function redactObj(o: any) {
  if (!o || typeof o !== "object") return o;
  const out: any = {};
  for (const [k, v] of Object.entries(o)) {
    if (typeof v === "string" && /^https?:/.test(v)) out[k] = redactUrl(v);
    else if (k === "state") out[k] = "<redacted>";
    else out[k] = v;
  }
  return out;
}

const prompt = controlledPrompt();
const q: any = query({
  prompt: prompt.stream,
  options: {
    cwd: emptyCwd(), env: sessionEnv(), settingSources: [], persistSession: false, strictMcpConfig: true,
    mcpServers: { [NAME]: { type: "http", url: `${BASE}/oauth/mcp` } },
    tools: [], maxTurns: 1,
  },
});
(async () => { for await (const _ of q) {} })().catch(() => {});

const status = async () => {
  const s = (await q.mcpServerStatus()).find((x: any) => x.name === NAME);
  return s ? `${s.status}${s.error ? ` (${s.error})` : ""}${s.tools ? ` tools=${s.tools.map((t: any) => t.name)}` : ""}` : "(absent)";
};
const settle = async (label: string, ms = 6000) => {
  const end = Date.now() + ms; let s = await status();
  while (s.startsWith("pending") && Date.now() < end) { await sleep(400); s = await status(); }
  console.log(`${label}: ${s}`);
  return s;
};
const flush = (label: string) => { console.log(`  requests (${label}):`); for (const l of log.splice(0)) console.log("    " + l); };

try {
  await q.initializationResult();
  await settle("status before any prompt");
  flush("startup");

  if (phase === "login-submit" || phase === "login-get") {
    const r = await Promise.race([q.mcpAuthenticate(NAME), sleep(20000).then(() => "TIMEOUT")]);
    console.log("mcpAuthenticate ->", JSON.stringify(redactObj(r)));
    flush("authenticate");
    if (r && typeof r === "object" && r.authUrl) {
      // Play the browser: request the authorization URL from the local fake server, do not follow redirects.
      const res = await fetch(r.authUrl, { redirect: "manual" });
      const location = res.headers.get("location")!;
      console.log("authorize ->", res.status, "Location:", redactUrl(location));
      if (phase === "login-submit") {
        try {
          const s = await Promise.race([q.mcpSubmitOAuthCallbackUrl(NAME, location), sleep(20000).then(() => "TIMEOUT")]);
          console.log("mcpSubmitOAuthCallbackUrl ->", JSON.stringify(redactObj(s)));
        } catch (e: any) { console.log("mcpSubmitOAuthCallbackUrl threw:", e?.message); }
      } else {
        try {
          const cb = await fetch(location, { redirect: "manual" });
          console.log("GET localhost callback ->", cb.status, (await cb.text()).replace(/\s+/g, " ").slice(0, 120));
        } catch (e: any) { console.log("GET localhost callback failed:", e?.message); }
      }
      await sleep(2500);
      let s = await settle("status after completing flow");
      flush("completion");
      if (!s.startsWith("connected")) {
        try { await q.reconnectMcpServer(NAME); console.log("reconnectMcpServer: ok"); }
        catch (e: any) { console.log("reconnectMcpServer threw:", e?.message); }
        await settle("status after reconnectMcpServer");
        flush("reconnect");
      }
    }
  }

  if (phase === "clear") {
    try {
      const c = await Promise.race([q.mcpClearAuth(NAME), sleep(20000).then(() => "TIMEOUT")]);
      console.log("mcpClearAuth ->", JSON.stringify(redactObj(c)));
    } catch (e: any) { console.log("mcpClearAuth threw:", e?.message); }
    await sleep(1500);
    await settle("status after mcpClearAuth");
    flush("clear");
  }
} catch (e: any) {
  console.log("ERROR:", e?.message);
}
prompt.close(); try { q.close?.(); } catch {}
await sleep(300);
server.stop(true);
process.exit(0);
