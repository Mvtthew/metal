// Accounts and the environment each agent's CLI process receives.
// Billing rule: every session runs on a subscription login. The child environment is built from
// an allowlist, so an API key or provider switch in the parent environment can never reach it.
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export interface Account {
  name: string;
  configDir: string;
}

const ENV_ALLOWLIST = ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "USER", "LOGNAME", "SHELL"] as const;

/** Variables that would move a session off the subscription login. Never passed on. */
export function isBillingVariable(name: string): boolean {
  return (
    /^ANTHROPIC_/.test(name) ||
    name.startsWith("CLAUDE_CODE_USE_") ||
    name === "CLAUDE_CODE_OAUTH_TOKEN" ||
    name === "CLAUDE_CODE_SIMPLE" ||
    /^AWS_|^GOOGLE_|^VERTEX|^AZURE_/.test(name)
  );
}

export function buildEnv(
  configDir: string,
  extra: Record<string, string> = {},
  parent: Record<string, string | undefined> = process.env,
): Record<string, string> {
  const env: Record<string, string> = {};
  for (const key of ENV_ALLOWLIST) {
    const v = parent[key];
    if (v !== undefined) env[key] = v;
  }
  if (parent === process.env) env.PATH = loginPath();
  env.CLAUDE_CONFIG_DIR = configDir;
  for (const [k, v] of Object.entries(extra)) {
    if (isBillingVariable(k) || k === "CLAUDE_CONFIG_DIR") throw new Error(`refusing to pass ${k} to an agent`);
    env[k] = v;
  }
  // Fixed, not copied: Python must not leave __pycache__ folders in an agent's worktree.
  env.PYTHONDONTWRITEBYTECODE = "1";
  return env;
}

let cachedPath: string | null = null;

/**
 * PATH as the user's login shell sees it. An app started from Finder gets a minimal PATH, so
 * without this an agent's shell would not find cargo, git from Homebrew, and so on.
 */
export function loginPath(): string {
  if (cachedPath !== null) return cachedPath;
  const fallback = process.env.PATH ?? "/usr/bin:/bin:/usr/sbin:/sbin";
  cachedPath = fallback;
  try {
    const shell = process.env.SHELL || "/bin/zsh";
    const marker = "__METAL_PATH__";
    const out = Bun.spawnSync([shell, "-ilc", `printf '${marker}%s${marker}' "$PATH"`], {
      stdin: "ignore",
      stderr: "ignore",
      timeout: 5000,
    });
    const m = out.stdout.toString().match(new RegExp(`${marker}(.*)${marker}`, "s"));
    if (m && m[1]) {
      const seen = new Set<string>();
      cachedPath = [...m[1].split(":"), ...fallback.split(":")].filter((p) => p && !seen.has(p) && seen.add(p)).join(":");
    }
  } catch {
    // keep the fallback
  }
  return cachedPath;
}

export function expandHome(p: string): string {
  return p === "~" ? homedir() : p.startsWith("~/") ? join(homedir(), p.slice(2)) : p;
}

export function configRoot(): string {
  return process.env.METAL_CONFIG_DIR ?? join(homedir(), ".config", "metal");
}

/**
 * Accounts come from ~/.config/metal/accounts.toml:
 *   [accounts.personal]
 *   config_dir = "~/.claude"
 * Without that file: "personal" is ~/.claude and "work" is ~/.claude-work, each only if it exists.
 */
export function loadAccounts(root = configRoot()): Account[] {
  const file = join(root, "accounts.toml");
  if (existsSync(file)) {
    const parsed = Bun.TOML.parse(readFileSync(file, "utf8")) as { accounts?: Record<string, { config_dir?: string }> };
    const out: Account[] = [];
    for (const [name, a] of Object.entries(parsed.accounts ?? {})) {
      if (!a.config_dir) throw new Error(`accounts.toml: account "${name}" has no config_dir`);
      out.push({ name, configDir: expandHome(a.config_dir) });
    }
    if (out.length === 0) throw new Error("accounts.toml defines no accounts");
    return out;
  }
  const defaults: Account[] = [
    { name: "personal", configDir: join(homedir(), ".claude") },
    { name: "work", configDir: join(homedir(), ".claude-work") },
  ];
  return defaults.filter((a) => existsSync(a.configDir));
}
