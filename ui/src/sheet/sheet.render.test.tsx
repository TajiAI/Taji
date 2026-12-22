import { press, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, mock, setSystemTime, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import { linkPost, linkFailed, type FormsNode, type LinkForm } from "../link/forms";
import type { Flow, FlowAt, FlowsNode } from "../link/flows";
import { CLASSES } from "../connections/model";
import type { ChannelRow } from "../connections/Channels";

// A flow's Next and open are clicks: those tests mount in a DOM; every other one renders to markup.
registerDom("http://localhost/app/");
const posts: { url: string; body: unknown }[] = [];
const PAIRED = { channel: "discord", pair: "kqtznpbm" };
/** Each verb's 200 as the kernel answers it. */
const ANSWERS: Record<string, unknown> = { "/verb/flow/secret": { carried: [] }, "/verb/channels/link": PAIRED };
/** A verb answered other than 200, by its status. */
const STATUS: Record<string, number> = {};
let handAnswer: (() => Promise<Response>) | null = null;
/** A verb whose post never answers: the link stays in flight. */
let held: string | null = null;
/** A verb whose fetch drops after the kernel took the post. */
let dropped: string | null = null;
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return new Promise<Response>(() => {});
  posts.push({ url, body: JSON.parse(String(init.body)) });
  if (url === "/verb/flow/hand" && handAnswer) return handAnswer();
  if (url === held) return new Promise<Response>(() => {});
  if (url === dropped) return Promise.reject(new TypeError("fetch failed"));
  return Promise.resolve(new Response(JSON.stringify(ANSWERS[url] ?? { opened: true }), { status: STATUS[url] ?? 200 }));
}) as unknown as typeof fetch;

// A server render asks every store for its server snapshot; the window's stores have one value, the client's.
await mockModule<typeof import("react")>("react", (react) => ({
  useSyncExternalStore: <T,>(subscribe: (wake: () => void) => () => void, snapshot: () => T, server?: () => T) => react.useSyncExternalStore(subscribe, snapshot, server ?? snapshot),
}));
// A server render draws no portal: the dialog's parts stand in as plain elements, carrying what the form gives them.
type Part = { children?: ReactNode; className?: string; [prop: string]: unknown };
const Pass = ({ children }: Part) => <>{children}</>;
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: {
    Root: Pass,
    Portal: Pass,
    Popup: ({ children, className, initialFocus: _, finalFocus: __, ...rest }: Part) => (
      <div className={className} {...rest}>
        {children}
      </div>
    ),
    Title: ({ children, className }: Part) => <h2 className={className}>{children}</h2>,
    Close: ({ children, render: _, ...rest }: Part) => <button {...rest}>{children}</button>,
  },
}));
const { default: Forms } = await import("./Forms");
const { default: Link, kept, posted } = await import("./Link");
type StrategyForm = import("@taji/wire").components["schemas"]["StrategyForm"];
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");

const FORMS = (served as unknown as FormsNode).forms;
const at = (form: string) => FORMS.find((one) => one.form === form)!;
const SHEET_FORMS = ["vault", "budget", ...FORMS.map((one) => one.form)];

type Extras = { agent?: { id: string; installed: boolean; last: boolean }[]; channels?: ChannelRow[]; forms?: LinkForm[] };

/** A client over a kernel whose `link` node is `link`, serving the fixture's forms and, given, `flows`. */
function kernel(link: unknown, flows?: FlowsNode, extra?: Extras) {
  const client = new QueryClient();
  client.setQueryData(["read", "link"], link);
  client.setQueryData(["read", "link/forms"], extra?.forms ? { forms: [...FORMS, ...extra.forms] } : served);
  if (flows) client.setQueryData(["read", "flows"], flows);
  if (extra?.agent) client.setQueryData(["read", "agent/adapters"], extra.agent);
  if (extra?.channels) client.setQueryData(["read", "channels"], extra.channels);
  return client;
}
/** The sheet asked for `form`, rendered to markup. */
function shown(form: string, link: unknown, flows?: FlowsNode, extra?: Extras) {
  return renderToStaticMarkup(
    <QueryClientProvider client={kernel(link, flows, extra)}>
      <Link asked={{ form, again: false }} />
    </QueryClientProvider>,
  );
}
const step = (markup: string) => /data-step="([^"]+)"/.exec(markup)?.[1];

test("each form's first step draws from the link node: a provider's brief, the vault's own step, the budget", () => {
  for (const form of SHEET_FORMS) {
    const markup = shown(form, linked);
    expect(markup).toContain(`data-form="${form}"`);
    if (form === "vault") expect(step(markup)).toBe("rekey");
    else if (form !== "budget") expect(step(markup)).toBe("brief");
  }
  expect(step(shown("vault", { ...linked, vault: { ...linked.vault, state: "locked" } }))).toBe("unlock");
  expect(step(shown("vault", { ...linked, vault: { state: "unsealed", locks_at: null, ttl_hours: 12, device: { kind: null, enrolled: false, bound: false } } }))).toBe("mint");
  expect(shown("nonesuch", linked)).toContain("No such form");
});

test("the budget's Confirm is live with nothing typed: it refuses in words, never a dead button", () => {
  const submit = /<button[^>]*data-eid="link.sheet.submit"[^>]*>/.exec(shown("budget", { ...linked, data_budget: null }))?.[0];
  expect(submit).toBeDefined();
  expect(submit).not.toContain("disabled");
});

test("a posted secret field is empty after the post; the callback, no secret, stays", () => {
  expect(kept(at("schwab"), { key: "k", secret: "s", callback: "https://127.0.0.1:8182" })).toEqual({ callback: "https://127.0.0.1:8182" });
  expect(kept(at("tradovate-demo"), { name: "u", password: "p", cid: "7", sec: "x" })).toEqual({ name: "u" });
});

const DISCORD: LinkForm = {
  ...at("fred"),
  form: "discord",
  plugin: "discord",
  group: "Channels",
  title: "Discord",
  fields: [{ name: "token", label: "Bot token", kind: "secret", default: null, help: null, held: false, on: null }],
  post: { route: "channels/link", body: { channel: "discord" } },
};

test("a channel's secret field may be posted empty over a sealed record: the post leaves it out", () => {
  expect(posted(DISCORD, {}, true).body).toEqual({ channel: "discord" });
  expect(posted(DISCORD, { token: "t" }, true).body).toEqual({ token: "t", channel: "discord" });
  expect(posted(DISCORD, {}, false)).toEqual(linkPost(DISCORD, {}));
  // The kernel pairs again only on no field at all: one of two typed posts both, as typed.
  const SLACK: LinkForm = { ...DISCORD, form: "slack", fields: ["app_token", "bot_token"].map((name) => ({ ...DISCORD.fields[0]!, name })), post: { route: "channels/link", body: { channel: "slack" } } };
  expect(posted(SLACK, {}, true).body).toEqual({ channel: "slack" });
  expect(posted(SLACK, { bot_token: "b" }, true)).toEqual(linkPost(SLACK, { bot_token: "b" }));
});

test("a 502 from a channel's arm shows the arm's sentence", () => {
  expect(linkFailed(502, { error: "channel", reason: "url must be https" })).toBe("Url must be https");
});

/** Where a flow stands: `step`, and what a kept failure adds. */
const stands = (step: string, over: Partial<Omit<FlowAt, "step">> = {}): FlowAt => ({ step, word: null, say: null, detail: null, until_utc: null, ...over });
const STEP = { kind: "do" as const, open: null, fails: [], done: false, yours: false };
/** iMessage's flow: three steps of the manifest's, standing on the second's failure. */
const IMESSAGE: Flow = {
  title: "iMessage",
  plugin: "imessage",
  form: "imessage",
  prompt: null,
  steps: [
    { ...STEP, id: "access", title: "Let Taji read Messages", say: "Turn on Taji under Full Disk Access.", fails: ["access"], done: true },
    { ...STEP, id: "chat", title: "Text yourself once", say: "Send any text to your own number.", open: { to: "app:messages", label: "Open Messages" }, fails: ["no_chat"] },
    { ...STEP, id: "send", title: "Let Taji send from Messages", say: "Choose Allow.", fails: ["automation"] },
  ],
  carried: [],
  done: false,
  at: stands("chat", { word: "no_chat", say: "This device has no iMessage chat with yourself yet." }),
  after: null,
  after_open: null,
  can: null,
  hand: null,
};

/** The clock stands still: a wait's "usually ready by" and a link's stamp are read against it. */
const NOW = 1_800_000_000;
let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => setSystemTime(new Date(NOW * 1000)));
afterEach(async () => {
  setSystemTime();
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
  posts.length = 0;
  handAnswer = null;
  held = null;
  dropped = null;
  ANSWERS["/verb/channels/link"] = PAIRED;
  for (const url of Object.keys(STATUS)) delete STATUS[url];
  delete (window as unknown as { taji?: unknown }).taji;
});
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

/** The sheet mounted on `form` over `flows` and `link`, past its brief unless `skipBrief` is false. */
async function mounted(form: string, flows: FlowsNode, link: unknown = linked, extra?: Extras, skipBrief = true) {
  const client = kernel(link, flows, extra);
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={client}>
        <Link asked={{ form, again: false }} />
      </QueryClientProvider>,
    ),
  );
  if (skipBrief && find("link.sheet.brief.go")) await press(find("link.sheet.brief.go")!);
  return client;
}
/** The folded rail's one open: the standing step's eid, read off the list the fold shows. */
const FOLD = "link.steps.fold";
const standing = async () => {
  if (find(FOLD)?.getAttribute("aria-expanded") === "false") await press(find(FOLD)!);
  return document.querySelector('[aria-current="step"]')?.getAttribute("data-eid");
};

test("a flow's brief lists its titles, numbered; its rail stands on `at`, saying `at.say` and Check again", async () => {
  const fresh: Flow = { ...IMESSAGE, steps: IMESSAGE.steps.map((one) => ({ ...one, done: false })), at: null };
  const brief = shown("imessage", linked, { imessage: fresh });
  expect(brief).toContain("1.</span> Let Taji read Messages");
  expect(brief).toContain("3.</span> Let Taji send from Messages");

  await mounted("imessage", { imessage: IMESSAGE });
  expect(await standing()).toBe("link.steps.chat");
  expect(find("link.steps.body")!.querySelector('[role="status"]')!.textContent).toBe(IMESSAGE.at!.say!);
  expect(find("link.sheet.open")!.textContent).toBe("Open Messages");
  expect(find("link.sheet.next")).toBeNull();
  expect(find("link.sheet.submit")!.textContent).toBe("Check again");
});

test("a step's open button posts flow/open with its flow and step", async () => {
  await mounted("imessage", { imessage: IMESSAGE });
  await press(find("link.sheet.open")!);
  expect(posts).toEqual([{ url: "/verb/flow/open", body: { flow: "imessage", step: "chat" } }]);
});

/** A kernel step as `flows` serves it. */
const kernelStep = (kind: "vault" | "type" | "pair" | "sign_in", title: string, say: string) => ({ id: kind, kind, title, say, open: null, fails: [], done: false, yours: kind !== "type" });
const KEY = kernelStep("type", "Paste the API key", "Use the link below to create a free account.");
const flowOf = (form: string, steps: Flow["steps"], at: Flow["at"] = null, prompt: string | null = null, hand: Flow["hand"] = null): FlowsNode => ({
  [form]: { title: form, plugin: form, form, prompt, steps, carried: [], done: false, at, after: null, after_open: null, can: null, hand },
});

test("a flow of one step draws no rail: the form's lede and its body, as before", async () => {
  await mounted("fred", flowOf("fred", [KEY]));
  expect(find("link.steps.body")).toBeNull();
  expect(find("link.sheet.key")).not.toBeNull();
  expect(document.querySelector(".ls-lede")!.textContent).toContain(at("fred").lede);
});

/** A written source's key form: its `[sign_in] hosts` served on it. */
const WRITTEN: LinkForm = { ...at("fred"), form: "acme-rates", plugin: "acme-rates", title: "Acme Rates", hosts: ["api.example.com", "stream.example.com"] };
const SENT = "Your key is sent only to api.example.com, stream.example.com.";

test("a form with hosts names them in a line of Taji's own above the author's text, never inside it; one without draws none", async () => {
  const brief = shown(WRITTEN.form, linked, undefined, { forms: [WRITTEN] });
  expect(brief.split(SENT)).toHaveLength(2);
  expect(brief.indexOf(SENT)).toBeLessThan(brief.indexOf('data-eid="link.sheet.brief"'));

  await mounted(WRITTEN.form, flowOf(WRITTEN.form, [KEY]), linked, { forms: [WRITTEN] });
  const hosts = find("link.sheet.hosts")!;
  expect(hosts.textContent).toBe(SENT);
  const lede = [...document.querySelectorAll(".ls-lede")].find((one) => one.textContent === WRITTEN.lede)!;
  expect(ahead(hosts, lede)).toBe(true);
  expect(lede.contains(hosts)).toBe(false);
  await act(async () => root!.unmount());

  await mounted("fred", flowOf("fred", [KEY]));
  expect(find("link.sheet.hosts")).toBeNull();
  expect(document.body.textContent).not.toContain("is sent only to");
});

test("a flow of one manifest step draws its title and say with no fold; a kernel step's words are the lede's already", async () => {
  const scan = { ...STEP, id: "scan", title: "Scan the code with your phone", say: "Open the app.\nScan the code." };
  await mounted("fred", flowOf("fred", [scan], stands("scan")));
  expect(find("link.steps.fold")).toBeNull();
  expect(document.querySelector(".ls-steps-title")!.textContent).toBe(scan.title);
  expect(document.querySelector(".ls-steps-say")!.textContent).toBe(scan.say);
  await act(async () => root!.unmount());
  await mounted("fred", flowOf("fred", [KEY]));
  expect(document.querySelector(".ls-steps-title")).toBeNull();
});

test("a shut vault stands the rail on its step, hosting the vault's body; the key's step waits after it", async () => {
  const shut = { ...linked, vault: { ...linked.vault, state: "locked", device: { kind: null, enrolled: false, bound: false } } };
  const vault = kernelStep("vault", "Open your vault", "Seal a new vault, or unlock yours, first.");
  await mounted("fred", flowOf("fred", [vault, KEY], stands("vault")), shut);
  expect(await standing()).toBe("link.steps.vault");
  expect(find("link.steps.type")).not.toBeNull();
  expect(find("link.sheet.password")).not.toBeNull();
  expect(find("link.sheet.key")).toBeNull();
});

test("standing on the sign-in, the body is its wait: no field to type; a later step's click skips nothing", async () => {
  const signIn = kernelStep("sign_in", "Sign in", "Sign in to Schwab in your browser.");
  const typing = flowOf("schwab", [kernelStep("type", at("schwab").next, at("schwab").lede), signIn]);
  await mounted("schwab", typing);
  expect(await standing()).toBe("link.steps.type");
  expect(find("link.sheet.key")).not.toBeNull();
  await press(find("link.steps.sign_in")!);
  expect(await standing()).toBe("link.steps.type");
  await act(async () => root!.unmount());
  await mounted("schwab", { schwab: { ...typing.schwab!, at: stands("sign_in") } });
  expect(await standing()).toBe("link.steps.sign_in");
  expect(find("link.sheet.key")).toBeNull();
});

/** Discord's kernel steps: the token, then the code; `carried` the fields an agent filled. */
const discord = (stands: Flow["at"], carried: string[] = [], prompt: string | null = null): FlowsNode => {
  const flow = flowOf("discord", [kernelStep("type", "Paste the bot token", at("discord").lede), kernelStep("pair", "Send the code", "Send the bot the code Taji shows.")], stands, prompt);
  return { discord: { ...flow.discord!, carried } };
};
const ON_TYPE = stands("type");
const ON_PAIR = stands("pair");
const status = () => find("link.steps.body")!.querySelector('[role="status"]')!.textContent;

test("a carried field draws its label, who filled it and Discard in its input's place, never its value; Link stays live", async () => {
  await mounted("discord", discord(ON_TYPE, ["token"]));
  expect(find("link.sheet.token")).toBeNull();
  const group = find("link.sheet.token.carried")!;
  expect(group.getAttribute("role")).toBe("group");
  expect(document.getElementById(group.getAttribute("aria-labelledby")!)!.textContent).toBe("Bot token");
  expect(document.getElementById(group.getAttribute("aria-describedby")!)!.textContent).toBe("Filled by your agent. Taji does not show it. Link seals it in your vault.");
  expect(find("link.sheet.token.discard")!.getAttribute("type")).toBe("button");
  const link = find("link.sheet.submit")!;
  expect(link.textContent).toBe("Link");
  expect(link.hasAttribute("disabled")).toBe(false);
});

test("a field arriving while the sheet is open is said once, and focus stays where it was", async () => {
  const client = await mounted("discord", discord(ON_TYPE));
  const focused = document.activeElement;
  // The cache tells its readers on its next task.
  await act(async () => {
    client.setQueryData(["read", "flows"], discord(ON_TYPE, ["token"]));
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(status()).toBe("Your agent filled Bot token");
  expect(find("link.sheet.token.carried")).not.toBeNull();
  expect(document.activeElement === focused || document.activeElement === document.body).toBe(true);
});

test("Discard posts flow/secret's null, gives the input back focused and says it cleared", async () => {
  await mounted("discord", discord(ON_TYPE, ["token"]));
  await press(find("link.sheet.token.discard")!);
  expect(posts).toEqual([{ url: "/verb/flow/secret", body: { flow: "discord", field: "token", value: null } }]);
  expect(find("link.sheet.token.carried")).toBeNull();
  expect(document.activeElement).toBe(find("link.sheet.token"));
  expect(status()).toBe("Bot token cleared");
});

test("a carried field is left out of the post: the kernel fills it", () => {
  expect(posted(DISCORD, {}, false, ["token"]).body).toEqual({ channel: "discord" });
  expect(posted(DISCORD, { token: "typed before it came" }, false, ["token"]).body).toEqual({ channel: "discord" });
});

test("pair again: the step's sentence and Show a new code, the blank post; its answer shows the code alone under the sentence", async () => {
  await mounted("discord", discord(ON_PAIR));
  expect(await standing()).toBe("link.steps.pair");
  expect(find("link.sheet.token")).toBeNull();
  expect(find("link.steps.body")!.textContent).toContain("Send the bot the code Taji shows.");
  expect(find("link.sheet.submit")!.textContent).toBe("Show a new code");

  await press(find("link.sheet.submit")!);
  expect(posts).toEqual([{ url: "/verb/channels/link", body: { channel: "discord" } }]);
  expect(find("link.sheet.pair")!.textContent).toBe(PAIRED.pair);
  expect(find("link.sheet.hint")).toBeNull();
  expect(find("link.steps.body")!.textContent).toContain("Send the bot the code Taji shows.");
  expect(find("link.steps.body")!.textContent).not.toContain("The code lasts ten minutes.");
  expect(find("link.steps.body")!.querySelector(".ls-steps-title")!.textContent).toBe("Send the code");
});

const DISCORD_PROMPT =
  "I want to link Discord in Taji. Do the steps you can and tell me which are mine. With the taji MCP tools: describe read/flows, then read it with flow=discord. A secret you make goes to flow/secret, never into chat.";
const CLAUDE = { id: "claude", name: "Claude Code" };
const CODEX = { id: "codex", name: "Codex" };
const NO_AGENT = [{ ...CLAUDE, installed: false, last: false }];
const HAS_AGENT = [{ ...CODEX, installed: true, last: false }, { ...CLAUDE, installed: true, last: true }];
const ONLY_CODEX = [{ ...CLAUDE, installed: false, last: false }, { ...CODEX, installed: true, last: false }];
const NEVER_OPENED = [{ ...CODEX, installed: true, last: false }, { ...CLAUDE, installed: true, last: false }];
const agentShown = () => find("link.sheet.agent")!.querySelector(".ls-hand-agent")!;
const markOfAsk = () => agentShown().querySelector("img")!.getAttribute("src");
const ASK_SENTENCE = "Your agent can see where this stands, do the steps it can and walk you through yours.";
const ahead = (first: Element, second: Element) => !!(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING);

test("the hand row draws only with an agent installed and a prompt: the Agent dropdown and Ask", async () => {
  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: HAS_AGENT });
  const group = find("link.sheet.agent")!;
  expect(group.getAttribute("role")).toBe("group");
  const line = group.querySelector('[role="status"]')!;
  expect(line.textContent).toBe(ASK_SENTENCE);
  expect(group.textContent!.split(ASK_SENTENCE)).toHaveLength(2);
  expect(ahead(line, find("link.sheet.agent.ask")!)).toBe(true);
  expect([...group.querySelectorAll("button")].map((b) => [b.getAttribute("data-eid"), b.getAttribute("type"), b.textContent])).toEqual([
    ["link.sheet.agent.pick", "button", "Claude Code"],
    ["link.sheet.agent.ask", "button", "Ask"],
  ]);
  expect(find("link.sheet.agent.pick")!.getAttribute("aria-label")).toBe("Agent");

  await act(async () => root!.unmount());
  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: NO_AGENT });
  expect(find("link.sheet.agent")).toBeNull();

  await act(async () => root!.unmount());
  await mounted("discord", discord(ON_TYPE, [], null), linked, { agent: HAS_AGENT });
  expect(find("link.sheet.agent")).toBeNull();
});

test("the agent shown is the last-used one, else the first installed; one installed is its name, no dropdown", async () => {
  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: HAS_AGENT });
  const claudeMark = markOfAsk();
  await act(async () => root!.unmount());
  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: NEVER_OPENED });
  const codexMark = markOfAsk();
  expect(codexMark).not.toBe(claudeMark);
  await act(async () => root!.unmount());
  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: ONLY_CODEX });
  expect(markOfAsk()).toBe(codexMark);
  expect(find("link.sheet.agent.pick")).toBeNull();
  expect(find("link.sheet.agent.one")!.textContent).toBe("Codex");
});

const HAND = { session: "s1", agent: "claude", name: "Claude Code", why: null, last: null, flow: "discord" };
const HAND_WORKING = { ...HAND, state: "working" as const };
const HAND_ASKING = { ...HAND, state: "asking" as const };
const HAND_STOPPED = { ...HAND, state: "stopped" as const };

test("Ask posts flow/hand {flow, agent}, shows aria-busy while out, and on 200 leaves the brief for the walk with the working line", async () => {
  let agentCalls = 0;
  (window as unknown as { taji: { agent: () => Promise<void> } }).taji = { agent: async () => void agentCalls++ };
  let resolveHand!: (res: Response) => void;
  handAnswer = () => new Promise<Response>((resolve) => void (resolveHand = resolve));

  const alpaca = flowOf("alpaca-paper", [{ ...STEP, id: "account", title: "Open an account", say: "Sign up." }, KEY], null, DISCORD_PROMPT);
  const client = await mounted("alpaca-paper", alpaca, linked, { agent: HAS_AGENT }, false);
  expect(find("link.sheet.brief")).not.toBeNull();
  const ask = find("link.sheet.agent.ask")!;
  ask.focus();
  await press(find("link.sheet.agent.ask")!);
  expect(ask.getAttribute("aria-busy")).toBe("true");
  expect(ask.getAttribute("aria-disabled")).toBe("true");
  expect(ask.hasAttribute("disabled")).toBe(false);
  expect(ask.textContent).toContain("Starting Claude Code…");
  expect(ask.querySelector(".spin")).not.toBeNull();
  await press(find("link.sheet.agent.ask")!);
  expect(posts).toEqual([{ url: "/verb/flow/hand", body: { flow: "alpaca-paper", agent: "claude" } }]);
  expect(agentCalls).toBe(0);

  await act(async () => {
    resolveHand(new Response(JSON.stringify({ opened: true, session: "01a1d1b3-aa55-76d7-a9a4-0000000000c1" }), { status: 200 }));
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(agentCalls).toBe(1);
  expect(find("link.sheet.brief")).toBeNull();
  expect(find("link.sheet.agent")).toBeNull();
  const strip = find("hand")!;
  expect(strip.getAttribute("role")).toBe("group");
  expect(strip.getAttribute("aria-label")).toBe("Your agent");
  expect(strip.getAttribute("data-state")).toBe("working");
  expect(strip.querySelector(".hand-mark")).not.toBeNull();
  expect(strip.querySelector(".spin")).not.toBeNull();
  expect(strip.querySelector('[role="status"]')!.textContent).toBe("Claude CodeWorking");
  expect(find("hand.chat")).toBeNull();

  // Spending the brief on the first hand means dropping hand back to null before a mark stays on the walk.
  await act(async () => {
    client.setQueryData(["read", "flows"], alpaca);
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(find("link.sheet.brief")).toBeNull();
  expect(find("hand")).toBeNull();
});

test("a flow read with hand set skips the brief, draws the strip and no Ask row, and shows owner captions on undone steps", async () => {
  const databento = flowOf(
    "databento",
    [
      { ...STEP, id: "done", title: "Done step", say: "Done.", done: true },
      { ...STEP, id: "account", title: "Open an account", say: "Sign up." },
      KEY,
    ],
    stands("account"),
    DISCORD_PROMPT,
    HAND_WORKING,
  );
  await mounted("databento", databento, linked, undefined, false);
  expect(find("link.sheet.brief")).toBeNull();
  expect(find("link.sheet.agent")).toBeNull();
  const strip = find("hand")!;
  expect(strip.getAttribute("data-state")).toBe("working");
  expect(strip.querySelector('[role="status"]')!.textContent).toBe("Claude CodeWorking");

  await press(find(FOLD)!);
  expect(find("link.steps.done")!.querySelector(".ls-yours")).toBeNull();
  expect(find("link.steps.account")!.querySelector(".ls-yours")!.textContent).toBe(" Claude Code");
  expect(find("link.steps.type")!.querySelector(".ls-yours")!.textContent).toBe(" Yours");
});

test("the strip draws the kernel's state on any step: Show chat calls taji.agent, Take over posts flow/take, Stop posts agent/cancel", async () => {
  let agentCalls = 0;
  (window as unknown as { taji: { agent: () => Promise<void> } }).taji = { agent: async () => void agentCalls++ };
  const onType = (hand: Flow["hand"]): FlowsNode => ({ discord: { ...discord(ON_TYPE, [], DISCORD_PROMPT).discord!, hand } });

  await mounted("discord", onType(HAND_WORKING));
  expect(find("hand")!.getAttribute("data-state")).toBe("working");
  expect(find("hand")!.querySelector('[role="status"]')!.textContent).toBe("Claude CodeWorking");
  expect(find("hand.chat")).toBeNull();
  await press(find("hand.stop")!);
  expect(posts).toEqual([{ url: "/verb/agent/cancel", body: { session: "s1" } }]);
  await press(find("hand.take")!);
  expect(posts[1]).toEqual({ url: "/verb/flow/take", body: { flow: "discord" } });

  for (const [hand, label] of [[HAND_ASKING, "Needs approval"], [HAND_STOPPED, "Stopped"], [{ ...HAND, state: "failed" as const }, "Failed"]] as const) {
    await act(async () => root!.unmount());
    await mounted("discord", onType(hand));
    expect(find("hand")!.querySelector('[role="status"]')!.textContent).toBe(`Claude Code${label}`);
    const chat = find("hand.chat")!;
    expect(chat.getAttribute("type")).toBe("button");
    expect(chat.textContent).toBe("Show chat");
  }
  await press(find("hand.chat")!);
  expect(agentCalls).toBe(1);
});

test("on the user's own step under a hand, the body stays: its fields and its prominent act", async () => {
  await mounted("discord", { discord: { ...discord(ON_TYPE, [], DISCORD_PROMPT).discord!, hand: HAND_WORKING } });
  expect(find("link.sheet.token")).not.toBeNull();
  expect(prominent()).toEqual(["Link"]);
  expect(document.querySelector(".ls-steps-say")!.textContent).toBe(at("discord").lede);
});

test("on the agent's step the body is the step's title and the strip: no say, field or act, Take over the way back", async () => {
  const keys = { ...STEP, id: "keys", title: "Generate key", say: "Generate it.", open: { to: "https://example.com", label: "Open site" } };
  const driving = flowOf("fred", [keys, KEY], stands("keys"), DISCORD_PROMPT, { ...HAND_WORKING, flow: "fred", last: { text: "Browsing", at_utc: 1 } });
  const client = await mounted("fred", driving);
  expect(document.querySelector(".ls-steps-title")!.textContent).toBe("Generate key");
  expect(document.querySelector(".ls-steps-say")).toBeNull();
  expect(find("hand")!.querySelector(".hand-last")!.textContent).toBe("Browsing");
  expect(find("link.sheet.open")).toBeNull();
  expect(find("link.sheet.next")).toBeNull();
  expect(find("link.sheet.submit")).toBeNull();
  expect(find("hand.take")).not.toBeNull();

  // Take over drops the hand: the step's say and acts come back.
  await act(async () => {
    client.setQueryData(["read", "flows"], { fred: { ...driving.fred!, hand: null } });
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(document.querySelector(".ls-steps-say")!.textContent).toBe("Generate it.");
  expect(prominent()).toEqual(["Open site"]);

  await act(async () => root!.unmount());
  const nonDo = { ...kernelStep("sign_in", "Sign in", "Sign in."), yours: false };
  await mounted("robinhood-agentic", flowOf("robinhood-agentic", [nonDo], stands("sign_in"), DISCORD_PROMPT, HAND_WORKING));
  expect(find("link.sheet.connect")).toBeNull();
  expect(find("hand")).not.toBeNull();
});

test("a flow turning done while open on a sheet that opened undone shows link.sheet.done and Both steps done; one that opened done does not jump", async () => {
  const twoSteps = titled("Massive", flowOf("massive", [{ ...STEP, id: "account", title: "Open an account", say: "Sign up.", done: true }, KEY], stands("type")));
  const client = await mounted("massive", twoSteps);
  expect(find("link.sheet.done")).toBeNull();
  expect(find(FOLD)!.textContent).toContain("Step 2 of 2");

  await act(async () => {
    client.setQueryData(["read", "flows"], {
      massive: { ...twoSteps.massive!, done: true, after: "Ask your agent for a quote." },
    });
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(find("link.sheet.done")!.textContent).toBe("Massive is linked.");
  expect(find("link.sheet.hint")!.textContent).toBe("Ask your agent for a quote.");
  expect(find(FOLD)!.textContent).toContain("Both steps done");

  await act(async () => root!.unmount());
  await mounted("massive", { massive: { ...twoSteps.massive!, done: true } });
  expect(find("link.sheet.done")).toBeNull();
  expect(document.querySelector(".ls-steps-title")!.textContent).toBe("Paste the API key");
});

test("a hand going null on an undone flow says the ended line, and stays quiet when the flow finishes done", async () => {
  const running = { discord: { ...discord(ON_TYPE, [], DISCORD_PROMPT).discord!, hand: HAND_WORKING } };
  const client = await mounted("discord", running);
  await act(async () => {
    client.setQueryData(["read", "flows"], { discord: { ...running.discord, hand: null } });
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(status()).toBe("Claude Code stopped. Finish the steps here, or ask again.");

  await act(async () => root!.unmount());
  const finishing = { discord: { ...discord(ON_TYPE, [], DISCORD_PROMPT).discord!, hand: HAND_WORKING } };
  const client2 = await mounted("discord", finishing);
  await act(async () => {
    client2.setQueryData(["read", "flows"], { discord: { ...finishing.discord, hand: null, done: true } });
    await new Promise((tick) => setTimeout(tick, 0));
  });
  expect(find("link.sheet.done")).not.toBeNull();
  expect(document.body.textContent).not.toContain("stopped. Finish the steps here");
});

test("an Agent refusal shows its reason in the row without calling taji.agent", async () => {
  let agentCalls = 0;
  (window as unknown as { taji: { agent: () => Promise<void> } }).taji = { agent: async () => void agentCalls++ };
  handAnswer = () => Promise.resolve(new Response(JSON.stringify({ error: "no_desk", reason: "Open a Desk first." }), { status: 409 }));

  await mounted("discord", discord(ON_TYPE, [], DISCORD_PROMPT), linked, { agent: HAS_AGENT });
  await press(find("link.sheet.agent.ask")!);
  expect(find("link.sheet.agent")!.querySelector('[role="status"]')!.textContent).toBe("Open a Desk first.");
  expect(find("link.sheet.agent")!.textContent).not.toContain(ASK_SENTENCE);
  expect(agentCalls).toBe(0);
});

test("the brief foot draws Your agent never sees them. only where no undone step is the agent's and nothing is carried", () => {
  const agents = { ...kernelStep("type", "Make your app", "In Slack."), kind: "do" as const, yours: false };
  const slack = (steps: Flow["steps"], carried: string[] = []): FlowsNode => ({
    slack: { title: "Slack", plugin: "slack", form: "slack", prompt: DISCORD_PROMPT, steps, carried, done: false, at: null, after: null, after_open: null, can: null, hand: null },
  });
  const key = kernelStep("type", at("slack").next, at("slack").lede);
  expect(shown("slack", linked, slack([key]))).toContain("Your agent never sees them.");
  expect(shown("slack", linked, slack([agents, key]))).not.toContain("Your agent never sees them.");
  expect(shown("slack", linked, slack([key], ["bot_token"]))).not.toContain("Your agent never sees them.");
});

test("the brief foot's vault line stands on a form that seals something: fields or a vault record, not neither", () => {
  const VAULT = "Keys stay sealed in the vault on this device.";
  expect(at("robinhood-agentic").fields).toHaveLength(0);
  expect(shown("robinhood-agentic", linked)).toContain(VAULT);
  expect(shown("webhook", linked)).toContain(VAULT);
  expect(at("imessage").record).toBeNull();
  expect(shown("imessage", linked)).not.toContain(VAULT);
});

const AFTER = "Message your bot in Discord to reach your agent.";
const row = (state: ChannelRow["state"]): ChannelRow => ({ id: "discord", name: "Discord", fields: ["token"], inbound: true, state, error: null, qr: null, code: null, pair: null, owner: null, last_sent_utc: null });

test("a sheet reopened on the pair shows the row's pending code above Show a new code", async () => {
  await mounted("discord", discord(ON_PAIR), linked, { channels: [{ ...row("pairing"), pair: "TAJI-4821" }] });
  expect(find("link.sheet.pair")!.textContent).toBe("TAJI-4821");
  expect(find("link.sheet.submit")!.textContent).toBe("Show a new code");
});
const withAfter = (node: FlowsNode, form: string, after: string | null): FlowsNode => ({ [form]: { ...node[form]!, after } });

test("a linked row reads <title> is linked. then the flow's `after`; a flow with none draws no line", async () => {
  await mounted("discord", withAfter(discord(ON_PAIR), "discord", AFTER), linked, { channels: [row("linked")] });
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")!.textContent).toBe("Discord is linked.");
  expect(find("link.sheet.hint")!.textContent).toBe(AFTER);
  expect(find("link.sheet.pair")).toBeNull();

  await act(async () => root!.unmount());
  await mounted("discord", withAfter(discord(ON_PAIR), "discord", null), linked, { channels: [row("linked")] });
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")!.textContent).toBe("Discord is linked.");
  expect(find("link.sheet.hint")).toBeNull();
});

test("a channel that answers no code is linked at once: <title> is linked. then `after`", async () => {
  ANSWERS["/verb/channels/link"] = { channel: "discord" };
  const imessage = { imessage: { ...IMESSAGE, after: "Text yourself in Messages to reach your agent." } };
  await mounted("imessage", imessage);
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")!.textContent).toBe("iMessage is linked.");
  expect(find("link.sheet.hint")!.textContent).toBe(imessage.imessage.after);
});

test("a refusal that names a field is said on that field, the data budget's on its own", async () => {
  const labels = () => [...document.querySelectorAll(".ls-field")].filter((row) => row.querySelector('[data-eid="link.sheet.error"]')?.textContent).map((row) => row.querySelector("label")!.textContent);
  const invalid = () => [...document.querySelectorAll(".ls-field[data-invalid]")].map((row) => row.querySelector("label")!.textContent);
  const SLACK: LinkForm = { ...DISCORD, form: "slack", title: "Slack", fields: [["app_token", "App-level token"], ["bot_token", "Bot token"]].map(([name, label]) => ({ ...DISCORD.fields[0]!, name: name!, label: label! })), post: { route: "channels/link", body: { channel: "slack" } } };
  STATUS["/verb/channels/link"] = 400;
  ANSWERS["/verb/channels/link"] = { error: "fields", reason: "Slack needs a bot token", field: "bot_token" };
  await mounted("slack", {}, linked, { forms: [SLACK] });
  await press(find("link.sheet.submit")!);
  expect([labels(), invalid()]).toEqual([["Bot token"], ["Bot token"]]);
  expect(find("link.sheet.error")!.textContent).toBe("Slack needs a bot token");
  // One the form does not show is said all the same.
  ANSWERS["/verb/channels/link"] = { error: "fields", reason: "Slack takes no `x`", field: "x" };
  await press(find("link.sheet.submit")!);
  expect(labels()).toEqual(["App-level token"]);
  await act(async () => root!.unmount());
  document.body.innerHTML = "";
  await mounted("databento", {}, { ...linked, data_budget: null, metered: ["databento"] });
  await press(find("link.sheet.submit")!);
  expect([labels(), invalid()]).toEqual([["Data budget, dollars"], ["Data budget, dollars"]]);
  expect(find("link.sheet.error")!.textContent).toBe("Type the data budget in dollars");
});

test("a key's form reads <title> is linked. then `after` when its flow has one", async () => {
  await mounted("fred", withAfter(flowOf("fred", [KEY]), "fred", "FRED is ready for your agent."));
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")!.textContent).toBe("FRED is linked.");
  expect(find("link.sheet.hint")!.textContent).toBe("FRED is ready for your agent.");
});

test("the done screen draws no form lede above <title> is linked.", async () => {
  await mounted("fred", withAfter(flowOf("fred", [KEY]), "fred", "FRED is ready for your agent."));
  expect(document.querySelector(".ls-lede")).not.toBeNull();
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")).not.toBeNull();
  expect(document.querySelector(".ls-lede")).toBeNull();
});

/** Remote Control's form and flow: Tailscale's three steps, the first `done` passed, then the kernel's pair. */
const REMOTE: LinkForm = { ...at("fred"), form: "remote", plugin: "tailscale", group: "Phone", title: "Remote Control", act: "Begin", fields: [], sources: [], post: { route: "remote/link", body: {} } };
const remoteFlow = (done: number, at: FlowAt) =>
  flowOf(
    "remote",
    [...["account", "public", "address"].map((id) => ({ ...STEP, id, title: id, say: id })), kernelStep("pair", "Pair your phone", "Scan the code.")].map((one, n) => ({ ...one, done: n < done })),
    at,
  );
const CODE = (pair: string) => ({ pair, hint: `https://taji.example.ts.net/app/#pair=${pair}` });
const NINE_MINUTES = 9 * 60_000;
/** `node` served as `flows`, read on the cache's next task. */
const serve = (client: QueryClient, node: FlowsNode) =>
  act(async () => {
    client.setQueryData(["read", "flows"], node);
    await new Promise((tick) => setTimeout(tick, 0));
  });

test("standing on the pair, the code renews in place at nine minutes; a refusal keeps it and says why; none once paired or closed", async () => {
  jest.useFakeTimers();
  try {
    ANSWERS["/verb/remote/link"] = CODE("hjkmnpqr");
    await mounted("remote", remoteFlow(3, stands("pair")), linked, { forms: [REMOTE] });
    await press(find("link.sheet.submit")!);
    expect(find("link.sheet.pair")!.textContent).toBe("hjkmnpqr");
    const qr = find("link.sheet.qr");
    posts.length = 0;

    ANSWERS["/verb/remote/link"] = CODE("stuvwxyz");
    await act(async () => jest.advanceTimersByTime(NINE_MINUTES - 1));
    expect(posts).toEqual([]);
    await act(async () => jest.advanceTimersByTime(1));
    expect(posts).toEqual([{ url: "/verb/remote/link", body: {} }]);
    expect(find("link.sheet.pair")!.textContent).toBe("stuvwxyz");
    // In place: the same element, its drawing redrawn.
    expect(find("link.sheet.qr")).toBe(qr);

    STATUS["/verb/remote/link"] = 503;
    ANSWERS["/verb/remote/link"] = { error: "unavailable", reason: "the address is not answering" };
    await act(async () => jest.advanceTimersByTime(NINE_MINUTES));
    expect(posts).toHaveLength(2);
    expect(find("link.sheet.pair")!.textContent).toBe("stuvwxyz");
    expect(find("link.sheet.error")!.textContent).toBe("The address is not answering");

    // Closed: nothing renews.
    delete STATUS["/verb/remote/link"];
    ANSWERS["/verb/remote/link"] = CODE("abcdefgh");
    await act(async () => root!.unmount());
    await mounted("remote", remoteFlow(3, stands("pair")), linked, { forms: [REMOTE] });
    await press(find("link.sheet.submit")!);
    await act(async () => root!.unmount());
    posts.length = 0;
    await act(async () => jest.advanceTimersByTime(NINE_MINUTES));
    expect(posts).toEqual([]);

    // Paired: nothing renews.
    const paired = await mounted("remote", remoteFlow(3, stands("pair")), linked, { forms: [REMOTE] });
    await press(find("link.sheet.submit")!);
    posts.length = 0;
    await act(async () => {
      paired.setQueryData(["read", "flows"], remoteFlow(4, stands("pair")));
      jest.advanceTimersByTime(0);
    });
    await act(async () => jest.advanceTimersByTime(NINE_MINUTES));
    expect(posts).toEqual([]);
  } finally {
    jest.useRealTimers();
    delete ANSWERS["/verb/remote/link"];
  }
});

test("the account or public step ticking done while the window is not focused brings it forward, once per step", async () => {
  const front = mock(() => Promise.resolve());
  (window as unknown as { taji: unknown }).taji = { front };
  const hasFocus = document.hasFocus;
  let focused = false;
  document.hasFocus = () => focused;
  try {
    const client = await mounted("remote", remoteFlow(0, stands("account")), linked, { forms: [REMOTE] });
    expect(front).toHaveBeenCalledTimes(0);
    await serve(client, remoteFlow(1, stands("public")));
    expect(front).toHaveBeenCalledTimes(1);
    await serve(client, remoteFlow(1, stands("public", { say: "still" })));
    expect(front).toHaveBeenCalledTimes(1);
    await serve(client, remoteFlow(2, stands("address")));
    expect(front).toHaveBeenCalledTimes(2);
    await serve(client, remoteFlow(3, stands("pair")));
    expect(front).toHaveBeenCalledTimes(2);

    // A window already in front is not asked.
    await act(async () => root!.unmount());
    focused = true;
    const again = await mounted("remote", remoteFlow(0, stands("account")), linked, { forms: [REMOTE] });
    await serve(again, remoteFlow(1, stands("public")));
    expect(front).toHaveBeenCalledTimes(2);
  } finally {
    document.hasFocus = hasFocus;
  }
});


/** `flowOf` with the title the form's provider carries, which a refusal's attribution reads. */
const titled = (title: string, node: FlowsNode): FlowsNode => Object.fromEntries(Object.entries(node).map(([form, flow]) => [form, { ...flow, title }]));
const REJECTED = stands("type", { word: "rejected", say: "FRED refused the key. Check it and paste it again.", detail: "Bad Request. The value for variable api_key is not registered." });

test("a refusal is inline on its step: the alert mark, the sentence, then <title> said: the vendor's words, on a one-step flow too", async () => {
  await mounted("fred", titled("FRED", flowOf("fred", [KEY], REJECTED)));
  const well = find("link.sheet")!.querySelector('[role="status"]')!;
  expect(well.querySelector("svg.lucide-circle-alert")!.getAttribute("aria-hidden")).toBe("true");
  expect(well.textContent).toContain(REJECTED.say!);
  expect(well.textContent!.indexOf(`FRED said: "${REJECTED.detail}"`)).toBeGreaterThan(well.textContent!.indexOf(REJECTED.say!));

  await act(async () => root!.unmount());
  const rail: Flow = { ...IMESSAGE, at: stands("chat", { word: "no_chat", say: IMESSAGE.at!.say, detail: "Messages shows no conversation with your number." }) };
  await mounted("imessage", { imessage: rail });
  const body = find("link.steps.body")!.textContent!;
  expect(body).toContain(IMESSAGE.at!.say!);
  expect(body.indexOf(`iMessage said: "${rail.at!.detail}"`)).toBeGreaterThan(body.indexOf(IMESSAGE.at!.say!));
});

test("on `type`, a refusal marks the first field not carried invalid, tied to the well, and moves focus to it", async () => {
  const fred = titled("FRED", flowOf("fred", [KEY], null));
  const client = await mounted("fred", fred);
  expect(find("link.sheet.key")!.hasAttribute("aria-invalid")).toBe(false);
  await act(async () => {
    client.setQueryData(["read", "flows"], titled("FRED", flowOf("fred", [KEY], REJECTED)));
    await new Promise((tick) => setTimeout(tick, 0));
  });
  const field = find("link.sheet.key")!;
  expect(field.getAttribute("aria-invalid")).toBe("true");
  const well = document.getElementById(field.getAttribute("aria-describedby")!.split(" ")[0]!)!;
  expect(well.textContent).toContain(REJECTED.say!);
  expect(document.activeElement).toBe(field);
});

test("with a key to type, every manifest step shows Next and the act waits for the key's step", async () => {
  const account = { ...STEP, id: "account", title: "Open an account", say: "Make one.", fails: ["no_account"] };
  await mounted("fred", flowOf("fred", [account, KEY], stands("account", { word: "no_account", say: "There is no account yet." })));
  expect(await standing()).toBe("link.steps.account");
  expect(find("link.sheet.next")).not.toBeNull();
  expect(find("link.sheet.submit")).toBeNull();
});

/** The elements whose text opens with `prefix`, innermost only. */
const lines = (prefix: string) =>
  [...document.querySelectorAll<HTMLElement>("body *")].filter((el) => el.textContent!.startsWith(prefix) && ![...el.children].some((child) => child.textContent!.startsWith(prefix)));
const prominent = () => [...find("link.sheet")!.querySelectorAll<HTMLElement>('[data-variant="prominent"]')].map((one) => one.textContent);
const button = (text: string) => [...document.querySelectorAll<HTMLElement>("button")].find((one) => one.textContent === text);
const names = (...ids: string[]) => ids.map((id) => CLASSES.find((one) => one.id === id)!.name);

test("a done flow's last screen says what it serves first, then what it delays, then what the plan lacks; nothing for a class it says nothing of", async () => {
  const can = { equity: "realtime", index: "realtime", future: "history", crypto: "delayed", option: "refused", future_option: "refused", currency: null } as const;
  const massive: Flow = { ...flowOf("massive", [KEY]).massive!, title: "Massive", done: true, can };
  await mounted("massive", { massive });
  await press(find("link.sheet.submit")!);
  const order = ["Real-time: ", "History: ", "Delayed: ", "Not on your plan: "].map((prefix) => lines(prefix));
  expect(order.map((found) => found.length)).toEqual([1, 1, 1, 1]);
  const at = order.map(([line]) => line!.textContent!);
  expect(at[0]).toContain(names("equity", "index").join(", "));
  expect(at[1]).toContain(names("future")[0]);
  expect(at[2]).toContain(names("crypto")[0]);
  expect(at[3]).toContain(names("option", "future_option").join(", "));
  const places = order.map(([line]) => document.body.textContent!.indexOf(line!.textContent!));
  expect(places).toEqual([...places].sort((x, y) => x - y));
  expect(find("link.sheet")!.textContent).not.toContain("currency");
});

test("a done flow with no `can` draws no plan line", async () => {
  await mounted("fred", { fred: { ...flowOf("fred", [KEY]).fred!, done: true } });
  await press(find("link.sheet.submit")!);
  for (const prefix of ["Real-time: ", "History: ", "Delayed: ", "Not on your plan: "]) expect(lines(prefix)).toHaveLength(0);
});

test("the last screen leads with the check and <title> is linked., then `after`, then Done as the one prominent act", async () => {
  const massive: Flow = { ...flowOf("massive", [KEY]).massive!, title: "Massive", done: true, after: "Ask your agent for a quote.", can: { equity: "delayed" } };
  await mounted("massive", { massive });
  await press(find("link.sheet.submit")!);
  const done = find("link.sheet.done")!;
  expect(done.textContent).toBe("Massive is linked.");
  expect(done.querySelector("svg.lucide-check")).not.toBeNull();
  expect(ahead(done, find("link.sheet.hint")!)).toBe(true);
  expect(find("link.sheet.hint")!.textContent).toBe("Ask your agent for a quote.");
  expect(ahead(find("link.sheet.hint")!, lines("Delayed: ")[0]!)).toBe(true);
  expect(prominent()).toEqual(["Done"]);
});

test("the last screen replaces the standing step's head; the fold stays", async () => {
  const massive: Flow = { ...flowOf("massive", [{ ...STEP, id: "account", title: "Open an account", say: "Sign up.", done: true }, KEY]).massive!, title: "Massive", done: true, at: stands("type") };
  await mounted("massive", { massive });
  expect(document.querySelector(".ls-steps-title")!.textContent).toBe("Paste the API key");
  await press(find("link.sheet.submit")!);
  expect(find("link.sheet.done")!.textContent).toBe("Massive is linked.");
  expect(find("link.steps.fold")).not.toBeNull();
  expect(document.querySelector(".ls-steps-title")).toBeNull();
  expect(find("link.steps.body")!.textContent).not.toContain(KEY.say);
});

test("Next posts flow/mark for the step it passed, and focus moves to the title of the step the kernel then stands on", async () => {
  const plain: Flow = { ...IMESSAGE, steps: IMESSAGE.steps.map((one) => ({ ...one, fails: [], done: false })), at: null };
  const client = await mounted("imessage", { imessage: plain });
  await press(find("link.sheet.next")!);
  expect(posts).toEqual([{ url: "/verb/flow/mark", body: { flow: "imessage", step: "access" } }]);
  await act(async () => {
    client.setQueryData(["read", "flows"], { imessage: { ...plain, at: stands("chat") } });
    await new Promise((tick) => setTimeout(tick, 0));
  });
  const title = find("link.steps.body")!.querySelector(".ls-steps-title")!;
  expect(document.activeElement).toBe(title);
  expect(title.getAttribute("tabindex")).toBe("-1");
  expect(title.textContent).toBe("Text yourself once");
});

const HOURS = 3600;
const later = (seconds: number) => NOW + seconds;
/** `when` as the sheet words it: the weekday and time, with the day added past six days. */
const when = (utc: number) =>
  new Intl.DateTimeFormat(undefined, { weekday: "long", hour: "numeric", minute: "2-digit", ...(utc * 1000 - Date.now() > 6 * 24 * HOURS * 1000 ? { month: "short", day: "numeric" } : {}) }).format(utc * 1000);
const waiting = (at: FlowAt, over: Partial<Flow["steps"][number]> = {}): FlowsNode =>
  flowOf("fred", [{ ...STEP, id: "review", title: "Wait for the review", say: "The vendor emails you.", done: false, ...over }, KEY], at);
/** The texts a control or the standing step points at with `aria-describedby`. */
const described = () =>
  [...document.querySelectorAll("[aria-describedby]")].flatMap((el) => el.getAttribute("aria-describedby")!.split(" ").map((id) => document.getElementById(id)?.textContent ?? ""));
const standingBody = () => find("link.steps.body")!.textContent!;

test("a wait not yet due says when, in one still line tied to its step, and that the place is kept", async () => {
  const until = later(3 * HOURS);
  await mounted("fred", waiting(stands("review", { until_utc: until })));
  expect(standingBody()).toContain(`Usually ready by ${when(until)}.`);
  expect(standingBody()).toContain("You can close this. Taji keeps your place.");
  expect(described().filter((text) => text.includes("Usually ready by"))).toHaveLength(1);
  expect(standingBody()).not.toContain("Try again after");
});

test("past six days the wait's line adds the day; a wait that has passed says Should be ready now.; none says nothing", async () => {
  const far = later(10 * 24 * HOURS);
  await mounted("fred", waiting(stands("review", { until_utc: far })));
  expect(standingBody()).toContain(`Usually ready by ${when(far)}.`);
  expect(when(far)).toMatch(/\d/);
  expect(when(far).length).toBeGreaterThan(when(later(HOURS)).length);

  await act(async () => root!.unmount());
  await mounted("fred", waiting(stands("review", { until_utc: later(-HOURS) })));
  expect(standingBody()).toContain("Should be ready now.");
  expect(standingBody()).not.toContain("Usually ready by");

  await act(async () => root!.unmount());
  await mounted("fred", waiting(stands("review")));
  for (const line of ["Usually ready by", "Should be ready now.", "Try again after", "You can close this."]) expect(standingBody()).not.toContain(line);
});

test("a refusal's clock says Try again after while ahead and no line once behind; the act stays live", async () => {
  const until = later(HOURS);
  const refused = (clock: number) => waiting(stands("review", { word: "no_chat", say: "Not yet.", until_utc: clock }), { fails: ["no_chat"] });
  await mounted("fred", refused(until));
  expect(standingBody()).toContain(`Try again after ${when(until)}.`);
  expect(standingBody()).not.toContain("Usually ready by");
  expect(find("link.sheet.next")!.hasAttribute("disabled")).toBe(false);

  await act(async () => root!.unmount());
  await mounted("fred", refused(later(-HOURS)));
  expect(standingBody()).not.toContain("Try again after");
  expect(standingBody()).not.toContain("Should be ready now.");
});

test("a rail standing on a due sign-in says its sentence once: the relink paragraph goes", async () => {
  const due = "Your Schwab sign-in lasts 7 days and is due: sign in again.";
  const venues = { ...(linked as unknown as { venues: object }).venues, schwab: { relink: true, refresh_by_utc: later(20 * HOURS) } };
  const flow = flowOf("schwab", [kernelStep("type", at("schwab").next, at("schwab").lede), kernelStep("sign_in", "Sign in", "Sign in to Schwab in your browser.")], stands("sign_in", { word: "due", say: due, until_utc: later(20 * HOURS) }));
  await mounted("schwab", { schwab: { ...flow.schwab!, done: true } }, { ...linked, venues });
  expect(find("link.sheet.relink")?.textContent ?? null).toBeNull();
  expect(find("link.sheet")!.textContent!.split("lasts 7 days")).toHaveLength(2);
});

test("a step with an Open leads with it as the prominent act; once flow/open answers, Next is, Open stays, and the order stays", async () => {
  const keys = { ...STEP, id: "keys", title: "Generate your key pair", say: "Press Generate New Key.", open: { to: "https://app.alpaca.markets/dashboard/overview", label: "Open app.alpaca.markets" } };
  await mounted("fred", flowOf("fred", [{ ...STEP, id: "account", title: "Open your account", say: "Sign up.", done: true }, keys, KEY], stands("keys")));
  const open = find("link.sheet.open")!;
  const next = find("link.sheet.next")!;
  expect(open.querySelector("svg.lucide-arrow-up-right")).not.toBeNull();
  expect(find("link.sheet.submit")).toBeNull();
  expect(prominent()).toEqual(["Open app.alpaca.markets"]);
  expect(ahead(open, next)).toBe(true);

  await press(find("link.sheet.open")!);
  expect(posts).toEqual([{ url: "/verb/flow/open", body: { flow: "fred", step: "keys" } }]);
  expect(prominent()).toEqual(["Next"]);
  expect(ahead(find("link.sheet.open")!, find("link.sheet.next")!)).toBe(true);
});

test("a step with no Open has Next as its prominent act from the start", async () => {
  await mounted("fred", flowOf("fred", [{ ...STEP, id: "install", title: "Install the app", say: "Run the installer.", done: false }, KEY], stands("install")));
  expect(find("link.sheet.open")).toBeNull();
  expect(prominent()).toEqual(["Next"]);
});

test("a wait not yet due makes Come back later the prominent act, which closes the sheet; Next is small; once due Next leads", async () => {
  let closed = 0;
  (window as unknown as { taji: { close: () => Promise<void> } }).taji = { close: async () => void closed++ };
  await mounted("fred", waiting(stands("review", { until_utc: later(3 * HOURS) })));
  const lead = button("Come back later")!;
  expect(prominent()).toEqual(["Come back later"]);
  expect(find("link.sheet.next")!.getAttribute("data-size")).toBe("small");
  await act(async () => lead.click());
  expect(closed).toBe(1);

  await act(async () => root!.unmount());
  await mounted("fred", waiting(stands("review", { until_utc: later(-HOURS) })));
  expect(button("Come back later")).toBeUndefined();
  expect(prominent()).toEqual(["Next"]);
});

/** Slack's flow with a step of the user's own, as the brief lists it. */
const lane = (prompt: string | null, at: FlowAt | null = null): FlowsNode =>
  flowOf("slack", [{ ...STEP, id: "account", title: "Open your account", say: "Sign up.", yours: true, done: at !== null }, { ...STEP, id: "keys", title: "Copy your keys", say: "Copy them." }, KEY], at, prompt);

test("a flow with progress opens on its step, never the brief; a fresh one opens on the brief", async () => {
  expect(step(shown("slack", linked, lane(null)))).toBe("brief");
  expect(step(shown("slack", linked, lane(null, stands("keys"))))).not.toBe("brief");
  const second = lane(null);
  const done = { slack: { ...second.slack!, steps: second.slack!.steps.map((one, n) => ({ ...one, done: n === 0 })) } };
  expect(step(shown("slack", linked, done))).not.toBe("brief");
  expect(step(shown("slack", linked, { slack: { ...second.slack!, done: true } }))).not.toBe("brief");
});

test("the brief and the open fold wear Yours after the user's own steps while the Ask Agent row draws, and not otherwise", async () => {
  const yours = (markup: string, id: string) => new RegExp(`data-eid="link.sheet.brief.steps.${id}"[^>]*>(?:(?!</dd>).)*Yours`).test(markup);
  const withRow = shown("slack", linked, lane(DISCORD_PROMPT), { agent: HAS_AGENT });
  expect(yours(withRow, "account")).toBe(true);
  expect(yours(withRow, "keys")).toBe(false);
  expect(yours(withRow, "type")).toBe(true);
  expect(yours(shown("slack", linked, lane(DISCORD_PROMPT), { agent: NO_AGENT }), "account")).toBe(false);
  expect(yours(shown("slack", linked, lane(null), { agent: HAS_AGENT }), "account")).toBe(false);

  await mounted("slack", lane(DISCORD_PROMPT, stands("keys")), linked, { agent: HAS_AGENT });
  await standing();
  expect(find("link.steps.account")!.textContent).not.toContain("Yours");
  expect(find("link.steps.keys")!.textContent).not.toContain("Yours");
  expect(find("link.steps.type")!.textContent).toContain("Yours");
  await act(async () => root!.unmount());
  await mounted("slack", lane(null, stands("keys")), linked, { agent: HAS_AGENT });
  await standing();
  expect(find("link.steps.type")!.textContent).not.toContain("Yours");
});

test("a flow of several steps draws its progress folded and its list on a press; one step draws none", async () => {
  await mounted("imessage", { imessage: IMESSAGE });
  const fold = find(FOLD)!;
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  expect(fold.textContent).toContain("Step 2 of 3");
  expect(find("link.steps.access")).toBeNull();
  await press(find(FOLD)!);
  expect(find(FOLD)!.getAttribute("aria-expanded")).toBe("true");
  expect(find("link.steps.access")).not.toBeNull();

  await act(async () => root!.unmount());
  await mounted("fred", flowOf("fred", [KEY]));
  expect(find(FOLD)).toBeNull();
});

/** A `scan` step as `flows` serves it: a number asked aside on it, the arm without a type step. */
const SCAN = {
  ...STEP,
  id: "scan",
  title: "Scan the code with your phone",
  say: "Open the app.\nPoint your phone at the code.",
  fails: ["no_scan", "logged_out"],
  yours: true,
  fields: [{ name: "phone", label: "Your phone number", help: "Only to type a code instead of scanning. Country code first." }],
};
test("a step's own field draws under its say, before the act", async () => {
  await mounted("imessage", flowOf("imessage", [SCAN]), linked, { channels: [{ ...row("unlinked"), id: "imessage", name: "iMessage", fields: [] }] });
  expect(document.querySelector(".ls-steps-title")!.textContent).toBe(SCAN.title);
  const input = find("link.sheet.phone")!;
  expect(input.closest("label, [class*=field]")!.textContent).toContain(SCAN.fields[0]!.label);
  expect(ahead(document.querySelector(".ls-steps-say")!, input)).toBe(true);
  expect(ahead(input, find("link.sheet.submit")!)).toBe(true);
  await press(find("link.sheet.submit")!);
  expect(posts).toEqual([{ url: "/verb/channels/link", body: { channel: "imessage" } }]);
});

test("a hand with state needs_you on a do step draws Waiting on you, its why, a dot and Show chat", async () => {
  const review = { ...STEP, id: "review", title: "Review", say: "Do it." };
  await mounted("discord", flowOf("discord", [review, KEY], stands("review"), DISCORD_PROMPT, { ...HAND, state: "needs_you", why: "Review" }));
  const strip = find("hand")!;
  expect(strip.getAttribute("data-state")).toBe("needs_you");
  expect(strip.querySelector(".hand-dot")).not.toBeNull();
  expect(strip.querySelector(".spin")).toBeNull();
  expect(strip.querySelector('[role="status"]')!.textContent).toBe("Claude CodeWaiting on you");
  expect(strip.querySelector(".hand-why")!.textContent).toBe("Review");
  expect(find("hand.chat")!.textContent).toBe("Show chat");
});

test("a done flow of do, do, type with at null reads Step 3 of 3, draws the form's submit and no link.sheet.open", async () => {
  const s1 = { ...STEP, id: "s1", title: "Step 1", say: "Do 1.", open: { to: "https://example.com", label: "Open" }, done: true };
  const s2 = { ...STEP, id: "s2", title: "Step 2", say: "Do 2.", done: true };
  const s3 = { ...KEY, done: true };
  const base = flowOf("fred", [s1, s2, s3]);
  await mounted("fred", { fred: { ...base.fred!, done: true, at: null } });
  expect(find(FOLD)!.textContent).toContain("Step 3 of 3");
  expect(Array.from(find("link.steps.progress")!.querySelectorAll(".ls-seg")).map((s) => s.getAttribute("data-state"))).toEqual(["done", "done", "now"]);
  expect(find("link.sheet.submit")).not.toBeNull();
  expect(find("link.sheet.open")).toBeNull();
  expect(await standing()).toBe("link.steps.type");
});

test("a venue brief opens with Paper or live: two stages switch the brief to Live, one stage shows risk alone, data has no row", async () => {
  const unsealed = { ...linked, venues: {} };
  await mounted("alpaca-paper", flowOf("alpaca-paper", [KEY]), unsealed, undefined, false);
  const brief = find("link.sheet.brief")!;
  expect(brief.querySelector("dt")!.textContent).toBe("Paper or live");
  const stage = find("link.sheet.brief.stage")!;
  const tabs = find("link.sheet.tabs")!;
  expect(tabs.getAttribute("aria-label")).toBe("Paper or live");
  expect(stage.contains(tabs)).toBe(true);
  expect(find("link.sheet.brief.risk")!.textContent).toBe(at("alpaca-paper").risk);
  const radios = [...tabs.querySelectorAll<HTMLElement>('[role="radio"]')];
  expect(radios.map((r) => r.textContent)).toEqual(["Paper", "Live"]);

  await act(async () => radios[1]!.click());
  expect(find("link.sheet")!.getAttribute("data-form")).toBe("alpaca-live");
  expect(find("link.sheet.brief.risk")!.textContent).toBe(at("alpaca-live").risk);

  await act(async () => root!.unmount());
  await mounted("schwab", flowOf("schwab", [KEY]), unsealed, undefined, false);
  expect(find("link.sheet.brief")!.querySelector("dt")!.textContent).toBe("Paper or live");
  expect(find("link.sheet.tabs")).toBeNull();
  expect(find("link.sheet.brief.risk")!.textContent).toBe(at("schwab").risk);

  await act(async () => root!.unmount());
  await mounted("fred", flowOf("fred", [KEY]), unsealed, undefined, false);
  expect(find("link.sheet.brief")!.querySelector("dt")!.textContent).toBe("Why link it");
  expect(find("link.sheet.brief.stage")).toBeNull();
  expect(find("link.sheet.brief.risk")).toBeNull();
});

test("a sealed stage's option reads · linked; past the brief the control sits above the rail", async () => {
  const twoSteps = flowOf("alpaca-paper", [{ ...STEP, id: "account", title: "Open an account", say: "Sign up." }, KEY]);
  await mounted("alpaca-paper", twoSteps, linked, undefined, false);
  expect([...find("link.sheet.tabs")!.querySelectorAll('[role="radio"]')].map((r) => r.textContent)).toEqual(["Paper · linked", "Live"]);

  await press(find("link.sheet.brief.go")!);
  expect(find("link.sheet.brief")).toBeNull();
  const tabs = find("link.sheet.tabs")!;
  expect(tabs).not.toBeNull();
  expect(ahead(tabs, find("link.steps.body")!)).toBe(true);
});

test("a link post whose fetch drops stays in flight and settles from link.last: a link the kernel finished reads done, not Taji did not answer", async () => {
  dropped = "/verb/link/venue/link";
  const last = { record: "alpaca", ok: true, err: null, at_utc: new Date(Date.now() + 5000).toISOString() };
  await mounted("alpaca-paper", flowOf("alpaca-paper", [KEY]), { ...linked, last });
  await press(find("link.sheet.submit")!);
  expect(posts).toEqual([{ url: "/verb/link/venue/link", body: expect.anything() }]);
  expect(find("link.sheet.error")).toBeNull();
  expect(find("link.sheet.done")).not.toBeNull();
});

const ARM_TARGET = "desk-1/trend/orb";
const ARM_READ = `strategies/${ARM_TARGET}/arm`;
const ARM_VERB = `/verb/${ARM_READ}`;
const ARM_FORM: StrategyForm = {
  lines: [
    { n: 1, text: "Taji sim (taji_sim), sim; on desk Opening range" },
    { n: 2, text: "Runs in trend's own process" },
    { n: 2, text: "trend 0.1.0 (sha256:plugin111)" },
    { n: 3, text: "At most $1000 an order, 10 shares or contracts an order, 0 futures an order, 2 orders a minute" },
    { n: 3, text: "Only AAPL: at most 10 held" },
    { n: 4, text: "Only in regular trading hours" },
    { n: 4, text: "Until you disarm it" },
  ],
  says: "Trades the 5-minute opening range breakout on AAPL.\n**Plain text** <script>alert(1)</script>",
  digest: "sha256:aaa111",
  by_hand: false,
  refusals: [],
};

async function mountArm(form: StrategyForm) {
  const client = new QueryClient();
  client.setQueryData(["read", ARM_READ], form);
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={client}>
        <Forms asked={{ form: "arm", target: ARM_TARGET, again: false }} />
      </QueryClientProvider>,
    ),
  );
  return client;
}

test("the_arm_form_draws_lines_before_the_plugins_words", async () => {
  await mountArm(ARM_FORM);
  const drawn = [...document.querySelectorAll<HTMLElement>('[data-eid="arm.line"]')];
  expect(drawn.map((el) => el.textContent)).toEqual(ARM_FORM.lines.map((line) => line.text));
  expect([...document.querySelectorAll<HTMLElement>('[data-eid="arm.lines"] dt')].map((el) => el.textContent)).toEqual(["1", "2", "3", "4"]);
  const says = find("arm.says")!;
  for (const line of drawn) expect(ahead(line, says)).toBe(true);
});

test("says_is_drawn_after_the_arm_button_in_plugin_type", async () => {
  await mountArm(ARM_FORM);
  const arm = find("arm.go")!;
  const says = find("arm.says")!;
  const text = find("arm.says.text")!;
  expect(ahead(arm, says)).toBe(true);
  expect(says.classList.contains("ls-card")).toBe(true);
  expect(says.querySelector(".ls-label")!.textContent).toBe("trend says");
  expect(text.tagName).toBe("PRE");
  expect(text.classList.contains("in-text")).toBe(true);
  expect(text.textContent).toBe(ARM_FORM.says);
  expect(text.querySelector("script, strong")).toBeNull();
});

test("arm_posts_the_digest_it_drew", async () => {
  try {
    ANSWERS[ARM_VERB] = { key: `seat:${ARM_TARGET}`, state: "armed", digest: ARM_FORM.digest };
    await mountArm(ARM_FORM);
    await press(find("arm.go")!);
    expect(posts).toEqual([{ url: ARM_VERB, body: { digest: ARM_FORM.digest } }]);
    expect(find("arm.done")!.textContent).toContain(`seat:${ARM_TARGET}`);
    expect(find("arm.close")!.textContent).toBe("Close");

    await act(async () => root!.unmount());
    await mountArm({ ...ARM_FORM, refusals: [{ error: "live_closed", reason: "Taji does not arm a by-hand row yet" }] });
    const refusals = find("arm.refusals")!;
    const arm = find("arm.go")!;
    expect(ahead(refusals, arm)).toBe(true);
    expect(refusals.textContent).toContain("Taji does not arm a by-hand row yet");
    expect(arm.hasAttribute("disabled")).toBe(true);
  } finally {
    delete ANSWERS[ARM_VERB];
  }
});

test("a_consent_409_redraws_the_new_lines", async () => {
  const nextLines = [
    { n: 1, text: "Taji sim (taji_sim), sim; on desk Opening range" },
    { n: 2, text: "Runs in trend's own process" },
    { n: 2, text: "trend 0.2.0 (sha256:plugin222)" },
    { n: 3, text: "At most $500 an order, 5 shares or contracts an order, 0 futures an order, 1 orders a minute" },
  ];
  const nextSays = "Updated breakout strategy with tighter notional cap.";
  const nextDigest = "sha256:bbb222";
  try {
    STATUS[ARM_VERB] = 409;
    ANSWERS[ARM_VERB] = {
      error: "consent",
      reason: "the form changed since you read it: read it again",
      lines: nextLines,
      says: nextSays,
      digest: nextDigest,
    };
    await mountArm(ARM_FORM);
    await press(find("arm.go")!);
    expect(posts).toEqual([{ url: ARM_VERB, body: { digest: ARM_FORM.digest } }]);
    expect([...document.querySelectorAll<HTMLElement>('[data-eid="arm.line"]')].map((el) => el.textContent)).toEqual(nextLines.map((line) => line.text));
    expect(find("arm.says.text")!.textContent).toBe(nextSays);
    expect(find("arm.said")!.getAttribute("data-error")).toBe("consent");
    expect(find("arm.said")!.textContent).toBe("The form changed since you read it: read it again");
    expect(find("arm.go")!.hasAttribute("disabled")).toBe(false);

    delete STATUS[ARM_VERB];
    ANSWERS[ARM_VERB] = { key: `seat:${ARM_TARGET}`, state: "armed", digest: nextDigest };
    await press(find("arm.go")!);
    expect(posts[1]).toEqual({ url: ARM_VERB, body: { digest: nextDigest } });
    expect(find("arm.done")!.textContent).toContain(`seat:${ARM_TARGET}`);
  } finally {
    delete ANSWERS[ARM_VERB];
  }
});

const RESUME_VERB = `/verb/strategies/${ARM_TARGET}/resume`;
const HELD_ROW: import("@taji/wire").components["schemas"]["Strategy"] = {
  key: `seat:${ARM_TARGET}`,
  desk: "desk-1",
  plugin: "trend",
  name: "orb",
  account: "taji_sim",
  side: "sim",
  runner: "process",
  state: "held",
  holds: { person: "halted by you", agent: null, source: null, kernel: "its program changed" },
  conditions: ["program_changed"],
  by_hand: false,
  caps: { notional_cap: "1000", max_contracts: "10", max_future_contracts: "0", max_intents_per_minute: 2, max_ref_price_age_ms: 5000, position_limits: {} },
  orders: { classes: ["equity"], kinds: ["market"], reprice: false },
  capital_usd: "2500",
  expires: null,
  program_digest: null,
  armed_at: "2026-12-15T14:00:00Z",
  plugin_live: null,
};

test("resume_opens_the_sheet_and_posts_resume", async () => {
  try {
    ANSWERS[RESUME_VERB] = { key: HELD_ROW.key, state: "held", released: ["person"], lifted: [], conditions: ["program_changed"], source: null };
    const client = new QueryClient();
    client.setQueryData(["read", "strategies"], { rows: [{ ...HELD_ROW, state: "proposed", holds: { person: null, agent: null, source: null, kernel: null }, conditions: [] }, HELD_ROW] });
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () =>
      root!.render(
        <QueryClientProvider client={client}>
          <Forms asked={{ form: "resume", target: ARM_TARGET, again: false }} />
        </QueryClientProvider>,
      ),
    );
    expect(find("resume.key")!.textContent).toBe(HELD_ROW.key);
    expect(find("resume.held")!.textContent).toBe("You: halted by youTaji: its program changed");
    expect(find("resume.conditions")!.textContent).toBe("Conditions: program changed");
    await press(find("resume.go")!);
    expect(posts).toEqual([{ url: RESUME_VERB, body: {} }]);
    expect(find("resume.still")!.textContent).toBe("Still held: program changed");
    expect(find("resume.close")!.textContent).toBe("Close");
  } finally {
    delete ANSWERS[RESUME_VERB];
  }
});

type PluginLive = import("@taji/wire").components["schemas"]["PluginLive"];
const LIVE_VERB = "/verb/plugins/live";
const LIVE_FORM: PluginLive = {
  plugin: "trend",
  publisher: "acme",
  version: "0.1.0",
  sha256: "sha256:plugin111",
  live: false,
  lines: ["trend may place orders on a live account by itself", "Until you turn it off, or it is updated"],
  digest: "sha256:live111",
  refusals: [],
};

async function mountLive(form: PluginLive, asked: { form: string; target: string } = { form: "live", target: "trend" }, seed: Record<string, unknown> = {}) {
  const client = new QueryClient();
  client.setQueryData(["read", `plugins/${form.plugin}/live`], form);
  for (const [path, data] of Object.entries(seed)) client.setQueryData(["read", path], data);
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={client}>
        <Forms asked={{ ...asked, again: false }} />
      </QueryClientProvider>,
    ),
  );
}

test("live_turn_on_posts_the_digest_it_drew", async () => {
  try {
    ANSWERS[LIVE_VERB] = { id: "trend", live: true };
    await mountLive(LIVE_FORM);
    expect([...document.querySelectorAll('[data-eid="live.line"]')].map((el) => el.textContent)).toEqual(LIVE_FORM.lines);
    expect(find("live.record")!.textContent).toContain("acme");
    expect(find("live.mark")!.textContent).toBe("LIVE");
    expect(find("live.on")!.textContent).toContain("Turn on live trading");
    await press(find("live.on")!);
    expect(posts).toEqual([{ url: LIVE_VERB, body: { id: "trend", on: true, digest: LIVE_FORM.digest } }]);
    expect(find("live.on")).toBeNull();
    expect(find("live.off")).not.toBeNull();
  } finally {
    delete ANSWERS[LIVE_VERB];
  }
});

test("a_live_consent_409_redraws_the_new_lines_and_digest", async () => {
  try {
    STATUS[LIVE_VERB] = 409;
    ANSWERS[LIVE_VERB] = { error: "consent", reason: "the form changed since you read it: read it again", lines: ["trend 0.2.0 may place orders live"], digest: "sha256:live222" };
    await mountLive(LIVE_FORM);
    await press(find("live.on")!);
    expect([...document.querySelectorAll('[data-eid="live.line"]')].map((el) => el.textContent)).toEqual(["trend 0.2.0 may place orders live"]);
    expect(find("live.on")!.hasAttribute("disabled")).toBe(false);
    delete STATUS[LIVE_VERB];
    ANSWERS[LIVE_VERB] = { id: "trend", live: true };
    await press(find("live.on")!);
    expect(posts[1]).toEqual({ url: LIVE_VERB, body: { id: "trend", on: true, digest: "sha256:live222" } });
  } finally {
    delete STATUS[LIVE_VERB];
    delete ANSWERS[LIVE_VERB];
  }
});

test("a_live_refusal_disables_turn_on", async () => {
  await mountLive({ ...LIVE_FORM, refusals: [{ error: "live_closed", reason: "Taji does not trade live yet" }] });
  const refusals = find("live.refusals")!;
  expect(refusals.textContent).toContain("Taji does not trade live yet");
  expect(ahead(refusals, find("live.on")!)).toBe(true);
  expect(find("live.on")!.hasAttribute("disabled")).toBe(true);
});

test("turn_off_posts_no_digest", async () => {
  try {
    ANSWERS[LIVE_VERB] = { id: "trend", live: false };
    await mountLive({ ...LIVE_FORM, live: true });
    expect(find("live.on")).toBeNull();
    await press(find("live.off")!);
    expect(posts).toEqual([{ url: LIVE_VERB, body: { id: "trend", on: false, digest: null } }]);
    expect(find("live.on")).not.toBeNull();
  } finally {
    delete ANSWERS[LIVE_VERB];
  }
});

test("a_locked_vault_draws_its_words_and_no_control", async () => {
  await mountLive({ ...LIVE_FORM, live: null, refusals: [{ error: "locked", reason: "unlock your vault first" }] });
  expect(find("live.refusals")!.textContent).toContain("Unlock your vault first");
  expect(find("live.on")).toBeNull();
  expect(find("live.off")).toBeNull();
});

test("the_phone_draws_the_window_line_and_no_live_control", async () => {
  const happy = (window as unknown as { happyDOM: { setURL(url: string): void } }).happyDOM;
  happy.setURL("https://taji.example.ts.net/app/");
  try {
    await mountLive(LIVE_FORM);
    expect(find("live.phone")!.textContent).toBe("Turn on live trading in Taji's window.");
    expect(find("live.on")).toBeNull();
    expect(find("live.off")).toBeNull();
    // The kernel lets the phone clear a grant, never set one.
    await act(async () => root!.unmount());
    await mountLive({ ...LIVE_FORM, live: true });
    expect(find("live.off")).not.toBeNull();
    expect(find("live.on")).toBeNull();
    expect(find("live.phone")).toBeNull();
  } finally {
    happy.setURL("http://localhost/app/");
  }
});

test("the_arm_forms_live_grant_refusal_opens_the_live_form", async () => {
  const client = new QueryClient();
  client.setQueryData(["read", ARM_READ], { ...ARM_FORM, refusals: [{ error: "live_grant", reason: "trend is not opted in to trade live" }] });
  client.setQueryData(["read", "plugins/trend/live"], LIVE_FORM);
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={client}>
        <Forms asked={{ form: "arm", target: ARM_TARGET, again: false }} />
      </QueryClientProvider>,
    ),
  );
  expect(find("arm.live")!.textContent).toBe("Opt in to live");
  await press(find("arm.live")!);
  expect(find("link.sheet")!.getAttribute("data-form")).toBe("live");
  expect(find("live.on")).not.toBeNull();
});

/** A field typed into as a person does: React hears the input event. */
const typeInto = (input: HTMLElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
const LIVE_KEY = flowOf("alpaca-live", [kernelStep("type", at("alpaca-live").next, at("alpaca-live").lede)]);
const TOUCH_ID = { ...linked, vault: { ...linked.vault, device: { kind: "touchid", enrolled: true, bound: true } } };
const LINK_VERB = "/verb/link/venue/link";

test("a live form ends on the orange pane: its press waits for the fields and the tick, then posts the live link as before", async () => {
  await mounted("alpaca-live", LIVE_KEY);
  const pane = find("link.sheet.live.pane")!;
  expect(pane.querySelector("h3")!.textContent).toBe("Trade real money with Alpaca?");
  // The fixture's Alpaca has paper sealed.
  expect(pane.textContent).toContain("Paper stays linked. You can switch back any time.");
  expect([...find("link.sheet.live.facts")!.querySelectorAll("li")].map((one) => one.textContent)).toEqual([
    "Orders are real. Each one spends real money.",
    "Your agent asks first. Every live order waits for you.",
    "Taji never moves money. No deposits, no withdrawals.",
  ]);
  expect(pane.contains(find("link.sheet.key"))).toBe(true);
  // The pane says what the manifest's risk line would: no line repeats it under the pane.
  expect(find("link.sheet")!.querySelector(".ls-foot")!.textContent).not.toContain(at("alpaca-live").risk);
  const tick = find("link.sheet.live.ack") as HTMLInputElement;
  expect(tick.type).toBe("checkbox");
  expect(tick.closest("label")!.textContent).toBe("I understand orders on this account use real money.");
  expect(find("link.sheet.submit")).toBeNull();
  const go = find("link.sheet.live")!;
  // No device kind here: the kernel asks none, so the press names none.
  expect(go.textContent).toBe("Turn on live trading");
  expect(go.hasAttribute("disabled")).toBe(true);

  await typeInto(find("link.sheet.key")!, "AK1");
  await typeInto(find("link.sheet.secret")!, "SK1");
  expect(find("link.sheet.live")!.hasAttribute("disabled")).toBe(true);
  await press(tick);
  expect(find("link.sheet.live")!.hasAttribute("disabled")).toBe(false);
  await press(find("link.sheet.live")!);
  expect(posts).toEqual([{ url: LINK_VERB, body: { key: "AK1", secret: "SK1", env: "live", venue: "alpaca" } }]);
});

test("with Touch ID enrolled the press names it; its cancel and unavailability say so, and nothing else", async () => {
  STATUS[LINK_VERB] = 409;
  try {
    await mounted("alpaca-live", LIVE_KEY, TOUCH_ID);
    const go = find("link.sheet.live")!;
    expect(go.textContent).toBe("Turn on live with Touch ID");
    expect(go.querySelector("svg.lucide-fingerprint")).not.toBeNull();
    await typeInto(find("link.sheet.key")!, "AK1");
    await typeInto(find("link.sheet.secret")!, "SK1");
    await press(find("link.sheet.live.ack")!);

    ANSWERS[LINK_VERB] = { error: "cancelled", reason: "cancelled" };
    await press(find("link.sheet.live")!);
    expect(find("link.sheet.error")!.textContent).toBe("Touch ID was cancelled. Nothing was linked.");
    // The key was secret: it goes with the post, so the press waits for it again.
    await typeInto(find("link.sheet.key")!, "AK1");
    await typeInto(find("link.sheet.secret")!, "SK1");
    ANSWERS[LINK_VERB] = { error: "device_unavailable", reason: "device unavailable" };
    await press(find("link.sheet.live")!);
    expect(find("link.sheet.error")!.textContent).toBe("Touch ID isn't available now. Try again.");
    expect(document.querySelectorAll('[data-eid="link.sheet.error"]')).toHaveLength(1);
  } finally {
    delete ANSWERS[LINK_VERB];
  }
});

test("a live OAuth sign-in names Windows Hello on its press, as the kernel asks it before the sign-in", async () => {
  const hello = { ...linked, vault: { ...linked.vault, device: { kind: "hello", enrolled: true, bound: false } } };
  const signIn = kernelStep("sign_in", "Sign in", "Sign in to Schwab in your browser.");
  await mounted("schwab", flowOf("schwab", [kernelStep("type", at("schwab").next, at("schwab").lede), signIn]), hello);
  const go = find("link.sheet.live")!;
  expect(go.textContent).toBe("Turn on live with Windows Hello");
  expect(go.querySelector("svg")).not.toBeNull();
});

test("a live key an agent made draws masked, from that agent, and the press waits for the tick alone", async () => {
  const made = { "alpaca-live": { ...LIVE_KEY["alpaca-live"]!, carried: ["key", "secret"], hand: HAND_WORKING } };
  await mounted("alpaca-live", made);
  expect(find("link.sheet.key")).toBeNull();
  const row = find("link.sheet.key.carried")!;
  expect(find("link.sheet.live.pane")!.contains(row)).toBe(true);
  expect(row.textContent).toContain("••••••••");
  expect(row.textContent).toContain(`from ${HAND_WORKING.name}`);
  expect(row.textContent).not.toContain("Filled by your agent");
  expect(find("link.sheet.live.made")!.textContent).toBe(`${HAND_WORKING.name} made this key, so it has seen it. Taji never shows it again.`);
  await press(find("link.sheet.live.ack")!);
  await press(find("link.sheet.live")!);
  expect(posts).toEqual([{ url: LINK_VERB, body: { env: "live", venue: "alpaca" } }]);
});

test("Stay on paper closes; a live form with nothing to type draws the pane alone, no paper line without paper; a paper form draws none", async () => {
  let closed = 0;
  (window as unknown as { taji: { close: () => Promise<void> } }).taji = { close: async () => void closed++ };
  await mounted("ibkr-live", flowOf("ibkr-live", []));
  const pane = find("link.sheet.live.pane")!;
  expect(pane.querySelector("input:not([type=checkbox])")).toBeNull();
  expect(pane.textContent).not.toContain("Paper stays linked");
  expect(find("link.sheet.connect")).toBeNull();
  await press(find("link.sheet.paper")!);
  expect(closed).toBe(1);
  expect(posts).toEqual([]);
  await act(async () => root!.unmount());

  await mounted("alpaca-paper", flowOf("alpaca-paper", [KEY]));
  expect(find("link.sheet.live.pane")).toBeNull();
  expect(find("link.sheet.paper")).toBeNull();
  expect(find("link.sheet.submit")).not.toBeNull();
});
