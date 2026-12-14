// Decides whether a tool call is pre-approved by a role's rules. Everything else goes to the inbox.
// A shell command may join pre-approved commands with `;`, `&&`, `||` and pipes; see `isPreApproved`.
// Rules look like Claude Code's: "Read", "Bash(cargo test *)", "mcp__github__*".
// The matcher is deliberately conservative: when in doubt it says "not pre-approved".
import { existsSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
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
 * The segments of a command joined only by `;` or `&&` outside quotes, trimmed (one segment when
 * there is no separator). Null when anything else is live, as in `hasNoLiveOperator` (a pipe, `||`,
 * a single `&`, a redirect, a newline, a substitution, `$'`, an escaped quote, an unterminated
 * quote), and for an empty segment (`a;`, `a;;b`, `&& a`).
 */
export function splitSegments(command: string): string[] | null {
  const segments: string[] = [];
  let start = 0;
  let quote: "'" | '"' | null = null;
  const cut = (end: number): boolean => {
    const seg = command.slice(start, end).trim();
    if (!seg) return false;
    segments.push(seg);
    return true;
  };
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    const next = command[i + 1];
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if (c === "\\") i++; // an escaped character is literal (\" \$ \` \\)
      else if (c === "`" || (c === "$" && (next === "(" || next === "{"))) return null;
    } else if (c === "'" || c === '"') {
      quote = c;
    } else if (c === "\\" && (next === "'" || next === '"' || (next !== undefined && OPERATOR_CHARS.has(next)))) {
      return null; // an escaped quote or operator outside quotes: too easy to misread
    } else if (c === ";") {
      if (!cut(i)) return null;
      start = i + 1;
    } else if (c === "&") {
      if (next !== "&" || command[i + 2] === "&") return null; // a single & (background), or &&&
      if (!cut(i)) return null;
      i++;
      start = i + 1;
    } else if (OPERATOR_CHARS.has(c) || (c === "$" && (next === "(" || next === "{" || next === "'"))) {
      return null;
    }
  }
  if (quote !== null || !cut(command.length)) return null;
  return segments;
}

/**
 * `git -C <path> <rest>` where <path> (read from `cwd`) is the folder `root` or a folder inside it:
 * the command as `git <rest>`. Anything else (another folder, a variable, a glob, a second -C) is null.
 */
export function withoutOwnC(command: string, cwd: string, root: string = cwd): string | null {
  const m = command.match(/^git\s+-C\s+(?:"([^"$`\\]*)"|'([^']*)'|([^\s'"$`\\*?[\]{}~]+))\s+(\S.*)$/s);
  if (!m) return null;
  const path = m[1] ?? m[2] ?? m[3]!;
  const rest = m[4]!;
  if (path === "" || rest.startsWith("-C")) return null;
  const real = (p: string) => (existsSync(p) ? realpathSync(p) : p);
  const target = real(isAbsolute(path) ? resolve(path) : resolve(cwd, path));
  return isInside(real(resolve(root)), target) ? `git ${rest}` : null;
}

interface ShellToken {
  word: string;
  /** An unquoted `~`, `*`, `?`, `[` or `{`: the shell may expand the word into file names. */
  glob: boolean;
  /** A `$` that expands: unquoted, or inside double quotes in front of a name (`"$HOME"`; `"foo$"` is literal). */
  variable: boolean;
}

/** Shell words of a command that passed `hasNoLiveOperator`, unquoted, with what the shell could expand in each. Null for anything it cannot read with certainty. */
function shellTokens(command: string): ShellToken[] | null {
  const tokens: ShellToken[] = [];
  let token = null as ShellToken | null; // the cast keeps the type wide: `open` assigns it
  const open = (): ShellToken => (token ??= { word: "", glob: false, variable: false });
  let quote: "'" | '"' | null = null;
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    if (quote === "'") {
      if (c === "'") quote = null;
      else open().word += c;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if (c === "\\") {
        const next = command[++i];
        if (next === undefined) return null;
        open().word += next === '"' || next === "\\" || next === "$" || next === "`" ? next : "\\" + next;
      } else {
        if (c === "$" && /[A-Za-z0-9_@*#?!$-]/.test(command[i + 1] ?? "")) open().variable = true;
        open().word += c;
      }
    } else if (c === "'" || c === '"') {
      quote = c;
      open();
    } else if (c === "\\") {
      return null; // an escape outside quotes (a\ b): not read
    } else if (/\s/.test(c)) {
      if (token !== null) tokens.push(token);
      token = null;
    } else {
      if (c === "$") open().variable = true;
      else if (c === "~" || c === "*" || c === "?" || c === "[" || c === "{") open().glob = true;
      open().word += c;
    }
  }
  if (quote !== null) return null;
  if (token !== null) tokens.push(token);
  return tokens;
}

function shellWords(command: string): string[] | null {
  return shellTokens(command)?.map((t) => t.word) ?? null;
}

/** Options that take the next word as their value, per command. */
const VALUE_OPTIONS: Record<string, Set<string>> = {
  cat: new Set(),
  head: new Set(["-n", "-c", "--lines", "--bytes"]),
  tail: new Set(["-n", "-c", "-s", "--lines", "--bytes", "--sleep-interval", "--pid", "--max-unchanged-stats"]),
  od: new Set(["-N", "-j", "-A", "-t", "-w", "-S", "--read-bytes", "--skip-bytes", "--address-radix", "--format", "--width", "--strings"]),
  wc: new Set(),
  // On macOS `stat -f` and `-t` take a format; elsewhere they are flags. Not declared, so the word after them is checked as a path too: safe either way.
  stat: new Set(["-c", "--format", "--printf"]),
  file: new Set(["-e", "--exclude", "-P", "--parameter", "-F", "--separator"]),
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

/** `file` options that name a file to read (a list of files, a magic file), also clustered (`-bf`) or joined (`-mfoo`, `--magic-file=x`). */
const fileReadsNamedFile = (w: string): boolean => /^-[A-Za-z]*[fm]/.test(w) || w.startsWith("--files-from") || w.startsWith("--magic-file");

/** True when `path`, read from `cwd`, leads to `base` (a real path) or inside it, symlinks followed. */
function leadsInside(path: string, cwd: string, base: string): boolean {
  const real = realTarget(path, cwd);
  return real !== null && (real === base || real.startsWith(base + sep));
}

/** More matches than this and a wildcard path is not pre-approved. */
const MAX_GLOB_MATCHES = 2000;

/**
 * A path argument stays inside `base`. A plain path must lead there (symlinks followed). A path with
 * `*` or `?` is expanded the way the shell would, and its folder and every match must lead there, so
 * a link that points out of the folder is caught. `~`, `$`, `[` and `{` are never approved.
 */
function pathStaysInside(word: string, cwd: string, base: string): boolean {
  if (/[~$[{]/.test(word)) return false;
  if (!/[*?]/.test(word)) return leadsInside(word, cwd, base);
  const segments = word.split("/");
  const firstWild = segments.findIndex((seg) => /[*?]/.test(seg));
  const literal = segments.slice(0, firstWild).join("/");
  const folder = firstWild === 0 ? cwd : realTarget(literal === "" ? "/" : literal, cwd);
  if (folder === null || !existsSync(folder) || !leadsInside(folder, cwd, base)) return false;
  try {
    let count = 0;
    for (const match of new Bun.Glob(segments.slice(firstWild).join("/")).scanSync({ cwd: folder, onlyFiles: false, dot: true, followSymlinks: false })) {
      if (++count > MAX_GLOB_MATCHES || !leadsInside(match, folder, base)) return false;
    }
    return true; // no match: the shell passes the word as it is or fails, and its folder is inside
  } catch {
    return false;
  }
}

/** grep options whose value is the next word when nothing is joined to them. */
const GREP_SHORT_VALUED = "eABCmdD";
const GREP_LONG_VALUED = new Set(["--regexp", "--include", "--exclude", "--exclude-dir", "--max-count", "--context", "--after-context", "--before-context", "--label", "--binary-files", "--devices", "--directories"]);

/** `grep [options] pattern [path…]`: no pattern file, nothing the shell could expand, every path inside `base`. */
function grepStaysInside(tokens: readonly ShellToken[], cwd: string, base: string): boolean {
  let optionsDone = false;
  let patternSeen = false;
  for (let i = 1; i < tokens.length; i++) {
    const { word: w, glob, variable } = tokens[i]!;
    if (variable) return false;
    if (!optionsDone && w === "--") {
      optionsDone = true;
    } else if (!optionsDone && w.startsWith("--")) {
      if (glob && !/^--(include|exclude|exclude-dir)=/.test(w)) return false;
      const name = w.split("=", 1)[0]!;
      if (name === "--file" || name === "--exclude-from" || name === "--include-from") return false; // reads patterns or names from a file
      if (name === "--regexp") patternSeen = true;
      if (GREP_LONG_VALUED.has(w)) i++; // no "=": its value is the next word
    } else if (!optionsDone && w.startsWith("-") && w !== "-") {
      if (glob) return false;
      for (let k = 1; k < w.length; k++) {
        const o = w[k]!;
        if (o === "f") return false; // reads patterns from a file
        if (GREP_SHORT_VALUED.includes(o)) {
          if (o === "e") patternSeen = true;
          if (k === w.length - 1) i++; // its value is the next word
          break; // the rest of the word is its value
        }
      }
    } else if (!patternSeen) {
      if (glob) return false; // an unquoted pattern could expand into file names
      patternSeen = true;
    } else if (w !== "-") {
      if (!pathStaysInside(w, cwd, base)) return false;
    }
  }
  return patternSeen;
}

/** `sed -n <N>p|<N>,<M>p [path…]` only: printing a line range. Every other form (scripts, -i, w, e) is not pre-approved. */
function sedPrintsRange(tokens: readonly ShellToken[], cwd: string, base: string): boolean {
  if (tokens.length < 3 || tokens[1]!.word !== "-n" || !/^\d+(,\d+)?p$/.test(tokens[2]!.word)) return false;
  return tokens.slice(3).every((t) => !t.variable && !t.word.startsWith("-") && pathStaysInside(t.word, cwd, base));
}

/**
 * sort, uniq, cut and tr as filters of standard input: options that only shape the output and no file
 * operand, so nothing is read from disk or written to it (`sort -o`, `uniq in out`, `sort --compress-program`).
 */
function isPureFilter(name: string, tokens: readonly ShellToken[]): boolean {
  const args = tokens.slice(1);
  if (args.some((t) => t.glob || t.variable)) return false;
  const words = args.map((t) => t.word);
  if (name === "tr") return words.every((w) => !w.startsWith("--"));
  if (name === "uniq") return words.every((w) => /^-[cdiu]+$/.test(w));
  for (let i = 0; i < words.length; i++) {
    const w = words[i]!;
    if (name === "sort") {
      if (/^-[bdfghinrRuVMs]+$/.test(w) || /^-k[\d.,a-zA-Z]+$/.test(w) || /^-t.$/s.test(w)) continue;
      if ((w === "-k" || w === "-t") && i + 1 < words.length) i++;
      else return false;
    } else {
      // cut
      if (w === "-s" || w === "--complement" || /^-[dfcb]./s.test(w)) continue;
      if (/^-[dfcb]$/.test(w) && i + 1 < words.length) i++;
      else return false;
    }
  }
  return true;
}

const PURE_FILTERS = new Set(["sort", "uniq", "cut", "tr"]);

/**
 * The argument check behind the glob rules. `cwd` is where the command runs, `root` the agent's folder.
 * - cat, head, tail, od, wc, ls, stat and file: every argument that is not an option must lead to `root`
 *   or inside it (symlinks followed). `*` and `?` are expanded and every match is checked; variables,
 *   `~`, `[` and braces are never approved.
 * - grep: the same for its paths; see `grepStaysInside`.
 * - sed: only `sed -n 10,20p file`; see `sedPrintsRange`.
 * - sort, uniq, cut, tr: only as filters of standard input; see `isPureFilter`.
 * - git: no `--output`, which writes a file from `git diff`, `git log` and `git show`.
 * Other commands are not looked at.
 */
export function readersStayInside(command: string, cwd: string, root: string = cwd): boolean {
  const tokens = shellTokens(command);
  if (!tokens || tokens.length === 0) return false;
  const words = tokens.map((t) => t.word);
  const name = words[0]!;
  if (name === "git") return !words.some((w) => w.startsWith("--output"));
  if (PURE_FILTERS.has(name)) return isPureFilter(name, tokens);
  const valued = VALUE_OPTIONS[name];
  if (!valued && name !== "grep" && name !== "sed") return true;
  const base = realTarget(resolve(root), root);
  if (!base) return false;
  if (name === "grep") return grepStaysInside(tokens, cwd, base);
  if (name === "sed") return sedPrintsRange(tokens, cwd, base);
  let optionsDone = false;
  for (let i = 1; i < words.length; i++) {
    const w = words[i]!;
    if (/[~$[{]/.test(w)) return false;
    if (!optionsDone && w === "--") {
      optionsDone = true;
    } else if (!optionsDone && w.startsWith("-") && w !== "-") {
      if (/[*?]/.test(w)) return false;
      if (name === "wc" && w.startsWith("--files0-from")) return false; // reads file names from a file
      if (name === "file" && fileReadsNamedFile(w)) return false; // reads file names or magic from a file
      if (valued!.has(w)) i++; // its value is not a path
    } else if (w === "-" || /^\d+$/.test(w)) {
      continue; // standard input, or a bare number: not a path
    } else if (!pathStaysInside(w, cwd, base)) {
      return false;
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

/** `cwd` is where a shell command runs; `root` is the agent's folder (they differ after a pre-approved `cd` in the same command). */
export function matchesRule(rule: string, tool: string, input: Record<string, unknown>, cwd: string, root: string = cwd): boolean {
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
    if (!readersStayInside(command, cwd, root)) return false;
    const re = globToRegExp(pattern);
    if (re.test(command)) return true;
    const own = withoutOwnC(command, cwd, root);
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

/** First words that change what the later parts of a compound command mean (`NAME=value` is checked apart; `cd` has its own check). */
const STATE_CHANGERS = new Set(["cd", "pushd", "popd", "export", "eval", "exec", "source", "."]);

/** Redirects that write no file: dropped before the command is read. */
const HARMLESS_REDIRECTS = ["2>/dev/null", "2>&1", ">/dev/null"];

/**
 * A command as parts joined by `;`, `&&` or `||`, each part a pipeline of one or more stages, trimmed.
 * `2>/dev/null`, `2>&1` and `>/dev/null` standing as their own word are dropped. Null when anything
 * else is live, as in `hasNoLiveOperator` (a single `&`, `|&`, another redirect, a newline, a
 * substitution, `$'`, an escaped quote or operator, an unterminated quote), and for an empty stage.
 */
export function splitPipelines(command: string): string[][] | null {
  const parts: string[][] = [];
  let stages: string[] = [];
  let text = "";
  let quote: "'" | '"' | null = null;
  const endStage = (): boolean => {
    const stage = text.trim();
    text = "";
    if (!stage) return false;
    stages.push(stage);
    return true;
  };
  const endPart = (): boolean => {
    if (!endStage()) return false;
    parts.push(stages);
    stages = [];
    return true;
  };
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!;
    const next = command[i + 1];
    if (quote === "'") {
      if (c === "'") quote = null;
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else if (c === "\\") {
        text += c + (next ?? ""); // an escaped character is literal (\" \$ \` \\)
        i++;
        continue;
      } else if (c === "`" || (c === "$" && (next === "(" || next === "{"))) return null;
    } else if (c === "'" || c === '"') {
      quote = c;
    } else if (c === "\\" && (next === "'" || next === '"' || (next !== undefined && OPERATOR_CHARS.has(next)))) {
      return null; // an escaped quote or operator outside quotes: too easy to misread
    } else if (c === ";") {
      if (!endPart()) return null;
      continue;
    } else if (c === "&") {
      if (next !== "&" || command[i + 2] === "&") return null; // a single & (background), or &&&
      if (!endPart()) return null;
      i++;
      continue;
    } else if (c === "|") {
      if (next === "&") return null; // |& also pipes the errors
      if (next === "|") {
        if (command[i + 2] === "|" || !endPart()) return null;
        i++;
      } else if (!endStage()) return null;
      continue;
    } else if (c === ">" || (c === "2" && next === ">")) {
      const redirect = HARMLESS_REDIRECTS.find((r) => command.startsWith(r, i));
      const before = text.at(-1);
      const after = redirect ? command[i + redirect.length] : undefined;
      const wordStart = before === undefined || /\s/.test(before);
      const wordEnd = after === undefined || /[\s;|&]/.test(after);
      if (redirect && wordStart && wordEnd) {
        i += redirect.length - 1;
        text += " ";
        continue;
      }
      if (c === ">") return null;
    } else if (OPERATOR_CHARS.has(c) || (c === "$" && (next === "(" || next === "{" || next === "'"))) {
      return null;
    }
    text += c;
  }
  if (quote !== null || !endPart()) return null;
  return parts;
}

/** `cd <path>` with one literal path to an existing folder inside `base`: that folder. Null for anything else. */
function cdTarget(stage: string, cwd: string, base: string): string | null {
  const tokens = shellTokens(stage);
  if (!tokens || tokens.length !== 2) return null;
  const { word, glob, variable } = tokens[1]!;
  if (glob || variable || word === "-" || word === "") return null;
  const real = realTarget(word, cwd);
  if (real === null || !(real === base || real.startsWith(base + sep))) return null;
  try {
    return statSync(real).isDirectory() ? real : null; // it must exist: a failed cd would leave the later parts in the old folder
  } catch {
    return null;
  }
}

/**
 * A shell command is pre-approved when every stage of every part is pre-approved on its own, by any
 * rule (argument checks included). A part that is only `cd <folder inside the agent's folder>` needs
 * no rule; the parts after it are checked from that folder.
 */
function shellPreApproved(rules: readonly string[], parts: readonly string[][], input: Record<string, unknown>, root: string): boolean {
  const base = realTarget(resolve(root), root);
  let cwd = root;
  for (const stages of parts) {
    if (stages.length === 1 && shellWords(stages[0]!)?.[0] === "cd") {
      const target = base === null ? null : cdTarget(stages[0]!, cwd, base);
      if (target === null) return false;
      cwd = target;
      continue;
    }
    for (const stage of stages) {
      const first = shellWords(stage)?.[0];
      if (first === undefined || STATE_CHANGERS.has(first) || /^[A-Za-z_][A-Za-z0-9_]*[=+]/.test(first)) return false;
      if (!rules.some((rule) => matchesRule(rule, "Bash", { ...input, command: stage }, cwd, root))) return false;
    }
  }
  return true;
}

/** The rule for every call of a tool, whatever its input: what "always for this role" adds. For Bash it covers every command. */
export const wholeToolRule = (tool: string): string => `${tool}(**)`;

export function isPreApproved(rules: readonly string[], tool: string, input: Record<string, unknown>, cwd: string): boolean {
  if (rules.includes(wholeToolRule(tool))) return true;
  if (tool === "Bash" && typeof input.command === "string") {
    const parts = splitPipelines(input.command.trim());
    if (parts) return shellPreApproved(rules, parts, input, cwd);
  }
  return rules.some((rule) => matchesRule(rule, tool, input, cwd));
}

const MULTI_COMMAND_TOOLS = new Set(["git", "cargo", "npm", "npx", "bun", "bunx", "dotnet", "az", "docker", "kubectl", "gh", "yarn", "pnpm", "pip", "pip3", "go", "make", "brew"]);

/** Prefixes that never get a rule, however often the user allowed them. */
const NEVER_PREFIXES = ["rm", "sudo", "git push", "git reset", "git clean", "chmod", "chown", "kill", "dd", "curl", "wget", "sh", "bash", "zsh", "eval", "exec", "env", "xargs", "find", "timeout", "nohup", "time", "command"];

/** A folder rule must not take in the home folder or anything above it. */
function folderRules(tool: string, dir: string, withSelf: boolean): string[] {
  const home = resolve(homedir());
  if (dir === sep || dir === home || home.startsWith(dir + sep)) return [];
  return withSelf ? [`${tool}(${dir})`, `${tool}(${dir}/**)`] : [`${tool}(${dir}/**)`];
}

/** The rules added when the user answers "always for this role": as narrow as the call allows. May be empty (the call is then allowed once). */
export function ruleForAlways(tool: string, input: Record<string, unknown>, existing: readonly string[], cwd: string): string[] {
  if (tool === "Bash") {
    if (typeof input.command !== "string") return [];
    const parts = splitPipelines(input.command.trim());
    if (!parts) return [];
    const out: string[] = [];
    for (const stages of parts) {
      if (stages.length === 1 && shellWords(stages[0]!)?.[0] === "cd") continue;
      for (const stage of stages) {
        if (existing.some((rule) => matchesRule(rule, "Bash", { command: stage }, cwd, cwd))) continue;
        const words = shellWords(stage);
        const first = words?.[0];
        if (!words || first === undefined || STATE_CHANGERS.has(first) || /^[A-Za-z_][A-Za-z0-9_]*[=+]/.test(first)) continue;
        const second = words[1];
        const multi = MULTI_COMMAND_TOOLS.has(first);
        // `git -C x push` or `npm --prefix y run z`: the subcommand is not the second word, and a rule for the bare tool would cover every subcommand.
        if (multi && second !== undefined && second.startsWith("-")) continue;
        const prefix = multi && second !== undefined ? `${first} ${second}` : first;
        if (/[*\s]/.test(first) || /[*]/.test(prefix)) continue;
        if (NEVER_PREFIXES.some((n) => prefix === n || prefix.startsWith(n + " ") || first === n)) continue;
        // A multi-command tool on its own (`make`) gets the exact rule only, never `make *`.
        const rules = multi && second === undefined ? [`Bash(${prefix})`] : [`Bash(${prefix})`, `Bash(${prefix} *)`];
        for (const rule of rules) if (!out.includes(rule)) out.push(rule);
      }
    }
    return out;
  }
  if (tool.startsWith("mcp__")) {
    const server = tool.split("__")[1];
    return server ? [`mcp__${server}__*`] : [wholeToolRule(tool)];
  }
  const target = fileTarget(tool, input);
  if (target !== undefined) {
    // A file tool: the folder of the file, or the folder searched. Never the whole tool, the rule is kept across restarts.
    if (target === null) return [];
    const full = isAbsolute(target) ? resolve(target) : resolve(cwd, target);
    const searches = tool === "Grep" || tool === "Glob";
    return folderRules(tool, searches ? full : dirname(full), searches);
  }
  return [wholeToolRule(tool)];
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
