// A scripted stand-in for the SDK sessions that McpManager opens.
import type { McpServerConfig } from "@anthropic-ai/claude-agent-sdk";
import type { Account } from "../src/env";
import type { McpProbe, McpSessions, McpStatusEntry } from "../src/mcp-manager";

export class FakeSessions implements McpSessions {
  opened: { account: string; servers: Record<string, McpServerConfig> }[] = [];
  closed = 0;
  cleared: string[] = [];
  /** Servers that report needs-auth until `signIn(name)`. */
  needsAuth = new Set<string>();
  signedIn = new Set<string>();
  /** Per server: the entry for the nth status call of one session (1-based). */
  script = new Map<string, (call: number) => Partial<McpStatusEntry>>();
  authUrl: string | null = "http://localhost:1/authorize?code=x";
  authCalls = 0;
  openError: Error | null = null;
  /** A server for which status() should throw. */
  statusError: Error | null = null;

  signIn(name: string) {
    this.signedIn.add(name);
  }

  async open(account: Account, servers: Record<string, McpServerConfig>): Promise<McpProbe> {
    if (this.openError) throw this.openError;
    this.opened.push({ account: account.name, servers });
    let calls = 0;
    let closed = false;
    const self = this;
    return {
      async status() {
        if (self.statusError) throw self.statusError;
        calls += 1;
        return Object.keys(servers).map((name): McpStatusEntry => {
          const scripted = self.script.get(name)?.(calls);
          if (scripted) return { name, status: "connected", tools: [], ...scripted };
          if (self.needsAuth.has(name) && !self.signedIn.has(name)) return { name, status: "needs-auth", tools: [] };
          return { name, status: "connected", tools: [`${name}_tool`] };
        });
      },
      async authenticate() {
        self.authCalls += 1;
        return { authUrl: self.authUrl };
      },
      async clearAuth(name) {
        self.cleared.push(name);
        self.signedIn.delete(name);
      },
      close() {
        if (!closed) self.closed += 1;
        closed = true;
      },
    };
  }
}
