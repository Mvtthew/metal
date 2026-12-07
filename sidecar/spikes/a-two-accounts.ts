// Spike A: two concurrent query() sessions in one Bun process, one per config dir.
// Prints field names and non-identifying values only. Identity fields are compared
// in-process and only the boolean outcome is printed.
import { query, type AccountInfo } from "@anthropic-ai/claude-agent-sdk";
import { type Account, baseOptions, log, observe } from "./common";

type Outcome = {
  account: Account;
  initApiKeySource?: string;
  info?: AccountInfo;
  answer?: string;
  resultSubtype?: string;
};

async function run(account: Account): Promise<Outcome> {
  const out: Outcome = { account };
  const q = query({
    prompt: "Reply with the single word: pong",
    options: baseOptions(account, { maxTurns: 1 }),
  });
  try {
    // accountInfo() is a control request; resolves once the CLI has initialised.
    const infoP = q.accountInfo().then((i) => {
      out.info = i;
      if (i.apiKeySource && i.apiKeySource !== "none") {
        log(account, `STOP: accountInfo.apiKeySource=${i.apiKeySource}`);
        q.close();
      }
    });
    for await (const m of q) {
      const line = observe(account, "A", m);
      if (m.type === "system" && (m as any).subtype === "init") out.initApiKeySource = (m as any).apiKeySource;
      if (m.type === "result") {
        out.resultSubtype = (m as any).subtype;
        out.answer = String((m as any).result ?? "").slice(0, 40);
      }
      log(account, line);
    }
    await infoP;
  } catch (e) {
    log(account, "ERROR", (e as Error).message);
    q.close();
  }
  return out;
}

const [p, w] = await Promise.all([run("personal"), run("work")]);

for (const o of [p, w]) {
  const i = o.info ?? {};
  console.log(
    JSON.stringify({
      account: o.account,
      init_apiKeySource: o.initApiKeySource,
      accountInfo_fields_present: Object.keys(i).sort(),
      apiKeySource: i.apiKeySource,
      tokenSource: i.tokenSource,
      subscriptionType: i.subscriptionType,
      apiProvider: i.apiProvider,
      email_present: typeof i.email === "string" && i.email.length > 0,
      organization_present: typeof i.organization === "string" && i.organization.length > 0,
      answer: o.answer,
      result: o.resultSubtype,
    }),
  );
}
console.log(
  JSON.stringify({
    emails_differ: !!p.info?.email && !!w.info?.email && p.info.email !== w.info.email,
    organizations_differ: p.info?.organization !== w.info?.organization,
    subscriptionTypes_differ: p.info?.subscriptionType !== w.info?.subscriptionType,
  }),
);
