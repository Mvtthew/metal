// Decides whether a tool call is pre-approved by a role's rules. Everything else goes to the inbox.
// Rules look like Claude Code's: "Read", "Bash(cargo test *)", "mcp__github__*".
// The matcher is deliberately conservative: when in doubt it says "not pre-approved".
import { isAbsolute, resolve, sep } from "node:path";

const FILE_TOOLS: Record<string, string[]> = {
  Read: ["file_path"],
  Edit: ["file_path"],
  Write: ["file_path"],
  NotebookEdit: ["notebook_path"],
  Grep: ["path"],
  Glob: ["path"],
};

/** Anything that can chain, redirect or substitute in a shell command. */
const SHELL_OPERATORS = /[;&|<>`\n\r]|\$\(|\$\{/;

function globToRegExp(glob: string): RegExp {
  const escaped = glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
  return new RegExp(`^${escaped}$`, "s");
}

export function isInside(dir: string, target: string): boolean {
  const base = resolve(dir);
  const full = isAbsolute(target) ? resolve(target) : resolve(base, target);
  return full === base || full.startsWith(base + sep);
}

function fileTarget(tool: string, input: Record<string, unknown>): string | null | undefined {
  const keys = FILE_TOOLS[tool];
  if (!keys) return undefined; // not a file tool
  for (const k of keys) {
    const v = input[k];
    if (typeof v === "string" && v.length > 0) return v;
  }
  return null; // file tool without a path: it works on the agent's own folder
}

export function matchesRule(rule: string, tool: string, input: Record<string, unknown>, cwd: string): boolean {
  const m = rule.match(/^([^()]+)\((.*)\)$/s);
  const ruleTool = m ? m[1]! : rule;
  const pattern = m ? m[2]! : null;

  if (ruleTool.includes("*")) {
    // Name globs are for MCP tools only: "mcp__server__*".
    return pattern === null && ruleTool.startsWith("mcp__") && globToRegExp(ruleTool).test(tool);
  }
  if (ruleTool !== tool) return false;

  if (tool === "Bash") {
    const command = typeof input.command === "string" ? input.command.trim() : "";
    if (!command || pattern === null) return false; // a bare "Bash" rule never pre-approves
    if (SHELL_OPERATORS.test(command)) return false;
    return globToRegExp(pattern).test(command);
  }

  const target = fileTarget(tool, input);
  if (target !== undefined) {
    if (pattern !== null) {
      if (target === null) return false;
      const full = isAbsolute(target) ? resolve(target) : resolve(cwd, target);
      return globToRegExp(isAbsolute(pattern) ? pattern : resolve(cwd, pattern)).test(full);
    }
    // A bare file rule covers the agent's working folder only.
    return target === null || isInside(cwd, target);
  }

  return pattern === null;
}

export function isPreApproved(rules: readonly string[], tool: string, input: Record<string, unknown>, cwd: string): boolean {
  return rules.some((rule) => matchesRule(rule, tool, input, cwd));
}

/** The rule added when the user answers "always for this role". Exact for shell commands. */
export function ruleForAlways(tool: string, input: Record<string, unknown>): string | null {
  if (tool === "Bash") {
    const command = typeof input.command === "string" ? input.command.trim() : "";
    if (!command || SHELL_OPERATORS.test(command) || /[*()]/.test(command)) return null;
    return `Bash(${command})`;
  }
  return tool;
}

/** One line describing a tool call, for the tree, the transcript and the inbox. */
export function summarizeCall(tool: string, input: Record<string, unknown>): string {
  const s = (k: string) => (typeof input[k] === "string" ? (input[k] as string) : "");
  let detail = "";
  if (tool === "Bash") detail = s("command");
  else if (FILE_TOOLS[tool]) detail = s(FILE_TOOLS[tool]![0]!) || s("pattern");
  else if (tool === "WebFetch") detail = s("url");
  else if (tool === "WebSearch") detail = s("query");
  else if (tool.startsWith("mcp__metal__")) {
    const name = tool.slice("mcp__metal__".length);
    detail = name === "spawn_agent" ? `${s("role")}: ${s("task")}` : s("result") || s("question");
    return clip(`${name} ${detail}`.trim(), 200);
  } else detail = JSON.stringify(input);
  if ((tool === "Grep" || tool === "Glob") && s("pattern")) detail = `${s("pattern")}${s("path") ? ` in ${s("path")}` : ""}`;
  return clip(detail ? `${tool}: ${detail}` : tool, 200);
}

export function clip(text: string, max: number): string {
  const one = text.replace(/\s+/g, " ").trim();
  return one.length > max ? one.slice(0, max - 1) + "…" : one;
}
