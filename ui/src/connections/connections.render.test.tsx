import { afterAll, beforeAll, expect, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import type { ChannelRow } from "./Channels";
import type { Flow, FlowsNode, Hand } from "../link/flows";
import { named } from "@taji/kit/link/forms";

// The page reads its address at import; a server render has none.
const held = globalThis.location;
let Connections: typeof import("./Page").default;
let ProviderPage: typeof import("./Provider").default;
let caption: typeof import("./Channels").caption;
beforeAll(async () => {
  Object.assign(globalThis, { location: { search: "", hash: "" } });
  Connections = (await import("./Page")).default;
  ProviderPage = (await import("./Provider")).default;
  caption = (await import("./Channels")).caption;
});
afterAll(() => void Object.assign(globalThis, { location: held }));

/** A read's state: answered, refused, or answered and then refused on a refetch (`data` held beside the `error`), or
 * answered and asked again (`fetching`: the `hello` refetch). */
type Read = { data: unknown; error?: Error; fetching?: true } | { error: Error };

/** The page over a kernel whose reads hold `reads` (a path absent: still on its way), its plugin rows and, while `served`, its link forms. */
function shown(reads: Record<string, Read>, served = true) {
  // A server render runs no effect, so an unseeded key is never fetched and stays pending; a refused one stays refused
  // (`retryOnMount` off: the page mounting is not a new ask).
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const all: Record<string, Read> = { ...(served && { "link/forms": { data: forms } }), plugins: { data: root.plugins }, ...reads };
  for (const [path, read] of Object.entries(all)) {
    if ("data" in read) client.setQueryData(["read", path], read.data);
    if ("fetching" in read) client.getQueryCache().find({ queryKey: ["read", path] })!.setState({ fetchStatus: "fetching" });
    if (read.error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: read.error, fetchStatus: "idle" });
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={linked as unknown as LinkNode} onAgent={() => {}} />
    </QueryClientProvider>,
  );
}

test("while what the providers offer is on its way the head, the vault, the class bar and Orders | Data draw, each class panel an empty frame, and no count", () => {
  const markup = shown({});
  for (const eid of ["page.title", "vault.list", "prov.list", "tabs", "view.flip", "cap.equity.frame", "cap.option.frame"]) expect(markup).toContain(`data-eid="${eid}"`);
  expect(markup).not.toContain('data-eid="data.equity"');
  expect(markup).not.toContain("0 linked");
  expect(markup).not.toContain("Nothing linked yet");
  expect(markup).not.toContain("no provider here");
});

test("with the offer in hand but the class's sheet on its way the panel stays its frame", () => {
  const markup = shown({ "data/coverage": { data: coverage } });
  expect(markup).toContain('data-eid="cap.equity.frame"');
  expect(markup).not.toContain('data-eid="data.equity"');
  expect(markup).toMatch(/\d+ linked/);
});

test("once both land the class's data sheet draws, with the count, and the frames are gone", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('.frame"');
  expect(markup).toMatch(/\d+ linked/);
  expect(markup).not.toContain('data-eid="data.equity.refused"');
});

test("with the offer and the class's sheet in hand but the link forms on their way the panel stays its frame", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } }, false);
  expect(markup).toContain('data-eid="cap.equity.frame"');
  expect(markup).not.toContain('data-eid="data.equity"');
});

test("the hello's refetch of both reads keeps the sheet; no frame returns", () => {
  const markup = shown({ "data/coverage": { data: coverage, fetching: true }, "data/coverage/equity": { data: equity, fetching: true } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('.frame"');
});

test("a refused class sheet draws the sheet without its dates and says why", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { error: new Error("busy") } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).toContain('data-eid="data.equity.refused"');
  expect(markup).toContain("busy");
});

test("a refetch refused while the class's dates are held keeps the sheet and says nothing of it", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity, error: new Error("busy") } });
  expect(markup).toContain('data-eid="data.equity"');
  expect(markup).not.toContain('data-eid="data.equity.refused"');
});

test("a refused offer says Taji could not read it, never a frame forever", () => {
  const markup = shown({ "data/coverage": { error: new Error("kernel busy") } });
  expect(markup).toContain("Taji could not read what your providers offer.");
  expect(markup).toContain("kernel busy");
  expect(markup).not.toContain('.frame"');
});

test("a refused link/forms read says why in each class panel, never an empty frame", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity }, "link/forms": { error: new Error("kernel busy") } }, false);
  expect(markup).toContain('data-eid="cap.equity.refused"');
  expect(markup).toContain("Taji could not read its link forms: kernel busy");
  expect(markup).not.toContain('.frame"');
});

/** A provider's page over `link`, whose `forms` and plugin rows are the fixtures'. */
function pageOf(provider: string, kind: "venue" | "data", link: object) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <ProviderPage provider={provider} kind={kind} link={link as LinkNode} node={coverage as never} panels={panels as never} onBack={() => {}} onMatrix={() => {}} />
    </QueryClientProvider>,
  );
}

test("a provider's page ends on the licence, the no-warranty notice and the source link", () => {
  for (const [provider, kind] of [["alpaca", "venue"], ["databento", "data"]] as const) {
    const markup = pageOf(provider, kind, linked);
    expect(markup).toContain('data-eid="prov.page.licence"');
    expect(markup).toContain("Apache-2.0");
    expect(markup).toContain("no warranty");
    expect(markup).toContain('href="https://github.com/TajiAI/Taji"');
  }
});

test("the Allocated column draws only while some account has capital allocated", () => {
  const base = linked.accounts.find((row) => row.brokerage === "alpaca")!;
  const withUsd = (usd: string) => ({ ...linked, accounts: [{ ...base, allocated_usd: usd }] });
  expect(pageOf("alpaca", "venue", withUsd("0"))).not.toContain("Allocated");
  expect(pageOf("alpaca", "venue", withUsd("10000"))).toContain("Allocated");
});

test("a string tier draws as a label, with Check again on a venue and not on a data provider", () => {
  const venue = pageOf("alpaca", "venue", linked);
  expect(venue).toContain("Basic");
  expect(venue).toContain("Check again");
  const data = pageOf("databento", "data", linked);
  expect(data).toContain("Monthly plan");
  expect(data).not.toContain("Check again");
});

test("a venue whose plan was never detected draws Unknown with Check again; a data provider with no tier draws no plan", () => {
  const undetected = { ...linked, venues: { alpaca: { ...linked.venues.alpaca, tier: null } } };
  const venue = pageOf("alpaca", "venue", undetected);
  expect(venue).toContain("Unknown");
  expect(venue).toContain("Check again");
  expect(pageOf("fred", "data", linked)).not.toContain('data-eid="prov.page.plan"');
});

test("an object tier draws the per-class table, one row per class", () => {
  const markup = pageOf("massive", "data", { ...linked, data: { ...linked.data, massive: { tier: { equity: "realtime", option: "refused", index: null }, live: true } } });
  expect(markup).toContain('data-eid="prov.page.plan"');
  expect(markup).toContain("realtime");
  expect(markup).toContain("refused");
  expect(markup).toContain("unknown");
  expect(markup).not.toContain("Check again");
});

test("a re-link button reads the form's redo; a sign-in due shows from refresh_by_utc, whichever the plugin", () => {
  const own = (over: object) => ({ ...linked, venues: { alpaca: { ...linked.venues.alpaca, source: "vault", ...over } } });
  expect(pageOf("alpaca", "venue", own({}))).toContain("Replace key");
  expect(pageOf("alpaca", "venue", own({ method: "oauth", refresh_by_utc: 1788000000, relink: true }))).toContain("sign in again");
});

/** The first link's cards over `link/forms` narrowed to `plugins`: nothing linked, so the cards are the page. */
function firstBoard(keep: (form: (typeof forms.forms)[number]) => boolean, voice: object[] = []) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "voice"], voice);
  client.setQueryData(["read", "link/forms"], { forms: forms.forms.filter(keep) });
  client.setQueryData(["read", "plugins"], root.plugins);
  // The offer with nothing linked.
  client.setQueryData(["read", "data/coverage"], JSON.parse(JSON.stringify(coverage), (name, value) => (name === "linked" ? false : value)));
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
}

test("the paper hint shows only over a paper-offering board, every form card is a name and one Link button under two groups, the keyless ones one line", () => {
  const live = firstBoard((one) => one.env === "live", []);
  expect(live).toContain('data-eid="first.link"');
  expect(live).not.toContain("Start on paper");
  const all = firstBoard(() => true, []);
  expect(all).toContain("Start on paper where you can. Your keys stay sealed in your vault on this device.");

  // one Link button per form card, paper where offered, no Paper/Live buttons, no live-only tag.
  expect(all).not.toMatch(/aria-label="[^"]*(Paper|Live)"/);
  expect(all).not.toContain("data-env=");
  for (const [key, form] of [
    ["alpaca", "alpaca-paper"],
    ["ibkr", "ibkr-paper"],
    ["tradovate", "tradovate-demo"],
    ["schwab", "schwab"],
    ["robinhood-agentic", "robinhood-agentic"],
  ] as const) {
    expect(all).toContain(`data-eid="first.${key}.${form}"`);
    expect(all).toContain(`data-form="${form}"`);
    expect(all).toContain(`aria-label="Link ${named(key)}"`);
  }
  expect(all).not.toContain('data-form="alpaca-live"');
  expect(all).not.toContain('data-form="ibkr-live"');
  expect(all).not.toContain('data-form="tradovate-live"');
  expect(all).not.toContain("Live only");
  const buttonMatches = [...all.matchAll(/<button[^>]*data-form="[^"]*"[^>]*>/g)];
  expect(buttonMatches.length).toBe(11);

  // a tile is a name and a Link; what it offers is its tip's, never the card's.
  expect(all).not.toContain("<dl");
  expect(all).not.toContain("fl-offer");
  expect(all).not.toContain("<dt>");
  expect(all).toMatch(/<[^>]*data-eid="first\.alpaca\.name"[^>]*tabindex="0"|<[^>]*tabindex="0"[^>]*data-eid="first\.alpaca\.name"/);
  expect(all).not.toContain('data-eid="page.purpose"');

  // two groups, Brokerages with its caption; Compare under the cards, before .fl-chan.
  expect(all).toContain('data-eid="first.brokerages"');
  expect(all).toContain("Trade through one. Its market data comes with it.");
  expect(all).toContain('data-eid="first.data"');
  expect(all).toContain("Data only");
  expect(all).not.toContain("Market data and research");
  expect(all.indexOf('data-eid="first.data"')).toBeLessThan(all.indexOf('data-eid="first.compare"'));
  expect(all.indexOf('data-eid="first.compare"')).toBeLessThan(all.indexOf('class="fl-chan"'));

  // Keyless providers linked (as a fresh kernel answers) are cards under Already on, with no Link.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  const freshCov = JSON.parse(JSON.stringify(coverage));
  for (const row of freshCov.execution) row.linked = false;
  for (const row of freshCov.data) row.linked = row.provider === "edgar" || row.provider === "yahoo";
  client.setQueryData(["read", "data/coverage"], freshCov);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  const fresh = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
  expect(fresh).toContain('data-eid="first.on"');
  expect(fresh).toContain("No key needed.");
  expect(fresh).toContain('data-eid="first.edgar"');
  expect(fresh).toContain('data-eid="first.yahoo"');
  expect(fresh).not.toContain('aria-label="Link SEC EDGAR"');
  expect(fresh).not.toContain('aria-label="Link Yahoo Finance"');
  expect(fresh.indexOf('data-eid="first.on"')).toBeLessThan(fresh.indexOf('data-eid="first.compare"'));
});

test("the head says in plain words what is linked and what is free, one link opens the data terms, and no terms text draws on the page", () => {
  const markup = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } });
  expect(markup).toMatch(/data-eid="connections.sum">\d+ linked · \d+ free data sources on</);
  expect(markup).toContain('data-eid="connections.terms"');
  for (const row of root.plugins as { terms?: string }[]) if (row.terms) expect(markup.replaceAll("&#x27;", "'")).not.toContain(row.terms);
});

test("no empty state tells a user to run `taji-link`", () => {
  expect(shown({ "data/coverage": { data: coverage } })).not.toContain("taji-link");
});

/** The Agent approvals switches' values of a venue's page over a paper row then a live one. */
function approvalSwitches(paper: boolean, live: boolean) {
  const base = linked.accounts.find((row) => row.brokerage !== "sim")!;
  const rows = [
    { ...base, approvals: paper },
    { ...base, id: `${base.brokerage}_live_0000`, live: true, approvals: live },
  ];
  const markup = pageOf(base.brokerage, "venue", { ...linked, accounts: rows });
  return [...markup.matchAll(/aria-checked="(true|false)" data-eid="prov\.page\.approvals"/g)].map((one) => one[1]);
}

test("Agent approvals draws a switch on a paper and a live row, each at the row's value", () => {
  expect(approvalSwitches(false, true)).toEqual(["false", "true"]);
  expect(approvalSwitches(true, false)).toEqual(["true", "false"]);
});

test("a coverage row carrying unseated draws Not running with its reason and no switch", () => {
  const unseated = "yahoo is not running: no Python: empty";
  const withUnseated = {
    ...coverage,
    data: coverage.data.map((row) => (row.provider === "yahoo" ? { ...row, linked: false, unseated } : row)),
  };
  const markup = shown({ "data/coverage": { data: withUnseated }, "data/coverage/equity": { data: equity } });
  expect(markup).toContain("Not running");
  expect(markup).toContain("mark failed");
  expect(markup).toContain(unseated);
  expect(markup.toLowerCase()).not.toContain('aria-label="turn off yahoo"');
  expect(markup.toLowerCase()).not.toContain('aria-label="turn on yahoo"');
});

const DOWN = { state: "live", last_tick_utc: null, upstreams: [], down: [{ provider: "edgar", reason: "Sign in to EDGAR in its window", reopen: true }] };
/** `key`'s row in the providers list. */
const rowOf = (markup: string, key: string) => markup.match(new RegExp(`<tr[^>]*data-eid="prov\\.${key}"[\\s\\S]*?</tr>`))![0];
const text = (markup: string) => markup.replace(/<[^>]*>/g, "");

test("a keyless row on and down says the kernel's reason as a status, with Reopen where it reopens; Yahoo's row is unchanged", () => {
  const reads = { "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity } };
  const markup = shown({ ...reads, "data/liveness": { data: DOWN } });
  const edgar = rowOf(markup, "edgar");
  expect(edgar).toMatch(/role="status"[^>]*>Sign in to EDGAR in its window/);
  expect(edgar).toContain('data-eid="prov.edgar.reopen"');
  expect(text(rowOf(markup, "yahoo"))).toBe(text(rowOf(shown(reads), "yahoo")));
  const noReopen = shown({ ...reads, "data/liveness": { data: { ...DOWN, down: [{ ...DOWN.down[0]!, reopen: false }] } } });
  expect(rowOf(noReopen, "edgar")).toContain("Sign in to EDGAR in its window");
  expect(rowOf(noReopen, "edgar")).not.toContain('data-eid="prov.edgar.reopen"');
});

test("the same row off says neither its reason nor Reopen", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, data] of Object.entries({ "link/forms": forms, plugins: root.plugins, "data/coverage": coverage, "data/coverage/equity": equity, "data/liveness": DOWN })) client.setQueryData(["read", path], data);
  const off = { ...linked, data: { ...linked.data, edgar: { tier: null, expired: false, enabled: false } } } as unknown as LinkNode;
  const edgar = rowOf(
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Connections link={off} onAgent={() => {}} />
      </QueryClientProvider>,
    ),
    "edgar",
  );
  expect(edgar).not.toContain("Sign in to EDGAR");
  expect(edgar).not.toContain("reopen");
});

test("on the first run a keyless provider that is off is a Data only card with Turn on, not Already on", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  const freshCov = JSON.parse(JSON.stringify(coverage));
  for (const row of freshCov.execution) row.linked = false;
  for (const row of freshCov.data) row.linked = row.provider === "edgar" || row.provider === "yahoo";
  client.setQueryData(["read", "data/coverage"], freshCov);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {}, data: { edgar: { tier: null, expired: false, enabled: false } } } as LinkNode;
  const board = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
  const section = (eid: string) => board.slice(board.indexOf(`data-eid="${eid}"`), board.indexOf("</section>", board.indexOf(`data-eid="${eid}"`)));
  expect(section("first.data")).toContain('data-eid="first.edgar.on"');
  expect(section("first.data")).toContain(">Turn on<");
  expect(section("first.on")).not.toContain('data-eid="first.edgar"');
  expect(section("first.on")).toContain('data-eid="first.yahoo"');
});

test("a keyless provider's page says its down reason as its status line while down", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/liveness"], DOWN);
  const page = (key: string) =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <ProviderPage provider={key} kind="data" link={linked as unknown as LinkNode} node={coverage as never} panels={panels as never} onBack={() => {}} onMatrix={() => {}} />
      </QueryClientProvider>,
    );
  expect(page("edgar")).toMatch(/data-eid="prov.page.status"[^>]*>Sign in to EDGAR in its window</);
  expect(page("yahoo")).toMatch(/data-eid="prov.page.status"[^>]*>On · no key needed</);
});

const arm = (patch: Partial<ChannelRow>): ChannelRow => ({ id: "discord", name: "Discord", fields: ["token"], inbound: true, state: "unlinked", error: null, qr: null, code: null, pair: null, owner: null, last_sent_utc: null, ...patch });
const ET = "America/New_York";

test("an unlinked channel's caption says what it gives", () => {
  expect(caption(arm({}), ET)).toBe("Alerts, and your agent from your phone");
  expect(caption(arm({ id: "webhook", inbound: false }), ET)).toBe("Alerts only");
});

test("a pairing, locked or failed channel's caption says so", () => {
  expect(caption(arm({ state: "pairing" }), ET)).toBe("Not paired: click for a new code");
  expect(caption(arm({ state: "locked" }), ET)).toBe("Unlock your vault to send");
  expect(caption(arm({ state: "linked", error: "the URL answered 404 Not Found", last_sent_utc: 1 }), ET)).toBe("the URL answered 404 Not Found");
});

test("a linked channel's caption is its last send in the display zone, the time today and the date before", () => {
  expect(caption(arm({ state: "linked" }), ET)).toBe("Nothing sent yet");
  const now = Date.UTC(2026, 9, 1, 17, 7) / 1000;
  setSystemTime(new Date(now * 1000));
  try {
    const time = new Date(now * 1000).toLocaleTimeString("en-US", { timeZone: ET, hour12: false, hour: "2-digit", minute: "2-digit" });
    expect(caption(arm({ state: "linked", last_sent_utc: now }), ET)).toBe(`Last sent ${time}`);
    expect(caption(arm({ state: "linked", last_sent_utc: Date.UTC(2026, 8, 29, 18, 2) / 1000 }), ET)).toBe("Last sent Sep 29");
  } finally {
    setSystemTime();
  }
});

test("a linked channel row draws its bound owner and omits it when unbound or not linked", async () => {
  const Channels = (await import("./Channels")).default;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "channels"], [
    arm({ id: "discord", name: "Discord", state: "linked", owner: "alice#1234" }),
    arm({ id: "slack", name: "Slack", state: "linked", error: "token revoked", owner: "U01ABC" }),
    arm({ id: "webhook", name: "Webhook", inbound: false, state: "linked", owner: null }),
    arm({ id: "imessage", name: "iMessage", state: "locked", owner: "+15550001111" }),
  ]);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Channels />
    </QueryClientProvider>,
  );
  expect(markup).toContain('data-eid="chan.discord.owner"');
  expect(markup).toContain("Bound to alice#1234");
  expect(markup).toContain('data-eid="chan.slack.owner"');
  expect(markup).toContain("Bound to U01ABC");
  expect(markup).not.toContain('data-eid="chan.webhook.owner"');
  expect(markup).not.toContain('data-eid="chan.imessage.owner"');
});

test("the page's heading takes focus when the window opens the page", () => {
  expect(shown({})).toContain('<h1 tabindex="-1" data-eid="page.title">Connections</h1>');
});

const handed = (plugin: string, form: string, state: Hand["state"], name = "Claude"): Flow => ({
  title: plugin,
  plugin,
  form,
  prompt: null,
  steps: [{ id: "key", kind: "do", title: "Key", say: "", open: null, fails: [], done: false, yours: false }],
  carried: [],
  done: false,
  at: null,
  after: null,
  after_open: null,
  can: null,
  hand: { session: "s1", agent: "claude", name, state, why: null, last: null, flow: form },
});

test("a handed flow wears HandStrip's row on the providers list, Economic row, and first link's cards, and leaves rows unchanged with no flows", () => {
  const flows: FlowsNode = {
    "ibkr-paper": handed("ibkr", "ibkr-paper", "working", "Claude"),
    "schwab": handed("schwab", "schwab", "asking", "Claude"),
    "fred": handed("fred", "fred", "needs_you", "Claude"),
  };
  const page = shown({ "data/coverage": { data: coverage }, "data/coverage/equity": { data: equity }, flows: { data: flows } });
  const ibkrRow = page.slice(page.indexOf('data-eid="prov.ibkr"'), page.indexOf('data-eid="prov.schwab"'));
  expect(ibkrRow).toContain('data-eid="hand.ibkr-paper"');
  expect(ibkrRow).toContain('class="hand hand-row" data-state="working"');
  expect(ibkrRow).toContain("Claude · Working");
  expect(ibkrRow).not.toContain('data-eid="prov.ibkr.link"');

  const schwabRow = page.slice(page.indexOf('data-eid="prov.schwab"'), page.indexOf('data-eid="prov.tradovate"'));
  expect(schwabRow).toContain('data-eid="hand.schwab"');
  expect(schwabRow).toContain('data-state="asking"');
  expect(schwabRow).toContain("Claude · Needs approval");

  const econ = page.slice(page.indexOf('data-eid="data.economic"'));
  expect(econ).toContain('data-eid="hand.fred"');
  expect(econ).toContain('data-state="needs_you"');
  expect(econ).toContain("Claude · Waiting on you");

  // With no flows read, every row is as before.
  const plain = shown({ "data/coverage": { data: coverage } });
  expect(plain).not.toContain('data-eid="hand.');

  // The first link's cards: a handed provider's card draws the hand's row on its own line instead of its Link button.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], JSON.parse(JSON.stringify(coverage), (name, value) => (name === "linked" ? false : value)));
  client.setQueryData(["read", "flows"], flows);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  const board = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
  const ibkrCard = board.slice(board.indexOf('data-eid="first.ibkr"'), board.indexOf('data-eid="first.schwab"'));
  expect(ibkrCard).toContain('data-eid="hand.ibkr-paper"');
  expect(ibkrCard).toContain("Claude · Working");
  expect(ibkrCard).not.toContain('data-eid="first.ibkr.ibkr-paper"');
});

/** The first link's cards over `flows` and, when given, `agent/adapters`. */
function boardWith(flows: FlowsNode, agents?: object[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], JSON.parse(JSON.stringify(coverage), (name, value) => (name === "linked" ? false : value)));
  client.setQueryData(["read", "flows"], flows);
  if (agents) client.setQueryData(["read", "agent/adapters"], agents);
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Connections link={none} onAgent={() => {}} />
    </QueryClientProvider>,
  );
}

test("the first link's title row ends in the agent's face and Ask on the first flow, its pill once handed, and nothing while a card is handed", () => {
  const prompted: Flow = { ...handed("first", "first", "working"), plugin: null as unknown as string, steps: [], prompt: "Link my first provider.", hand: null };
  const agents = [
    { id: "claude", name: "Claude Code", installed: true, last: true },
    { id: "codex", name: "Codex", installed: false, last: false },
  ];
  const head = (markup: string) => markup.slice(markup.indexOf('class="fl-head"'), markup.indexOf('fl-sub"'));
  const foot = (markup: string) => markup.slice(markup.indexOf('data-eid="first.route"'));

  const asking = boardWith({ first: prompted }, agents);
  expect(head(asking)).toContain('data-eid="first.agent.one"');
  expect(head(asking)).toContain("Claude Code");
  expect(head(asking)).toContain('data-eid="first.agent.ask"');
  expect(head(asking)).not.toContain('data-eid="hand.first"');

  const asked = boardWith({ first: { ...prompted, hand: { session: "s1", agent: "claude", name: "Claude Code", state: "asking", why: null, last: null, flow: "first" } } }, agents);
  expect(head(asked)).toContain('data-eid="hand.first"');
  expect(head(asked)).toContain('data-state="asking"');
  expect(head(asked)).toContain("Claude Code · Needs approval");
  expect(head(asked)).not.toContain('data-eid="first.agent.ask"');

  // Passed: the pill stands on the picked card, the head draws nothing, and the foot names the agent again.
  const passed = boardWith({ first: prompted, "alpaca-paper": handed("alpaca", "alpaca-paper", "working", "Claude Code") }, agents);
  expect(head(passed)).not.toContain('data-eid="first.agent');
  expect(head(passed)).not.toContain('data-eid="hand.');
  expect(passed.slice(passed.indexOf('data-eid="first.alpaca"'))).toContain('data-eid="hand.alpaca-paper"');
  expect(foot(passed)).toContain("Or ask your agent to link one");

  // No agent installed, or no prompt (something is linked): no act.
  expect(head(boardWith({ first: prompted }, agents.map((one) => ({ ...one, installed: false }))))).not.toContain("first.agent");
  expect(head(boardWith({ first: { ...prompted, prompt: null } }, agents))).not.toContain("first.agent");
});

test("a handed flow wears HandStrip's row on its channel row and provider-page stage row", async () => {
  const Channels = (await import("./Channels")).default;
  const flows: FlowsNode = {
    "discord": handed("discord", "discord", "working", "Claude"),
    "alpaca-paper": handed("alpaca", "alpaca-paper", "stopped", "Claude"),
  };
  const chanClient = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  chanClient.setQueryData(["read", "link/forms"], forms);
  chanClient.setQueryData(["read", "channels"], [arm({ id: "discord", name: "Discord" })]);
  chanClient.setQueryData(["read", "flows"], flows);
  const chanMarkup = renderToStaticMarkup(
    <QueryClientProvider client={chanClient}>
      <Channels />
    </QueryClientProvider>,
  );
  expect(chanMarkup).toContain('data-eid="hand.discord"');
  expect(chanMarkup).toContain("Claude · Working");
  expect(chanMarkup).not.toContain('data-eid="chan.discord.link"');

  const provClient = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  provClient.setQueryData(["read", "link/forms"], forms);
  provClient.setQueryData(["read", "plugins"], root.plugins);
  provClient.setQueryData(["read", "flows"], flows);
  const provMarkup = renderToStaticMarkup(
    <QueryClientProvider client={provClient}>
      <ProviderPage provider="alpaca" kind="venue" link={{ ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode} node={coverage as never} panels={panels as never} onBack={() => {}} onMatrix={() => {}} />
    </QueryClientProvider>,
  );
  const paperStage = provMarkup.slice(provMarkup.indexOf('data-eid="prov.page.stage.paper"'), provMarkup.indexOf('data-eid="prov.page.stage.live"'));
  expect(paperStage).toContain('data-eid="hand.alpaca-paper"');
  expect(paperStage).toContain('data-state="stopped"');
  expect(paperStage).toContain("Claude · Stopped");
  expect(paperStage).not.toContain(">Link<");
});

test("the Vault card's rows, the Vault, Remote Control and the Recorder, draw no box on hover or once picked; the open one an accent edge", () => {
  const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");
  expect(css).toContain('.connections :is([data-eid="vault.list"],[data-eid="remote.list"],[data-eid="recorder.list"]) .tbl tbody tr:is(:hover,[aria-current="true"]){background:none}');
  expect(css).toContain('.connections :is([data-eid="vault.list"],[data-eid="recorder.list"]) .tbl tbody tr[aria-current="true"] td:first-child::before{content:"";position:absolute;left:calc(-1 * var(--sp-12));top:var(--sp-12);bottom:var(--sp-12);width:2px;border-radius:var(--r-pill);background:var(--accent)}');
});

// The composer's "Link a voice provider in Connections." opens a page that lists the voice providers even with nothing linked.
test("the first link's page lists the voice providers beside the channels", () => {
  const openai = { id: "openai", name: "OpenAI", state: "unlinked", error: null, fields: ["api_key"] };
  const board = firstBoard(() => true, [openai]);
  expect(board).toContain('data-eid="voice.list"');
  expect(board.indexOf('class="fl-chan"')).toBeLessThan(board.indexOf('data-eid="voice.list"'));
});
