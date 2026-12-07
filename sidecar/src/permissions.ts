// Decides whether a tool call is pre-approved by a role's rules. Everything else goes to the inbox.
// Rules look like Claude Code's: "Read", "Bash(cargo test *)", "mcp__github__*".
// The matcher is deliberately conservative: when in doubt it says "not pre-approved".
import { existsSync, realpathSync } from "node:fs";
import { dirname, isAbsolute, relative, resolve, sep } from "node:path";

const FILE_TOOLS: Record<string, string[]> = {
  Read: ["file_path"],
  Edit: ["file_path"],
  Write: ["file_path"],
  NotebookEdit: ["notebook_path"],
  Grep: ["path"],
  Glob: ["path"],
};

/** Outside quotes: anything that can chain, redirect or substitute in a shell command. */
const OPERATOR_CHARS = new Set([";", "&", "|", "<", ">", "`", "\n", "\r"]);

/**
 * True when the command has no shell operator that is live. Single quotes make everything literal;
 * inside double quotes `<`, `>`, `|`, `&`, `;` are literal but `$(`, `${` and backticks still
 * substitute, so they fail. Outside quotes every operator fails. An unterminated quote fails.
 */
export function hasNoLiveOperator(command: string): boolean {
  let quote: "'" | '"' | null = null;
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    const next = command[i + 1];
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if (c === "\\") i++; // an escaped character is literal (\" \$ \` \\)
      else if (c === "`" || (c === "$" && (next === "(" || next === "{"))) return false;
    } else if (c === "'" || c === '"') {
      quote = c;
    } else if (c === "\\" && (next === "'" || next === '"')) {
      return false; // an escaped quote outside quotes: too easy to misread, so not pre-approved
    } else if (OPERATOR_CHARS.has(c) || (c === "$" && (next === "(" || next === "{" || next === "'"))) {
      return false; // $'...' has its own escapes: not pre-approved
    }
  }
  return quote === null;
}

/**
 * `git -C <path> <rest>` where <path> is the working folder or a folder inside it: the command as
 * `git <rest>`. Anything else (another folder, a variable, a glob, a second -C) is null.
 */
export function withoutOwnC(command: string, cwd: string): string | null {
  const m = command.match(/^git\s+-C\s+(?:"([^"$`\\]*)"|'([^']*)'|([^\s'"$`\\*?[\]{}~]+))\s+(\S.*)$/s);
  if (!m) return null;
  const path = m[1] ?? m[2] ?? m[3]!;
  const rest = m[4]!;
  if (path === "" || rest.startsWith("-C")) return null;
  const real = (p: string) => (existsSync(p) ? realpathSync(p) : p);
  const target = real(isAbsolute(path) ? resolve(path) : resolve(cwd, path));
  return isInside(real(resolve(cwd)), target) ? `git ${rest}` : null;
}

/** Shell words of a command that passed `hasNoLiveOperator`, unquoted. Null for anything it cannot read with certainty. */
function shellWords(command: string): string[] | null {
  const words: string[] = [];
  let word: string | null = null;
  let quote: "'" | '"' | null = null;
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    if (quote === "'") {
      if (c === "'") quote = null;
      else word += c;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if (c === "\\") {
        const next = command[++i];
        if (next === undefined) return null;
        word += next === '"' || next === "\\" || next === "$" || next === "`" ? next : "\\" + next;
      } else word += c;
    } else if (c === "'" || c === '"') {
      quote = c;
      word ??= "";
    } else if (c === "\\") {
      return null; // an escape outside quotes (a\ b): not read
    } else if (/\s/.test(c)) {
      if (word !== null) words.push(word);
      word = null;
    } else word = (word ?? "") + c;
  }
  if (quote !== null) return null;
  if (word !== null) words.push(word);
  return words;
}

/** Options that take the next word as their value, per command. */
const VALUE_OPTIONS: Record<string, Set<string>> = {
  cat: new Set(),
  head: new Set(["-n", "-c", "--lines", "--bytes"]),
  tail: new Set(["-n", "-c", "-s", "--lines", "--bytes", "--sleep-interval", "--pid", "--max-unchanged-stats"]),
  od: new Set(["-N", "-j", "-A", "-t", "-w", "-S", "--read-bytes", "--skip-bytes", "--address-radix", "--format", "--width", "--strings"]),
  wc: new Set(),
  ls: new Set(["-I", "-w", "-T", "--ignore", "--hide", "--width", "--tabsize", "--block-size", "--format", "--sort", "--time", "--time-style", "--indicator-style", "--quoting-style"]),
};

/** The real path of `path`: of its nearest existing parent when it does not exist. Null when it cannot be told safely. */
function realTarget(path: string, cwd: string): string | null {
  const abs = isAbsolute(path) ? path : `${cwd}${sep}${path}`; // not join(): it would fold .. lexically, through symlinks
  if (existsSync(abs)) return realpathSync(abs);
  if (abs.split(sep).includes("..")) return null; // a .. through something that is not there
  let probe = resolve(abs);
  while (!existsSync(probe)) {
    const up = dirname(probe);
    if (up === probe) return null;
    probe = up;
  }
  return resolve(realpathSync(probe), relative(probe, resolve(abs)));
}

/**
 * For cat, head, tail, od, wc and ls: every argument that is not an option must lead to the working
 * folder or inside it (symlinks followed). Variables, `~`, globs and braces are never approved.
 * Other commands are not looked at.
 */
export function readersStayInside(command: string, cwd: string): boolean {
  const words = shellWords(command);
  if (!words || words.length === 0) return false;
  const name = words[0]!;
  const valued = VALUE_OPTIONS[name];
  if (!valued) return true;
  const base = realTarget(resolve(cwd), cwd);
  if (!base) return false;
  let optionsDone = false;
  for (let i = 1; i < words.length; i++) {
    const w = words[i]!;
    if (/[~$*?[{]/.test(w)) return false;
    if (!optionsDone && w === "--") {
      optionsDone = true;
    } else if (!optionsDone && w.startsWith("-") && w !== "-") {
      if (name === "wc" && w.startsWith("--files0-from")) return false; // reads file names from a file
      if (valued.has(w)) i++; // its value is not a path
    } else if (w === "-" || /^\d+$/.test(w)) {
      continue; // standard input, or a bare number: not a path
    } else {
      const real = realTarget(w, cwd);
      if (real === null || !(real === base || real.startsWith(base + sep))) return false;
    }
  }
  return true;
}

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
    if (!hasNoLiveOperator(command)) return false;
    if (!readersStayInside(command, cwd)) return false;
    const re = globToRegExp(pattern);
    if (re.test(command)) return true;
    const own = withoutOwnC(command, cwd);
    return own !== null && re.test(own);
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
    if (!command || !hasNoLiveOperator(command) || /[*()]/.test(command)) return null;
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
