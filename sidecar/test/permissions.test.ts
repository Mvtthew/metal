import { describe, expect, test } from "bun:test";
import { isPreApproved, matchesRule, ruleForAlways, summarizeCall } from "../src/permissions";

const cwd = "/work/project";

describe("matchesRule", () => {
  test("a bare file rule covers the working folder only", () => {
    expect(matchesRule("Read", "Read", { file_path: "/work/project/src/a.rs" }, cwd)).toBe(true);
    expect(matchesRule("Read", "Read", { file_path: "src/a.rs" }, cwd)).toBe(true);
    expect(matchesRule("Read", "Read", { file_path: "/etc/passwd" }, cwd)).toBe(false);
    expect(matchesRule("Read", "Read", { file_path: "../other/secret" }, cwd)).toBe(false);
    expect(matchesRule("Read", "Read", { file_path: "/work/project-two/a" }, cwd)).toBe(false);
  });

  test("search tools without a path work on the working folder", () => {
    expect(matchesRule("Grep", "Grep", { pattern: "foo" }, cwd)).toBe(true);
    expect(matchesRule("Grep", "Grep", { pattern: "foo", path: "/" }, cwd)).toBe(false);
  });

  test("a rule only applies to its own tool", () => {
    expect(matchesRule("Read", "Edit", { file_path: "src/a.rs" }, cwd)).toBe(false);
  });

  test("shell rules need a pattern and match the whole command", () => {
    expect(matchesRule("Bash", "Bash", { command: "ls" }, cwd)).toBe(false);
    expect(matchesRule("Bash(git log *)", "Bash", { command: "git log --oneline -5" }, cwd)).toBe(true);
    expect(matchesRule("Bash(git log *)", "Bash", { command: "git push" }, cwd)).toBe(false);
    expect(matchesRule("Bash(git status)", "Bash", { command: "git status" }, cwd)).toBe(true);
    expect(matchesRule("Bash(git status)", "Bash", { command: "git status -s" }, cwd)).toBe(false);
  });

  test("shell operators are never pre-approved", () => {
    for (const command of [
      "git log -1 && rm -rf .",
      "git log -1; rm -rf .",
      "git log -1 | sh",
      "git log $(rm -rf .)",
      "git log `rm -rf .`",
      "git log -1 > /etc/hosts",
      "git log -1\nrm -rf .",
    ]) {
      expect(matchesRule("Bash(git log *)", "Bash", { command }, cwd)).toBe(false);
    }
  });

  test("name globs work for MCP tools only", () => {
    expect(matchesRule("mcp__github__*", "mcp__github__get_file", {}, cwd)).toBe(true);
    expect(matchesRule("mcp__github__*", "mcp__other__get_file", {}, cwd)).toBe(false);
    expect(matchesRule("*", "Bash", { command: "ls" }, cwd)).toBe(false);
  });

  test("path patterns are resolved against the working folder", () => {
    expect(matchesRule("Edit(src/*)", "Edit", { file_path: "src/a.rs" }, cwd)).toBe(true);
    expect(matchesRule("Edit(src/*)", "Edit", { file_path: "/work/project/docs/a.md" }, cwd)).toBe(false);
  });
});

test("isPreApproved checks every rule", () => {
  const rules = ["Read", "Bash(cargo test *)"];
  expect(isPreApproved(rules, "Bash", { command: "cargo test -p auth" }, cwd)).toBe(true);
  expect(isPreApproved(rules, "Bash", { command: "cargo add oauth2" }, cwd)).toBe(false);
  expect(isPreApproved([], "Read", { file_path: "a" }, cwd)).toBe(false);
});

test("ruleForAlways is exact for shell commands and refuses risky ones", () => {
  expect(ruleForAlways("Bash", { command: "cargo add oauth2" })).toBe("Bash(cargo add oauth2)");
  expect(ruleForAlways("Bash", { command: "a && b" })).toBeNull();
  expect(ruleForAlways("Bash", { command: "rm *" })).toBeNull();
  expect(ruleForAlways("Edit", { file_path: "a" })).toBe("Edit");
  const rule = ruleForAlways("Bash", { command: "cargo add oauth2" })!;
  expect(matchesRule(rule, "Bash", { command: "cargo add oauth2" }, cwd)).toBe(true);
  expect(matchesRule(rule, "Bash", { command: "cargo add oauth2 evil" }, cwd)).toBe(false);
});

test("summarizeCall gives one readable line", () => {
  expect(summarizeCall("Bash", { command: "cargo  test\n-p auth" })).toBe("Bash: cargo test -p auth");
  expect(summarizeCall("Read", { file_path: "src/a.rs" })).toBe("Read: src/a.rs");
  expect(summarizeCall("Grep", { pattern: "fn main", path: "src" })).toBe("Grep: fn main in src");
  expect(summarizeCall("mcp__metal__spawn_agent", { role: "explorer", task: "Map auth" })).toBe("spawn_agent explorer: Map auth");
});
