import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadRoles } from "../src/roles";
import { hasNoLiveOperator, isPreApproved, matchesRule, ruleForAlways, splitSegments, summarizeCall, withoutOwnC } from "../src/permissions";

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

describe("quotes", () => {
  const commit = "Bash(git commit *)";
  const ok = (command: string) => matchesRule(commit, "Bash", { command }, cwd);

  test("characters inside quotes are literal, so the commit with an e-mail address is pre-approved", () => {
    expect(ok('git commit -m "Add notes.txt" -m "Co-Authored-By: Claude Haiku 5.5 <noreply@anthropic.com>"')).toBe(true);
    expect(ok("git commit -m 'a | b; c & d > e < f $(not run) `not run`'")).toBe(true);
    expect(ok('git commit -m "a | b; c & d > e"')).toBe(true);
    expect(ok('git commit -m "say \\"hi\\" and \\$(not run)"')).toBe(true);
    expect(ok('git commit -m "two\nlines"')).toBe(true);
  });

  test("operators outside quotes, substitution inside double quotes and unterminated quotes are not", () => {
    for (const command of [
      'git commit -m "x" > /etc/passwd',
      'git commit -m "x" < /etc/passwd',
      'git commit -m "$(rm -rf .)"',
      'git commit -m "`rm -rf .`"',
      'git commit -m "${HOME}"',
      'git commit -m "a" ; rm -rf .',
      'git commit -m "a" && rm -rf .',
      'git commit -m "a" | sh',
      'git commit -m "a"\nrm -rf .',
      'git commit -m "unterminated',
      "git commit -m 'unterminated",
      'git commit -m "a" "b',
      "git commit -m 'a' ; rm -rf . '",
      "git commit -m \\'a; rm -rf .\\'",
      "git commit -m $'a\\'; rm -rf .; echo \\''",
    ]) {
      expect(ok(command), command).toBe(false);
    }
  });

  test("hasNoLiveOperator", () => {
    expect(hasNoLiveOperator("git log")).toBe(true);
    expect(hasNoLiveOperator("echo '$(x)'")).toBe(true);
    expect(hasNoLiveOperator('echo "$(x)"')).toBe(false);
    expect(hasNoLiveOperator("echo '")).toBe(false);
  });
});

describe("git -C inside the working folder", () => {
  const rules = ["Bash(git status)", "Bash(git log *)", "Bash(git worktree list)"];
  const ok = (command: string, dir = cwd) => isPreApproved(rules, "Bash", { command }, dir);

  test("the working folder and folders inside it match as if there were no -C", () => {
    expect(ok("git -C /work/project status")).toBe(true);
    expect(ok("git -C /work/project/ log --oneline -3")).toBe(true);
    expect(ok("git -C /work/project/sub/dir log -1")).toBe(true);
    expect(ok("git -C . status")).toBe(true);
    expect(ok("git -C sub log -1")).toBe(true);
    expect(ok('git -C "/work/project/a b" log -1')).toBe(true);
    expect(ok("git -C '/work/project' worktree list")).toBe(true);
  });

  test("any other path is not normalised, and the rules still apply to the rest", () => {
    expect(ok("git -C /work/other status")).toBe(false);
    expect(ok("git -C /work/project-two status")).toBe(false);
    expect(ok("git -C /work/project/../other status")).toBe(false);
    expect(ok("git -C .. log -1")).toBe(false);
    expect(ok("git -C $HOME status")).toBe(false);
    expect(ok("git -C ~/x status")).toBe(false);
    expect(ok("git -C /work/project/* status")).toBe(false);
    expect(ok("git -C /work/project -C /work/other status")).toBe(false);
    expect(ok("git -C /work/project push")).toBe(false);
    expect(ok("git -C /work/project status; rm -rf .")).toBe(false);
    expect(ok("git -C /work/project")).toBe(false);
    expect(ok("git -C /work/project status")).toBe(true);
    // The Tester's own folder is a worktree: the project's main folder is outside it.
    expect(ok("git -C /work/project status", "/work/project/.metal/worktrees/run-1-developer-1")).toBe(false);
    expect(ok("git -C /work/project/.metal/worktrees/run-1-developer-1 status", "/work/project/.metal/worktrees/run-1-developer-1")).toBe(true);
  });

  test("a symlink inside the folder that leads out is not inside", () => {
    const base = mkdtempSync(join(tmpdir(), "metal-perm-"));
    mkdirSync(join(base, "own"));
    mkdirSync(join(base, "elsewhere"));
    symlinkSync(join(base, "elsewhere"), join(base, "own", "link"));
    expect(withoutOwnC(`git -C ${join(base, "own", "link")} status`, join(base, "own"))).toBeNull();
    expect(withoutOwnC(`git -C ${join(base, "own")} status`, join(base, "own"))).toBe("git status");
  });
});

describe("read-only rules of the default roles", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  test("tester, reviewer and developer have cat, head, tail, od, git rev-list and git worktree list", () => {
    for (const name of ["tester", "reviewer", "developer"]) {
      const rules = roles.get(name)!.allowedTools;
      for (const command of ["cat notes.txt", "head -n 5 a.txt", "tail -20 a.txt", "od -c notes.txt", "git rev-list --count main..HEAD", "git worktree list"]) {
        expect(isPreApproved(rules, "Bash", { command }, cwd), `${name}: ${command}`).toBe(true);
      }
      expect(isPreApproved(rules, "Bash", { command: "git worktree add x" }, cwd), name).toBe(false);
      expect(isPreApproved(rules, "Bash", { command: "git -C /work/project git branch --show-current" }, cwd), name).toBe(false);
      expect(isPreApproved(rules, "Bash", { command: "git -C /work/project branch --show-current" }, cwd), name).toBe(true);
    }
  });

  test("every role can run git ls-files, pwd, stat and file in the folder, but not outside it", () => {
    for (const name of ["developer", "tester", "reviewer", "explorer"]) {
      const rules = roles.get(name)!.allowedTools;
      for (const command of ["git ls-files", "git ls-files src", "pwd", "stat a.txt", "stat -c %s a.txt", "file a.txt", "file -b a.txt"]) {
        expect(isPreApproved(rules, "Bash", { command }, cwd), `${name}: ${command}`).toBe(true);
      }
      for (const command of ["stat /etc/hosts", "stat ../x", "stat ~/x", "file /etc/hosts", "file ../x", "file -f list.txt", "grep foo a.txt", "rg foo", "find . -name a"]) {
        expect(isPreApproved(rules, "Bash", { command }, cwd), `${name}: ${command}`).toBe(false);
      }
    }
  });

  test("explorer reads files and shows commits; reviewer and explorer have git blame", () => {
    const explorer = roles.get("explorer")!.allowedTools;
    for (const command of ["cat a.txt", "head -n 5 a.txt", "tail a.txt", "git show", "git show HEAD~1", "git blame src/a.ts"]) expect(isPreApproved(explorer, "Bash", { command }, cwd), command).toBe(true);
    expect(isPreApproved(explorer, "Bash", { command: "cat /etc/hosts" }, cwd)).toBe(false);
    expect(isPreApproved(roles.get("reviewer")!.allowedTools, "Bash", { command: "git blame src/a.ts" }, cwd)).toBe(true);
  });

  test("developer and tester run the project's own build tools; reviewer and explorer do not", () => {
    const commands = ["make", "make test", "uv run pytest", "node x.js", "bun run build", "bunx tsc --noEmit", "npm run lint", "pnpm test", "pnpm test --watch=false", "pnpm run build", "yarn test", "yarn run build", "swift build", "swift test --filter A", "git blame a.ts", "which node"];
    for (const name of ["developer", "tester"]) {
      for (const command of commands) expect(isPreApproved(roles.get(name)!.allowedTools, "Bash", { command }, cwd), `${name}: ${command}`).toBe(true);
    }
    for (const name of ["reviewer", "explorer"]) {
      for (const command of ["make", "node x.js", "bun run build", "swift test"]) expect(isPreApproved(roles.get(name)!.allowedTools, "Bash", { command }, cwd), `${name}: ${command}`).toBe(false);
    }
  });
});

describe("python is pre-approved for developer and tester only", () => {
  const roles = loadRoles(null, { global: "/nonexistent" });
  const ok = (role: string, command: string) => isPreApproved(roles.get(role)!.allowedTools, "Bash", { command }, cwd);

  test("python3 and python with any arguments, including -c and -m", () => {
    for (const role of ["developer", "tester"]) {
      for (const command of ['python3 -c "import app; print(app.f(2))"', "python3 -m pytest -q", "python3 script.py --flag 1", "python -m unittest", "python x.py"]) {
        expect(ok(role, command), `${role}: ${command}`).toBe(true);
      }
    }
  });

  test("the semicolon inside quotes is not an operator, but a live one is", () => {
    expect(hasNoLiveOperator('python3 -c "import app; print(app.f(2))"')).toBe(true);
    expect(hasNoLiveOperator("python3 -c 'a; b'")).toBe(true);
    expect(hasNoLiveOperator("python3 -c import app; rm x")).toBe(false);
  });

  test("compound commands with an unapproved segment, and rm, still go to the inbox", () => {
    for (const role of ["developer", "tester"]) {
      for (const command of ["python3 x.py && rm -rf /", "python3 x.py; rm -rf /", "python3 x.py | tee out", "python3 x.py > out.txt", "python3 -c \"$(whoami)\"", "rm -rf __pycache__", "pythonx evil"]) {
        expect(ok(role, command), `${role}: ${command}`).toBe(false);
      }
    }
  });

  test("reviewer is asked", () => {
    expect(ok("reviewer", 'python3 -c "import app; print(app.f(2))"')).toBe(false);
    expect(ok("reviewer", "python3 x.py")).toBe(false);
  });
});

describe("file readers stay inside the working folder", () => {
  const rules = ["Bash(cat *)", "Bash(head *)", "Bash(tail *)", "Bash(od *)", "Bash(wc *)", "Bash(ls)", "Bash(ls *)", "Bash(git status)", "Bash(stat *)", "Bash(file *)"];
  const ok = (command: string, dir = cwd) => isPreApproved(rules, "Bash", { command }, dir);

  test("paths in the folder are approved", () => {
    for (const command of [
      "cat notes.txt",
      "cat ./a/b.txt",
      "cat /work/project/a.txt",
      "cat 'with space.txt'",
      "head -n 5 notes.txt",
      "tail -c 10 notes.txt",
      "od -c notes.txt",
      "od -A x -t x1 -N 16 -j 4 notes.txt",
      "ls",
      "ls -la src",
      "ls -la",
      "wc -l a.txt b.txt",
      "cat -",
      "cat -- notes.txt",
      "stat notes.txt",
      "stat -c %s notes.txt",
      "stat -f %z notes.txt",
      "stat /work/project/a.txt",
      "file notes.txt",
      "file -b --mime-type notes.txt",
      "file -e soft notes.txt",
      "file /work/project/a.txt",
    ]) {
      expect(ok(command), command).toBe(true);
    }
  });

  test("paths outside, variables, tildes and globs are not", () => {
    for (const command of [
      "cat /etc/hosts",
      "cat ../x",
      "cat src/../../x",
      "cat ~/.ssh/id_rsa",
      "head -n 5 /etc/passwd",
      "tail -n 5 notes.txt /etc/passwd",
      "ls /",
      "ls -la /work",
      "cat $HOME/x",
      "cat *.pem",
      "cat notes.?",
      "cat [a]*",
      "cat {a,/etc/hosts}",
      'cat "/etc/hosts"',
      "cat a\\ b",
      "cat -- /etc/hosts",
      "wc --files0-from=list.txt",
      "od -c /etc/hosts",
      "cat /work/project-two/a",
      "stat /etc/hosts",
      "stat ../x",
      "stat ~/x",
      "stat -c %s /etc/hosts",
      "stat -f %z /etc/hosts",
      "stat -f /etc/hosts",
      "stat $HOME/x",
      "stat *.pem",
      "file /etc/hosts",
      "file ../x",
      "file ~/x",
      "file -b /etc/hosts",
      "file -f list.txt",
      "file -bf list.txt",
      "file --files-from=list.txt",
      "file --files-from list.txt",
      "file -m magic.mgc a.txt",
      "file -mmagic.mgc a.txt",
      "file --magic-file=magic a.txt",
    ]) {
      expect(ok(command), command).toBe(false);
    }
  });

  test("other commands are not looked at, and explicit rules for them still work", () => {
    expect(ok("git status")).toBe(true);
    expect(ruleForAlways("Bash", { command: "cat /etc/hosts" })).toBe("Bash(cat /etc/hosts)");
  });

  test("in a worktree the project's main folder is outside", () => {
    const wt = "/work/project/.metal/worktrees/run-1-developer-1";
    expect(ok("cat /work/project/a.txt", wt)).toBe(false);
    expect(ok("ls /work/project", wt)).toBe(false);
    expect(ok("cat a.txt", wt)).toBe(true);
    expect(ok(`cat ${wt}/a.txt`, wt)).toBe(true);
  });

  test("symlinks that lead out are not inside, whether or not the target exists", () => {
    const base = realpathSync(mkdtempSync(join(tmpdir(), "metal-readers-")));
    const own = join(base, "own");
    mkdirSync(own);
    mkdirSync(join(base, "elsewhere"));
    writeFileSync(join(base, "elsewhere", "secret.txt"), "x");
    writeFileSync(join(own, "fine.txt"), "x");
    symlinkSync(join(base, "elsewhere"), join(own, "link"));
    symlinkSync(join(base, "elsewhere", "secret.txt"), join(own, "file-link"));
    expect(ok("cat fine.txt", own)).toBe(true);
    expect(ok("cat new.txt", own)).toBe(true);
    expect(ok("cat link/secret.txt", own)).toBe(false);
    expect(ok("cat link/missing.txt", own)).toBe(false);
    expect(ok("ls link", own)).toBe(false);
    expect(ok("cat file-link", own)).toBe(false);
    expect(ok("cat link/../fine.txt", own)).toBe(false);
  });
});

describe("compound commands of pre-approved segments", () => {
  const rules = ["Bash(git status)", "Bash(git status *)", "Bash(git log *)", "Bash(git commit *)", "Bash(cat *)", "Bash(ls)", "Bash(ls *)", "Bash(cargo test)", "Bash(cargo test *)", "Bash(python3 *)"];
  const ok = (command: string, dir = cwd) => isPreApproved(rules, "Bash", { command }, dir);

  test("splitSegments cuts at ; and && outside quotes only", () => {
    expect(splitSegments("ls")).toEqual(["ls"]);
    expect(splitSegments("  ls -la  ")).toEqual(["ls -la"]);
    expect(splitSegments("ls; git status")).toEqual(["ls", "git status"]);
    expect(splitSegments("ls&&git status &&  cat a")).toEqual(["ls", "git status", "cat a"]);
    expect(splitSegments("a ; b && c")).toEqual(["a", "b", "c"]);
    expect(splitSegments('git commit -m "a; b"')).toEqual(['git commit -m "a; b"']);
    expect(splitSegments("git commit -m 'a && b'; ls")).toEqual(["git commit -m 'a && b'", "ls"]);
    expect(splitSegments('echo "a \\" ; b" && ls')).toEqual(['echo "a \\" ; b"', "ls"]);
  });

  test("splitSegments is null for anything else that is live, and for empty segments", () => {
    for (const command of ["a | b", "a || b", "a & b", "a &", "a &&& b", "a > f", "a < f", "a\nb", "a `b`", "a $(b)", "a ${b}", "a $'b'", 'a "$(b)"', 'a "`b`"', "a 'b", 'a "b', "a;", "a;;b", "; a", "&& a", "a &&", "a && ; b", "a \\; b", "", "  ", "a 2>&1"]) {
      expect(splitSegments(command), command).toBeNull();
    }
  });

  test("segments that are each pre-approved pass, each by its own rule", () => {
    for (const command of ["git status && cargo test", "git status; ls -la", "ls && git log --oneline -3 && cat a.txt", "git status;git log -1", "cat a.txt && python3 x.py; cargo test --all"]) {
      expect(ok(command), command).toBe(true);
    }
  });

  test("a segment that is not pre-approved fails the whole command", () => {
    for (const command of ["git status && rm -rf x", "rm x; git status", "git status; git push", "ls && cargo build", "git status && git log -1 && curl x"]) {
      expect(ok(command), command).toBe(false);
    }
  });

  test("pipes, ||, &, redirects, newlines, substitution and empty segments never pass", () => {
    for (const command of [
      "git status | cat",
      "git status || ls",
      "git status & ls",
      "git status &",
      "git status && ls > out.txt",
      "git status; ls 2>&1",
      "git status\nls",
      "git status && cat $(whoami)",
      "git status && cat `whoami`",
      "git status && cat ${HOME}",
      "git status;",
      "git status;; ls",
      "git status && ",
      "git status && ls <<< x",
    ]) {
      expect(ok(command), command).toBe(false);
    }
  });

  test("a segment that changes what the others mean never passes, even with a matching rule", () => {
    const wide = [...rules, "Bash(cd *)", "Bash(export *)", "Bash(source *)", "Bash(eval *)", "Bash(exec *)", "Bash(. *)", "Bash(FOO=* *)", "Bash(pushd *)", "Bash(popd)"];
    for (const command of ["cd /tmp && ls", "ls && cd /tmp", "cd sub; ls", "export PATH=/x; ls", "ls; source env.sh", "eval ls && ls", "exec ls; ls", ". ./env.sh; ls", "FOO=1 ls && ls", "ls; FOO=1 git status", "pushd x && ls", "ls && popd"]) {
      expect(isPreApproved(wide, "Bash", { command }, cwd), command).toBe(false);
    }
  });

  test("quotes: a ; or && inside quotes is not a separator", () => {
    expect(ok('git commit -m "a; b"')).toBe(true);
    expect(ok("git commit -m 'a && b'")).toBe(true);
    expect(ok('git commit -m "fix a; b" && git status')).toBe(true);
    expect(ok('git commit -m "a; rm -rf x"')).toBe(true); // one segment: the rule covers the message
    expect(ok('git status && git commit -m "a" ; rm x')).toBe(false);
    expect(ok('git commit -m "a && b')).toBe(false); // unterminated
    expect(ok('python3 -c "import app; print(1)" && ls')).toBe(true);
  });

  test("a single command behaves as before", () => {
    expect(ok("git status")).toBe(true);
    expect(ok("git status | cat")).toBe(false);
    expect(ok("git status;")).toBe(false);
    expect(isPreApproved(rules, "Read", { file_path: "a" }, cwd)).toBe(false);
    expect(isPreApproved(["Read"], "Read", { file_path: "a" }, cwd)).toBe(true);
    expect(isPreApproved(["Bash"], "Bash", { command: "ls && ls" }, cwd)).toBe(false);
  });

  test("path-checked readers are checked in every segment", () => {
    expect(ok("cat a.txt && cat b.txt")).toBe(true);
    expect(ok("git status && cat /etc/hosts")).toBe(false);
    expect(ok("cat a.txt; cat ../secret")).toBe(false);
    expect(ok("ls && cat ~/.ssh/id_rsa")).toBe(false);
    expect(ok("cat /etc/hosts; git status")).toBe(false);
  });

  test("git -C into the own folder works in a segment, another folder does not", () => {
    expect(ok("git -C /work/project status && git -C sub log -1")).toBe(true);
    expect(ok("ls; git -C /work/project log -1")).toBe(true);
    expect(ok("git status && git -C /work/other log -1")).toBe(false);
  });
});
