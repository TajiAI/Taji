#!/usr/bin/env bun
// taji-link: the terminal door a secret goes into Taji through, beside the link
// sheet `ui_open` opens in Taji's window. The user types the values with hidden input, and it
// posts them to the wire on 127.0.0.1:$TAJI_WIRE — so a key, a token or the
// vault password never passes through a coding agent. A wire client like the
// bridge; it holds nothing.
//
//   taji-link [alpaca-paper | tradestation-sim | databento | massive | alpaca-live
//             | robinhood-agentic | robinhood-web | ibkr-paper | ibkr-live | schwab
//             | tradovate-demo | tradovate-live | whatsapp | remote | openai | gemini | alias | approve <handle> on|off]
//
// Bare in a terminal it is the whole of setup: it boots Taji if nothing answers
// the port, seals a new vault under a password typed twice or unlocks a locked
// one, then offers the forms as a numbered menu until the user picks `0`.
// Every form boots Taji first the same way. Nothing goes out until what answers
// proves it holds `wire-token` (`Wire.prove`), asked again before each secret.
// A form that signs in (tradestation-sim) takes the user's own API key and
// secret, hidden, then prints a URL, opens the browser, and the venue redirects
// the code straight into Taji.
// `robinhood-agentic` is Robinhood's official agent account and takes no
// field either: Taji itself runs the OAuth grant behind one verb, so this form
// posts the venue's word and blocks for the consent screen, as the link
// sheet's Connect and the agent's `commit` of `link/venue/start` do.
// A data form (databento, massive) seals a bars provider's key and links no venue.
// `robinhood-web` is a data form with no field: it opens the user's own Chrome
// on Robinhood's login and takes the token pair off the page's own
// `oauth2/token` exchange, so the password and the MFA stay between the user
// and Robinhood. It reads market data alone, never an order or an account.
// `alpaca-live` seals a funded account's key under its own record and mints its
// account row.
// `ibkr-paper` and `ibkr-live` take no field: Taji finds the IB Gateway running
// on this machine, whose login lists the accounts, and a paper form on a funded
// login is refused `env`. Running `ibkr-live` is the user's yes to a live link.
// `schwab` signs in as tradestation-sim does, on the user's own Trader API app:
// its key and secret hidden, then the callback registered with the app,
// visible; every account is live, and the sign-in lasts 7 days, so the same
// form runs again before then, offering the sealed key, secret and callback so
// nothing is retyped. While it waits, a hidden prompt takes the address bar's
// URL for when the page after the sign-in never loads.
// `tradovate-demo` and `tradovate-live` take the user's Tradovate login and API
// key (cid, secret), all hidden: Taji logs in and lists the accounts before it
// seals them, and a refused login is Tradovate's own words.
// `whatsapp` links the WhatsApp channel: the kernel shows the QR here as it does in
// the window, scanned from the phone's Linked Devices. It needs a real terminal,
// takes no secret, and is not in the menu.
// `remote` opens Remote Control's setup (the `tailscale` form) in Taji's window, as `ui_open`
// does, and exits: pairing the phone is by hand at the Mac, so this mints no code and posts nothing.
// It is in the menu.
// `openai` and `gemini` seal a voice provider's API key, hidden; not in the menu.
// `alias` renames a linked account to the user's own word for it; it takes no
// secret and is in the menu beside the credential forms.
// `approve <handle> on|off` lets Taji route an order that names no account to
// a live row, or stops it; paper rows are always approved.
//
// With a form it runs that one form and stops. When stdin is not a terminal
// there is no menu: one line per field in the order a terminal asks, and bare
// it opens a locked vault or prints what is linked — the scripts drive it so.
import { createInterface } from "node:readline";
import type { components } from "@taji/wire";
import QRCode from "qrcode";
import { boot } from "./boot";
import { type Answer, NotListening, openWindow, type Wire, wire, wirePort, wireToken } from "./wire";

/** How long the sign-in waits on the browser, and how often it reads the kernel meanwhile. */
const SIGNIN_WAIT_MS = 10 * 60_000;
const SIGNIN_POLL_MS = 2000;

// An `oauth` form posts the user's own app key and secret, and the browser gives
// the code to Taji's own listener. An `agentic` form posts only the venue's
// word: Taji runs the whole grant itself and answers when it is sealed. A
// `gateway` form posts the env alone: Taji finds the user's own Gateway. A
// `login` form posts the venue's login and API key; Taji logs in.
export type Credential =
  | { venue: string; env: "paper" | "live"; fields: ["API key", "API secret"] }
  | { venue: string; env: "paper" | "live"; method: "gateway"; fields: [] }
  | { venue: string; env: "paper" | "live"; method: "login"; fields: typeof LOGIN }
  | { venue: string; method: "oauth"; fields: ["API key", "API secret"]; callback?: true; live?: true }
  | { venue: string; method: "agentic"; env: "live"; fields: [] }
  | { provider: string; method: "data"; fields: ["API key"] }
  | { provider: string; method: "chrome"; fields: [] };

/** A login form's fields, in the order a terminal asks and the body names them. */
const LOGIN = ["Username", "Password", "API key id (cid)", "API secret"] as const;

export const FORMS: Record<string, Credential> = {
  "alpaca-paper": { venue: "alpaca", env: "paper", fields: ["API key", "API secret"] },
  "tradestation-sim": { venue: "tradestation", method: "oauth", fields: ["API key", "API secret"] },
  databento: { provider: "databento", method: "data", fields: ["API key"] },
  massive: { provider: "massive", method: "data", fields: ["API key"] },
  "alpaca-live": { venue: "alpaca", env: "live", fields: ["API key", "API secret"] },
  // Live only: the venue has no paper account.
  "robinhood-agentic": { venue: "robinhood-agentic", method: "agentic", env: "live", fields: [] },
  "robinhood-web": { provider: "robinhood-web", method: "chrome", fields: [] },
  "ibkr-paper": { venue: "ibkr", env: "paper", method: "gateway", fields: [] },
  "ibkr-live": { venue: "ibkr", env: "live", method: "gateway", fields: [] },
  // Live only: Schwab has no paper.
  schwab: { venue: "schwab", method: "oauth", fields: ["API key", "API secret"], callback: true, live: true },
  "tradovate-demo": { venue: "tradovate", env: "paper", method: "login", fields: LOGIN },
  "tradovate-live": { venue: "tradovate", env: "live", method: "login", fields: LOGIN },
};

/** Schwab's callback when the user types none: the common registration. */
const SCHWAB_CALLBACK = "https://127.0.0.1:8182";

/** The form that renames a row: no credential, so it carries no fields. */
const ALIAS = "alias";

/** The form that opens Remote Control's setup in the window: the kernel's `tailscale` form. */
const REMOTE = "remote";

/** The form that links the WhatsApp channel: a QR scan, no credential. */
const WHATSAPP = "whatsapp";

/** The voice providers' forms, each by the name its success line says. */
const VOICES: Record<string, string> = { openai: "OpenAI", gemini: "Gemini" };

const USAGE = `usage: taji-link [${Object.keys(FORMS).join(" | ")} | ${WHATSAPP} | ${REMOTE} | ${Object.keys(VOICES).join(" | ")} | ${ALIAS} | approve <handle> on|off]`;

/** One account row, as `link.accounts` answers it. */
export type Account = components["schemas"]["LinkedAccount"];

/** An account in one line: what the venue calls it, then its last four. */
const accountLine = (row: Account) => [row.kind, row.tail].filter(Boolean).join(" ") || row.arm;

/** The `link` node's body, as `entitlements/link.rs` writes it. */
export type Link = components["schemas"]["Link"];

// Bun's console.error paints a string red under FORCE_COLOR even into a pipe; taji-link's lines are plain text.
function warn(line: string): void {
  process.stderr.write(`${line}\n`);
}

class Exit extends Error {
  constructor(
    readonly code: number,
    message = "",
  ) {
    super(message);
  }
}

let lines: AsyncIterator<string> | undefined;

/** One piped line, in the order a terminal would ask for it. */
async function piped(label: string): Promise<string> {
  lines ??= createInterface({ input: process.stdin })[Symbol.asyncIterator]();
  const next = await lines.next();
  if (next.done) throw new Exit(130, `no input for ${label}`);
  return next.value;
}

/** One visible field, which echoes; `fallback` accepts a blank line. */
async function typed(label: string, fallback = ""): Promise<string> {
  if (!process.stdin.isTTY) return (await piped(label)).trim() || fallback;
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  process.stdout.write(`${label} `);
  try {
    for await (const line of rl) return line.trim() || fallback;
    return fallback;
  } finally {
    rl.close();
  }
}

/** One field. Its value is never written anywhere: a terminal sees one `•` per character. */
async function ask(label: string): Promise<string> {
  if (!process.stdin.isTTY) return await piped(label);
  return await hidden(label).value;
}

/** [`ask`] in a TTY, stoppable: `cancel` leaves the terminal as it found it. */
function hidden(label: string, interrupt: () => void = () => process.exit(130)): { value: Promise<string>; cancel: () => void } {
  // Echo off before the prompt invites typing: a key pasted the moment it shows would otherwise echo in clear.
  process.stdin.setRawMode(true);
  process.stdin.setEncoding("utf8");
  process.stdin.resume();
  process.stdout.write(`${label} `);
  let done = () => {};
  const value = new Promise<string>((resolve) => {
    let value = "";
    done = () => {
      process.stdin.off("data", typed);
      process.stdin.setRawMode(false);
      process.stdin.pause();
      process.stdout.write("\n");
      done = () => {};
    };
    const typed = (chunk: string) => {
      for (const char of chunk) {
        if (char === "\r" || char === "\n") {
          done();
          resolve(value);
          return;
        }
        // Esc or Ctrl-C: out before anything more is posted.
        if (char === "\u001b" || char === "\u0003") {
          done();
          interrupt();
          return;
        }
        if (char === "\u007f" || char === "\b") {
          if (value.length > 0) {
            value = value.slice(0, -1);
            process.stdout.write("\b \b");
          }
        } else if (char >= " ") {
          value += char;
          process.stdout.write("•");
        }
      }
    };
    process.stdin.on("data", typed);
  });
  return { value, cancel: () => done() };
}

/**
 * While a Schwab sign-in waits: the address bar's URL, hidden, for when the
 * page after the sign-in never loaded. The kernel checks it as its loopback
 * would, and the sign-in's own call answers the verdict.
 */
async function pasteWhile(taji: Wire, settled: Promise<void>): Promise<void> {
  if (!process.stdin.isTTY) return;
  const interrupt = () => void taji.verb("link/venue", "cancel", {}).finally(() => process.exit(130));
  for (;;) {
    const field = hidden("If the page after signing in never loads, paste its address here (hidden), or wait:", interrupt);
    const url = await Promise.race([field.value, settled.then(() => null)]);
    if (url === null) return field.cancel();
    if (url.trim() === "") continue;
    const answer = await proven(taji, "link/venue", "redirect", { url });
    if (answer.status === 200) return console.log("✓ code handed to the sign-in");
    const err = (answer.body as { error?: unknown } | null)?.error;
    if (err === "idle") return;
    console.log(
      err === "denied"
        ? "That address is not this sign-in's, or it was refused: sign in from the page Taji opened."
        : "That address carries no code: copy the whole address bar after signing in.",
    );
  }
}

/** A post carrying a secret, sent only once the listener proves it is this Taji: it may have quit while the user typed. */
async function proven(taji: Wire, node: string, verb: string, body: unknown): Promise<Answer> {
  await taji.prove();
  return taji.verb(node, verb, body);
}

/** The wire's refusal code and reason, never the body posted. */
function refused(verb: string, answer: Answer): Exit {
  const { error, reason } = (answer.body ?? {}) as { error?: unknown; reason?: unknown };
  const word = error ?? JSON.stringify(answer.body);
  return new Exit(1, `${verb}: ${String(word)}${typeof reason === "string" ? `: ${reason}` : ""}`);
}

async function readLink(taji: Wire): Promise<Link> {
  const answer = await taji.read("link");
  if (answer.status !== 200) throw refused("link", answer);
  return answer.body as Link;
}

/** A locked vault opened with the typed password; `wrong_password` asks again, three times at most. */
async function unlock(taji: Wire): Promise<void> {
  for (let tries = 1; ; tries++) {
    const answer = await proven(taji, "link/vault", "unlock", { password: await ask("Vault") });
    if (answer.status === 200) return;
    if ((answer.body as { error?: unknown })?.error !== "wrong_password") throw refused("unlock", answer);
    if (tries === 3) throw new Exit(1, "Wrong password three times. The vault stays locked.");
    warn("wrong password");
  }
}

/** The `link` node once no row reads `connecting`, a minute at most. */
async function settled(taji: Wire): Promise<Link> {
  for (let polls = 240; ; polls--) {
    const link = await readLink(taji);
    const connecting = (link.accounts ?? []).filter((row) => row.state === "connecting");
    if (connecting.length === 0) return link;
    if (polls === 0) throw new Exit(1, `still connecting: ${connecting.map((row) => row.id).join(", ")}`);
    await Bun.sleep(250);
  }
}

/**
 * A new vault, sealed under a password typed twice, in one verb. The device slot is the window's to add
 * (Connections → Vault).
 */
async function seal(taji: Wire): Promise<void> {
  let password = await ask("Vault");
  while (password === "" || password !== (await ask("Again"))) {
    warn(password === "" ? "the password is empty" : "the two do not match");
    password = await ask("Vault");
  }
  const minted = await proven(taji, "link/vault", "mint", { password });
  if (minted.status !== 200) throw refused("mint", minted);
}

/** Whether the credential this form asked for is on the `link` node. */
function holds(link: Link, credential: Credential): boolean {
  // A held key is the provider's own object, never a boolean: an unknown tier
  // is `{tier: null}`, and only no key at all is `null`.
  if ("provider" in credential) return link.data?.[credential.provider] != null;
  const venue = link.venues?.[credential.venue];
  // A key form's own env record, so a paper link is never a live one's success.
  if ("env" in credential) return venue?.sealed?.[credential.env] === true;
  return venue != null;
}

/**
 * The vault record a venue form's link seals, as the kernel's `key_record`
 * names it, and what its verdict frames carry; a data key has none.
 */
function recordOf(credential: Credential): string | undefined {
  if ("provider" in credential) return undefined;
  const liveKey = "env" in credential && credential.env === "live" && !("method" in credential && credential.method === "agentic");
  return liveKey ? `${credential.venue}-live` : credential.venue;
}

/** A link's verdict, as the kernel answers the post once the record is sealed and its rows minted: each row as the
 * node said it then, `connecting` while the boot it started binds it, `settling` on one that boot carries bound. */
export type Verdict =
  | { ok: true; accounts: { id: string; state: string; bound: boolean; reason: string | null; settling: boolean }[]; tier?: unknown }
  | { ok: false; err: string; reason?: string };

/** `process`'s signal events, which the `bun` types alone do not declare. */
const signals = process as unknown as {
  on(event: "SIGINT", listener: () => void): void;
  off(event: "SIGINT", listener: () => void): void;
};

/**
 * Post a link and answer its verdict: the kernel blocks the call until the
 * link ends. `onUrl` hears the sign-in page once `link.linking` carries it —
 * the kernel opened it; a box with no browser needs it printed. A Ctrl-C
 * during a venue link cancels it on the kernel before exiting.
 */
export async function linked(
  taji: Wire,
  node: string,
  verb: string,
  body: unknown,
  credential: Credential,
  onUrl?: (url: string) => void,
): Promise<Verdict> {
  const record = recordOf(credential);
  const cancel = () => {
    void taji.verb("link/venue", "cancel", {}).finally(() => process.exit(130));
  };
  if (record !== undefined) signals.on("SIGINT", cancel);
  let done = false;
  try {
    const posted = proven(taji, node, verb, body).finally(() => {
      done = true;
    });
    if (onUrl && record !== undefined) {
      void (async () => {
        while (!done) {
          const read = await taji.read("link/linking").catch(() => null);
          const held = (read?.status === 200 ? read.body : null) as { record?: string; url?: string | null } | null;
          if (held?.record === record && typeof held.url === "string") return onUrl(held.url);
          await Bun.sleep(500);
        }
      })();
    }
    const answer = await posted;
    if (answer.status === 200) return { ok: true, accounts: [], ...(answer.body as object) };
    const err = (answer.body as { error?: unknown } | null)?.error;
    // A refused login: the venue's own words, never the values typed.
    if (answer.status === 409 && err === "denied") {
      return { ok: false, err, reason: String((answer.body as { reason?: unknown }).reason ?? "") };
    }
    // A ceremony that ran out answers 504 `timeout`, a venue that did not answer 502 `unreachable`.
    const ended = (answer.status === 409 && err !== "linking") || err === "timeout" || err === "unreachable" || err === "budget_unset";
    if (ended && typeof err === "string") return { ok: false, err };
    throw refused(node, answer);
  } finally {
    signals.off("SIGINT", cancel);
  }
}

function refusal(credential: Credential, err: string, reason?: string): string {
  if (err === "vault") return "The vault must be open. Run taji-link again. Nothing was linked.";
  if (err === "callback") {
    return "The callback must be https://127.0.0.1:<port> (a path may follow), exactly as registered with your app. Nothing was linked.";
  }
  if ("method" in credential && credential.method === "gateway") return gatewayRefusal(credential.env, err);
  if ("method" in credential && credential.method === "login") return loginRefusal(err, reason);
  if (err !== "invalid_key" || "provider" in credential) return "Nothing was linked.";
  const who = venueName(credential.venue);
  // A sign-in is not a typed key: there is no prefix to check, only the
  // sign-in to run again.
  if (!("env" in credential) || "method" in credential) {
    return `${who} refused the sign-in. Run taji-link again. Nothing was linked.`;
  }
  const prefix = credential.env === "live" ? "live keys start with AK" : "paper keys start with PK";
  return `${who} refused the key. Run taji-link again; ${prefix}. Nothing was linked.`;
}

/** What a login link's refusal asks the user to do. */
function loginRefusal(err: string, reason?: string): string {
  const fix: Record<string, string> = {
    denied: `Tradovate refused the login: ${reason ?? ""}`.trimEnd(),
    captcha: "Tradovate asks for a captcha, which locks API logins for an hour; try again then",
    penalized: "Tradovate is rate-limiting logins; wait a minute and run this again",
    unreachable: "Tradovate did not answer",
    no_accounts: "the login lists no active account",
  };
  return `${fix[err] ?? "Tradovate refused the link"}. Nothing was linked.`;
}

/** What a Gateway link's refusal asks the user to do. */
function gatewayRefusal(env: "paper" | "live", err: string): string {
  const fix: Record<string, string> = {
    not_running:
      "start IB Gateway and log in (it restarts daily and asks for a login on Mondays), then run this again",
    unreachable: "accept the Gateway's connection prompt or keep 127.0.0.1 under Trusted IPs, then run this again",
    client_id: "other API clients hold every client id Taji tries",
    env: `the Gateway on this env's port is logged into a ${env === "paper" ? "live" : "paper"} account; use taji-link ibkr-${env === "paper" ? "live" : "paper"}`,
    no_accounts: "the Gateway listed no account",
  };
  return `${fix[err] ?? "the Gateway refused the link"}. Nothing was linked.`;
}

/** The provider's own word, capitalised (`Alpaca`, `Databento`) — the record says which, never this file. */
const venueName = (provider: string) => provider.charAt(0).toUpperCase() + provider.slice(1);

/** One line per account this device holds — the venue's own last four included. */
function venueTick(link: Link): string[] {
  return (link.accounts ?? [])
    .filter((row) => row.arm !== "sim")
    .map((row) => `✓ ${row.alias} · ${row.tail}${row.bound ? "" : " (unbound)"}`);
}

function summary(link: Link): string {
  const rows = (link.accounts ?? []).map((row) => `${row.alias} (${row.arm})`);
  return `vault ${link.vault.state} · accounts ${rows.length > 0 ? rows.join(", ") : "none"}`;
}

/** The state beside a form in the menu: what `link` says about that credential. */
function formState(link: Link, credential: Credential): string {
  if ("provider" in credential) return holds(link, credential) ? "linked" : "not linked";
  if (!holds(link, credential)) return "";
  // The accounts that form's record brought in, so two envs of one venue read apart.
  const live = "env" in credential ? credential.env === "live" : "live" in credential;
  const rows = (link.accounts ?? []).filter((row) => row.brokerage === credential.venue && row.live === live);
  const due = link.venues?.[credential.venue]?.relink === true ? " · sign in again" : "";
  return rows.length > 0 ? `linked · ${rows.map((row) => row.tail).join(", ")}${due}` : `linked${due}`;
}

/** The numbered accounts, each by alias, then what the venue calls it. */
export function accountMenu(rows: Account[]): string {
  return rows.map((row, i) => `${i + 1}  ${row.alias}  ${accountLine(row)}`).join("\n");
}

/** Every form the menu offers: the credential ones in declaration order, then the rename and Remote Control. */
const FORM_NAMES = [...Object.keys(FORMS), ALIAS, REMOTE];

/** The numbered forms in declaration order, each with its state, and `0 done`. */
export function menu(link: Link): string {
  const width = Math.max(...FORM_NAMES.map((form) => form.length));
  const rows = Object.entries(FORMS).map(
    ([form, credential], i) => `${i + 1}  ${form.padEnd(width)}  ${formState(link, credential)}`.trimEnd(),
  );
  rows.push(`${rows.length + 1}  ${ALIAS.padEnd(width)}  rename an account`);
  rows.push(`${rows.length + 1}  ${REMOTE.padEnd(width)}  set up in Taji's window`);
  return [...rows, "0  done"].join("\n");
}

/** A typed line as a form name. `0`, an empty line, or anything else is done. */
export function choose(line: string): string | null {
  const picked = FORM_NAMES[Number(line.trim()) - 1];
  return picked ?? null;
}

/** One visible line — the menu's pick, never a secret. EOF reads as done. */
async function pick(): Promise<string> {
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  process.stdout.write("> ");
  try {
    for await (const line of rl) return line;
    return "";
  } finally {
    rl.close();
  }
}

/** Taji up: booted when nothing answers the port, and proven before its token goes out. */
async function up(taji: Wire): Promise<void> {
  try {
    await taji.prove();
  } catch (err) {
    if (!(err instanceof NotListening)) throw err;
    console.log("starting taji…");
    await boot(wireToken);
  }
}

/** The `link` node, once Taji is up. */
async function start(taji: Wire): Promise<Link> {
  await up(taji);
  return await readLink(taji);
}

/** One form, start to verdict: the fields, the vault it needs open, the ceremony, the tick. */
async function linkForm(taji: Wire, credential: Credential, state: string): Promise<void> {
  if (state === "locked") await unlock(taji);
  const values: string[] = [];
  const gateway = "method" in credential && credential.method === "gateway";
  // A Schwab sign-in already sealed signs in again on its own key, secret and
  // callback: nothing is retyped.
  const again =
    "callback" in credential &&
    holds(await readLink(taji), credential) &&
    !/^n/i.test(await typed("Sign in again with the key, secret and callback already sealed? [Y/n]", "y"));
  if (!again) for (const field of credential.fields) values.push(await ask(field));
  // The callback is no secret: it echoes, and an empty line is the common one.
  const callback =
    "callback" in credential && !again
      ? await typed(`Callback URL registered with the app [${SCHWAB_CALLBACK}]`, SCHWAB_CALLBACK)
      : undefined;
  // The vault must be open before the ceremony starts: a sign-in that cannot be
  // sealed is a browser trip spent for nothing.
  if (state === "unsealed") await seal(taji);
  // Taji's own grant blocks on the consent screen it opens, so the terminal
  // says what it is waiting on before it goes quiet for minutes.
  const agentic = "method" in credential && credential.method === "agentic";
  if (agentic) console.log("Approve Taji on Robinhood's consent screen; it opens in your browser.");
  if (gateway) console.log("Looking for IB Gateway on this machine…");

  const [first = "", second = "", third = "", fourth = ""] = values;
  let settle = () => {};
  const answered = new Promise<void>((resolve) => {
    settle = resolve;
  });
  const login = "method" in credential && credential.method === "login";
  // Chrome opens only once the vault will take what it captures, and the pair
  // goes straight into the post, never to a file. The dynamic import keeps
  // `playwright-core` off every other path.
  const chrome = "method" in credential && credential.method === "chrome";
  const pair = chrome ? await (await import("./robinhood")).robinhoodPair(console.log) : undefined;
  const verdict =
    "provider" in credential
      ? await dataLink(taji, credential, pair ?? { key: first })
      : // The one verb that runs the grant end to end — the same one the link
        // sheet's Connect and the agent's `commit` post.
        agentic
        ? await linked(taji, "link/venue", "start", { venue: credential.venue }, credential, (url) =>
            console.log(`If no browser opened:\n${url}`),
          )
        : // The sign-in: the kernel opens the page and blocks for the verdict.
          !("env" in credential)
          ? await linked(
              taji,
              "link/venue",
              "oauth",
              again
                ? { venue: credential.venue }
                : { venue: credential.venue, key: first, secret: second, ...(callback === undefined ? {} : { callback }) },
              credential,
              (url) => {
                console.log(`Sign in to ${venueName(credential.venue)} (within 5 minutes); if no browser opened:\n${url}`);
                if ("callback" in credential) {
                  console.log("On a Mac, approve the system dialog once so your browser accepts Taji's certificate on 127.0.0.1; if your browser still warns, go on past it.");
                  void pasteWhile(taji, answered);
                }
              },
            ).finally(settle)
          : await linked(
            taji,
            "link/venue",
            "link",
            gateway
              ? { venue: credential.venue, env: credential.env, ...(credential.env === "live" ? { live: true } : {}) }
              : login
                ? { venue: credential.venue, env: credential.env, name: first, password: second, cid: third, sec: fourth }
                : { venue: credential.venue, env: credential.env, key: first, secret: second },
            credential,
          );
  if (!verdict.ok) throw new Exit(1, `link: ${verdict.err}\n${refusal(credential, verdict.err, verdict.reason)}`);

  if ("provider" in credential) {
    console.log(chrome ? "✓ Robinhood web sign-in sealed in the vault" : `✓ ${venueName(credential.provider)} key sealed in the vault`);
    return;
  }
  // The 200 names its rows `connecting` while the boot it started binds them: each is printed as the node says it
  // once none connects.
  const now = await settled(taji);
  const ids = new Set(verdict.accounts.map((row) => row.id));
  for (const row of (now.accounts ?? []).filter((row) => ids.has(row.id))) {
    console.log(`✓ ${row.id}${row.bound ? "" : ` (${row.state}: ${row.reason ?? "unknown"})`}`);
  }
  if (typeof verdict.tier === "string") console.log(`✓ data tier ${verdict.tier}`);
  // A sign-in the venue bounds says when it is due again.
  const by = now.venues?.[credential.venue]?.refresh_by_utc;
  if (typeof by === "number") {
    console.log(`✓ signed in until ${new Date(by * 1000).toLocaleString()}; run taji-link ${credential.venue} again before then`);
  }
  if (gateway) {
    console.log("✓ Gateway found; its address sealed in the vault");
    return;
  }
  console.log(login ? "✓ login sealed in the vault" : "✓ keys sealed in the vault");
}

/**
 * A data key posted, with the device token beside it for `robinhood-web`; a
 * metered provider first waits on the device's data budget, which only Taji's
 * window takes, then the key is posted again.
 */
export async function dataLink(
  taji: Wire,
  credential: Credential & { provider: string },
  typed: { key: string; secret?: string },
  open = openWindow,
  budgetSet = async () => typeof (await readLink(taji)).data_budget === "string",
  sleep = () => Bun.sleep(SIGNIN_POLL_MS),
): Promise<Verdict> {
  const post = () => linked(taji, "link/data", "link", { provider: credential.provider, ...typed }, credential);
  const verdict = await post();
  if (verdict.ok || verdict.err !== "budget_unset") return verdict;
  console.log("Set the data budget in Taji's window");
  await open(["--form", credential.provider]);
  for (let polls = SIGNIN_WAIT_MS / SIGNIN_POLL_MS; polls > 0; polls--, await sleep()) {
    if (await budgetSet()) return post();
  }
  throw new Exit(1, "No data budget was set in Taji's window. Nothing was linked.");
}

/**
 * `taji-link alias`: what the user reads an account as. A name, not a binding —
 * nothing routes by it, so this touches no key.
 */
async function aliasForm(taji: Wire): Promise<void> {
  const rows = (await readLink(taji)).accounts ?? [];
  if (rows.length === 0) throw new Exit(1, "no account is linked");
  console.log(accountMenu(rows));
  const row = rows[Number((await typed("Account")).trim()) - 1];
  if (row === undefined) throw new Exit(2, "no such account");
  const alias = await typed("Alias");
  const renamed = await taji.verb("link/account", "alias", { id: row.id, alias });
  if (renamed.status !== 200) throw refused("alias", renamed);
  console.log(`✓ ${row.alias} is now ${alias}`);
}

/** `taji-link remote`: the window's `tailscale` form; the user pairs the phone there, at the Mac. */
export async function remoteForm(taji: Wire, open = openWindow): Promise<void> {
  await open(["--form", "tailscale"], taji);
  console.log("Remote Control setup continues in Taji's window.");
}

/** `taji-link approve <handle> on|off`: whether an unnamed order may route to this row. */
async function approveForm(taji: Wire, handle: string, approved: boolean): Promise<void> {
  const answer = await taji.verb(`link/accounts/${handle}`, "approve", { approved });
  if (answer.status === 202) return console.log("held: approve it in Taji's window");
  if (answer.status !== 200) throw refused("approve", answer);
  console.log(`✓ ${handle} ${approved ? "approved" : "not approved"} for routing`);
}

/**
 * `taji-link whatsapp`: the kernel's `channels/link` blocks until the scan; meanwhile the WhatsApp row's `qr` is
 * read once per `every` ms and each new one replaces the last on screen.
 */
export async function whatsappLink(taji: Wire, out: { write(text: string): unknown } = process.stdout, every = 1000): Promise<void> {
  let done = false;
  const posted = taji.verb("channels", "link", { channel: "whatsapp" }).finally(() => {
    done = true;
  });
  let last: string | null = null;
  let drawn = 0;
  while (!done) {
    const read = await taji.read("channels").catch(() => null);
    const rows = (read?.status === 200 && Array.isArray(read.body) ? read.body : []) as { id?: string; qr?: string | null }[];
    const qr = rows.find((row) => row.id === "whatsapp")?.qr;
    if (typeof qr === "string" && qr !== last) {
      last = qr;
      const art = (await QRCode.toString(qr, { type: "terminal", small: true })).trimEnd();
      if (drawn === 0) out.write("On your phone: WhatsApp > Settings > Linked Devices > Link a Device\n");
      else out.write(`\x1b[${drawn}A\x1b[J`);
      out.write(`${art}\n`);
      drawn = art.split("\n").length;
    }
    await Promise.race([posted.then(() => {}, () => {}), Bun.sleep(every)]);
  }
  const answer = await posted;
  if (answer.status !== 200) throw refused("link", answer);
  const flow = await taji.read("flows?flow=whatsapp");
  if (flow.status !== 200) throw refused("flows", flow);
  const { after } = (flow.body as { whatsapp: { after: string | null } }).whatsapp;
  if (after !== null) out.write(`${after}\n`);
}

/** `taji-link openai|gemini`: the typed key posted to `voice/link`, which proves and seals it. */
export async function voiceLink(taji: Wire, provider: string, key: string): Promise<void> {
  const answer = await proven(taji, "voice", "link", { provider, key });
  if (answer.status !== 200) throw refused("link", answer);
  console.log(`✓ ${VOICES[provider] ?? provider} key sealed in the vault`);
}

/** Bare in a terminal: the vault, then the menu until the user is done. */
async function onboard(taji: Wire, before: Link): Promise<void> {
  if (before.vault.state === "unsealed") {
    console.log("Choose a vault password. It seals your keys on this device.");
    await seal(taji);
  } else if (before.vault.state === "locked") {
    await unlock(taji);
  }
  for (;;) {
    const link = await readLink(taji);
    console.log(summary(link));
    console.log(menu(link));
    const form = choose(await pick());
    if (form === null) break;
    // A refusal or a typo ends that form, not the session.
    try {
      if (form === ALIAS) await aliasForm(taji);
      else if (form === REMOTE) await remoteForm(taji);
      else await linkForm(taji, FORMS[form] as Credential, link.vault.state);
    } catch (err) {
      if (!(err instanceof Exit)) throw err;
      if (err.message) warn(err.message);
    }
  }
  console.log(summary(await readLink(taji)));
  console.log("Open your agent and ask Taji anything.");
}

async function run(argv: string[]): Promise<void> {
  const form = argv[0];
  const taji = wire(wirePort, wireToken);
  if (form === "approve") {
    const [, handle, word] = argv;
    if (argv.length !== 3 || (word !== "on" && word !== "off")) throw new Exit(2, USAGE);
    await up(taji);
    return await approveForm(taji, String(handle), word === "on");
  }
  if (form !== undefined && Object.hasOwn(VOICES, form)) {
    if (argv.length > 1) throw new Exit(2, USAGE);
    if ((await start(taji)).vault.state === "locked") await unlock(taji);
    return await voiceLink(taji, form, await ask("API key"));
  }
  // A form that names a credential; `alias`, `whatsapp` and `remote` name none.
  const named = form !== undefined && form !== ALIAS && form !== WHATSAPP && form !== REMOTE;
  const credential = named ? FORMS[form] : undefined;
  // A form takes nothing but itself.
  const usage = argv.length > 1 || (named && credential === undefined);
  if (usage) throw new Exit(2, USAGE);
  if (form === WHATSAPP) {
    if (!process.stdout.isTTY) throw new Exit(1, "taji-link whatsapp draws a QR: run it in a terminal.");
    await up(taji);
    return await whatsappLink(taji);
  }
  const before = await start(taji);
  const state = before.vault.state;
  if (form === ALIAS) return await aliasForm(taji);
  if (form === REMOTE) return await remoteForm(taji);

  if (credential === undefined) {
    if (process.stdin.isTTY) return await onboard(taji, before);
    // Piped: the scripts drive this, so it stays one act — open a locked vault,
    // else say what is linked.
    if (state !== "locked") {
      console.log(summary(before));
      console.log(USAGE);
      return;
    }
    await unlock(taji);
    console.log("✓ vault open");
    for (const tick of venueTick(await settled(taji))) console.log(tick);
    return;
  }

  await linkForm(taji, credential, state);
  console.log("Linked. Go back to your agent.");
}

if (import.meta.main) {
  try {
    await run(process.argv.slice(2));
    process.exit(0);
  } catch (err) {
    if (err instanceof Exit) {
      if (err.message) warn(err.message);
      process.exit(err.code);
    }
    warn(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}
