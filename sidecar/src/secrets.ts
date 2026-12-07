// Secret storage for MCP servers. The macOS Keychain is the only place a secret lives on disk.
// A secret value is never put in a process's argv, a log line, an event or an error message.

export interface SecretStore {
  /** The stored value, or null when there is none. */
  get(account: string): Promise<string | null>;
  set(account: string, value: string): Promise<void>;
  /** Removing an entry that does not exist is not an error. */
  delete(account: string): Promise<void>;
}

/** Keychain account name of one secret: `<metal account>/<server>/<key>`. */
export function secretAccount(account: string, server: string, key: string): string {
  return `${account}/${server}/${key}`;
}

/** For tests and for runs without a Keychain. */
export class MemorySecretStore implements SecretStore {
  readonly entries = new Map<string, string>();
  async get(account: string) {
    return this.entries.get(account) ?? null;
  }
  async set(account: string, value: string) {
    this.entries.set(account, value);
  }
  async delete(account: string) {
    this.entries.delete(account);
  }
}

export const KEYCHAIN_SERVICE = "metal-mcp";
const SECURITY = "/usr/bin/security";
const NOT_FOUND = 44;

/**
 * Values the Keychain round trip keeps byte for byte. `security find-generic-password -w` prints
 * a value that has any non-printable or non-ASCII byte as hex, which cannot be told apart from a
 * value that really is hex, so such values are refused instead of stored.
 */
export function checkSecretValue(value: string): void {
  if (!/^[\x20-\x7e]+$/.test(value)) throw new Error("a secret value must be one line of printable ASCII characters");
}

/** One argument for `security -i`: double quotes, with backslash and double quote escaped. */
export function securityQuote(s: string): string {
  return `"${s.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

async function run(args: string[], stdin?: string): Promise<{ code: number; out: string; err: string }> {
  const p = Bun.spawn([SECURITY, ...args], { stdin: stdin === undefined ? "ignore" : "pipe", stdout: "pipe", stderr: "pipe" });
  if (stdin !== undefined) {
    p.stdin!.write(stdin);
    p.stdin!.end();
  }
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  return { code, out, err };
}

/** macOS generic passwords, service "metal-mcp". */
export class KeychainSecretStore implements SecretStore {
  async get(account: string): Promise<string | null> {
    const r = await run(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", account, "-w"]);
    if (r.code === NOT_FOUND) return null;
    if (r.code !== 0) throw new Error(`Keychain read failed (security exit ${r.code})`);
    return r.out.replace(/\r?\n$/, "");
  }

  async set(account: string, value: string): Promise<void> {
    checkSecretValue(value);
    // The command, with the value in it, goes in on stdin: `security -i` is the only argv.
    const line = `add-generic-password -U -s ${securityQuote(KEYCHAIN_SERVICE)} -a ${securityQuote(account)} -w ${securityQuote(value)}\n`;
    const r = await run(["-i"], line);
    // The error text of `security` can echo the command line, so it is not passed on.
    if (r.code !== 0) throw new Error(`Keychain write failed (security exit ${r.code})`);
  }

  async delete(account: string): Promise<void> {
    const r = await run(["delete-generic-password", "-s", KEYCHAIN_SERVICE, "-a", account]);
    if (r.code !== 0 && r.code !== NOT_FOUND) throw new Error(`Keychain delete failed (security exit ${r.code})`);
  }
}
