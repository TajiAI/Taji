// The Plugins sheet in a DOM, found by role and name: the search over every section and its ask of the agent, a row's page,
// a tool's detail and its Add, Yours and its acts, and where the focus and Escape go.
import { answered, press, quiet, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import built from "../../../engine/crates/taji/tests/fixtures/wire/plugins.json";
import wire from "../../../engine/crates/taji/tests/fixtures/wire/root.json";

registerDom("http://localhost/app/");
const DESK = wire.active;
const CHART = `desk/${DESK}/chart/1`;
/** What each read answers: `{status, body}` in `refused`, else its value, else a 404; `held` ones answer once `release`d. */
let reads: Record<string, unknown> = {};
let refused: Record<string, { status: number; body: unknown }> = {};
let held: string[] = [];
const waiting: (() => void)[] = [];
const release = () => {
  held = [];
  for (const go of waiting.splice(0)) go();
};
const posts: { route: string; body: unknown }[] = [];
/** The looks for agent apps installed since Taji started. */
let detects = 0;
/** The kernel's answer to a post, by route; any other is 200. */
type Answer = { status: number; body: unknown };
let answers: Record<string, () => Answer | Promise<Answer>> = {};
globalThis.fetch = (async (input: string, init?: RequestInit) => {
  const [, kind, path] = /\/(read|verb)\/(.*)$/.exec(String(input))!;
  if (kind === "verb") {
    if (path === "agent/detect") detects += 1;
    else if (path !== "ui/settings/set") posts.push({ route: path!, body: JSON.parse(String(init!.body)) });
    const { status, body } = (await answers[path!]?.()) ?? { status: 200, body: {} };
    return Response.json(body, { status });
  }
  if (held.includes(path!)) await new Promise<void>((go) => waiting.push(go));
  const no = refused[path!];
  if (no) return Response.json(no.body, { status: no.status });
  return Response.json(reads[path!] ?? { error: "not_found" }, { status: reads[path!] === undefined ? 404 : 200 });
}) as unknown as typeof fetch;

const opened: [string, string | undefined][] = [];
// The link sheet as far as this reads it: an open that a test closes.
let linking = false;
const wakes = new Set<() => void>();
const setLinking = (to: boolean) => {
  linking = to;
  for (const wake of wakes) wake();
};
const { act, createElement, useSyncExternalStore } = await import("react");
mock.module("../link/Sheet", () => ({
  openLink: (form: string, target?: string) => {
    opened.push([form, target]);
    setLinking(true);
  },
  useLinkOpen: () => useSyncExternalStore((wake) => (wakes.add(wake), () => void wakes.delete(wake)), () => linking),
  unlockAgain: () => {},
}));
const pages: unknown[] = [];
mock.module("../connections/Page", () => ({ pick: (next: unknown) => void pages.push(next) }));

const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { bindShell } = await import("@taji/plugin/host");
const { setProviders } = await import("@taji/kit/link/forms");
const { draftOf, flushDrafts, keepDraft } = await import("../agent/drafts");
const { default: Apps } = await import("./Apps");
const { openApps, closeApps } = await import("./apps/store");
await import("./apps/Body");

const plugin = (id: string, name: string, source: string, more: object = {}) => ({ id, name, version: "1.0.0", source, enabled: true, reason: null, ...more });
const SHOT = { src: "/plugin/taji-gex/shot/0", caption: "Call wall and put wall on SPX" };
const GEX = plugin("taji-gex", "GEX", "build", {
  card: { value: "Dealer gamma levels by strike." },
  details: { text: "Where dealers hedge.\n\nRead it beside price.", shots: [SHOT] },
  layers: [
    { id: "gex.levels", label: "GEX levels", readiness: [{ class: "equity", missing: [], sentence: "Ready: chains from Alpaca" }] },
    { id: "gex.curve", label: "GEX curve", readiness: [{ class: "equity", missing: [{ product: "chain", providers: ["schwab"], span: "now" }], sentence: "Needs option chains on equities: link Schwab" }] },
  ],
  verbs: [{ route: "desk/{desk}/taji-gex/backfill", name: "gex_backfill", description: "Buy and store a symbol's chain days from a date." }],
  sidecars: [{ name: "fetch", confined: true }],
  sandbox: "bubblewrap",
  data_budget: "25",
  spent_usd: "3.2",
});
const FLOW = plugin("taji-orderflow", "Order flow", "build", { card: { value: "Book heatmap, footprint and delta." }, layers: [{ id: "flow.heat", label: "Heatmap" }] });
const BRIEF = plugin("brief", "Brief", "installed", { publisher: "Acme", ui: { panes: [{ kind: "brief.today", label: "Today's brief" }], trades: true } });
const LEVELS = plugin("levels", "Levels", "written", { written: { head: 2, seated: 2, hosts: ["a.example.com"] }, layers: [{ id: "levels", label: "Levels" }] });
const HELLO = plugin("hello", "Hello", "dev", { ui: { panes: [{ kind: "hello.pane", label: "Hello" }] } });
const TIDE = {
  id: "tide", name: "Tide", version: "0.3.0", publisher: "Gate", description: "Tide tables beside your chart.", details_text: null, panes: ["Tides"], installed: null, refused: null,
  lines: ["Tide (tide) 0.3.0, published by Gate.", "Connects to api.tide.example."],
};
const channel = (id: string, name: string, state: string) => ({ id, name, fields: [], inbound: true, state, error: null, qr: null, code: null, pair: null, owner: null, last_sent_utc: null });
const LAYOUT = {
  layout: { kind: "tree", value: { root: { stack: { id: 1, panes: [1], active: 1 } }, focused: 1 } },
  panes: [{ paneId: 1, kind: "chart", symbol: "equity:AAPL", timeframe: "5m", props: {}, link: null }],
  popup: null,
  chart_pane_id: 1,
};
/** Alpaca linked, the other providers not; Discord paired, OpenAI heard; Claude Code connected; a chart focused. */
const WORLD = {
  ui: {},
  plugins: [...built.filter((row) => row.source === "build"), GEX, FLOW, BRIEF, LEVELS, HELLO],
  "plugins/index": [TIDE],
  "data/coverage": coverage,
  "link/forms": forms,
  link: wire.link,
  agent: wire.agent,
  channels: [channel("discord", "Discord", "linked"), channel("slack", "Slack", "unlinked")],
  voice: [
    { id: "openai", name: "OpenAI", state: "linked", fields: ["key"], error: null, voices: [] },
    { id: "gemini", name: "Gemini", state: "unlinked", fields: ["key"], error: null, voices: [] },
  ],
  desks: wire.desks,
  [`desk/${DESK}/layout`]: LAYOUT,
  [`${CHART}/view`]: { symbol: "equity:AAPL" },
  [`${CHART}/indicators`]: [],
  [`desk/${DESK}/catalog?kind=indicator,layer`]: { rows: [{ id: "gex.levels", kind: "layer", indicator: { defaults: { strikes: 40 } } }] },
};

let root: ReturnType<typeof createRoot> | null = null;
const views: string[] = [];
/** What the host's note said. */
const notes: string[] = [];
let unbind = () => {};
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  for (const list of [opened, posts, pages, views, notes]) list.length = 0;
  reads = structuredClone(WORLD);
  setProviders(WORLD.plugins as never);
  refused = {};
  release();
  answers = {};
  detects = 0;
  keepDraft(DESK, { text: "" });
  unbind = bindShell({ openView: (next: string) => void views.push(next), say: (note: string) => void notes.push(note) } as never);
});
afterEach(async () => {
  unbind();
  await act(async () => setLinking(false));
  await act(async () => closeApps());
  await act(async () => root?.unmount());
  root = null;
});

const settle = () => (held.length ? until(() => true) : answered(queryClient));
async function show() {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Apps))));
  await act(async () => openApps());
  await settle();
}

const TAGS = { button: 'button:not([role="tab"])', tab: '[role="tab"]', searchbox: '[role="searchbox"]', heading: "h2,h3,h4", dialog: '[role="dialog"]', alert: '[role="alert"]', region: "section[aria-label]", img: "img[alt]:not([alt=''])" };
const nameOf = (one: Element) => (one.getAttribute("aria-label") ?? one.getAttribute("alt") ?? one.textContent!).trim();
type Name = string | RegExp;
const named = (one: Element, name: Name) => (typeof name === "string" ? nameOf(one) === name : name.test(nameOf(one)));
/** What the document holds of a role by its name; a tile's name runs on into its line, so it is asked for by a pattern. */
const query = (role: keyof typeof TAGS, name: Name, within: ParentNode = document) => [...within.querySelectorAll<HTMLElement>(TAGS[role])].find((one) => named(one, name)) ?? null;
/** Whether `query` finds one: an element in an assertion prints its whole tree when it fails. */
const has = (role: keyof typeof TAGS, name: Name, within?: ParentNode) => query(role, name, within) !== null;
const get = (role: keyof typeof TAGS, name: Name, within?: ParentNode) => {
  const one = query(role, name, within);
  if (!one) throw new Error(`no ${role} named ${name}`);
  return one;
};
const click = async (role: keyof typeof TAGS, name: Name, within?: ParentNode) => {
  await press(get(role, name, within));
  await settle();
};
const field = () => get("searchbox", "Search, or say what you want made") as HTMLInputElement;
const typed = () => (query("searchbox", "Search, or say what you want made") as HTMLInputElement | null)?.value;
const type = async (words: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(), words);
    field().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await settle();
};
const escape = async () => {
  await press(document.activeElement ?? document.body, "Escape");
  await settle();
};
const open = () => document.querySelector('[data-eid="apps"]') !== null;
/** The section heads drawn, in order. */
const heads = () => [...document.querySelectorAll('[data-eid="apps"] section[data-eid^="apps.sec."]')].map(nameOf);
const text = (eid: string) => document.querySelector(`[data-eid="${eid}"]`)?.textContent ?? null;

test("it opens on Discover with the search focused: every category's section, four tools before All, a keyless source on the quiet line", async () => {
  await show();
  expect(nameOf(get("heading", "Plugins"))).toBe("Plugins");
  expect(document.activeElement === field()).toBe(true);
  expect(get("tab", "Discover").getAttribute("aria-selected")).toBe("true");
  expect(heads()).toEqual(["Tools", "Brokers", "Market data", "Agents", "Reach you", "Voice"]);
  const tools = get("region", "Tools");
  expect(tools.querySelectorAll("li")).toHaveLength(4);
  expect(has("button", /^Turn/, tools)).toBe(false);
  expect(text("prov.alpaca")).toContain("Linked, paper");
  expect(has("button", "Link TradeStation")).toBe(true);
  expect(text("apps.free")).toStartWith("On already, no account");
  await click("button", "All 6 tools");
  expect(get("tab", "Tools").getAttribute("aria-selected")).toBe("true");
  expect(document.querySelectorAll('[data-eid="apps.sec.tools"] li')).toHaveLength(6);
  await click("tab", "Voice");
  expect(heads()).toEqual(["Voice"]);
  expect(detects).toBe(1);
  expect(text("voice.openai")).toContain("Linked");
});

test("the search filters the rows of every section by name, line and category word, the best name first", async () => {
  await show();
  await type("flow");
  expect(heads()).toEqual(["Tools", "Market data"]);
  expect(text("apps.sec.tools")).toContain("Order flow");
  expect(text("apps.sec.tools")).not.toContain("GEX");
  expect(text("apps.sec.data")).toContain("Unusual Whales");
  expect(text("apps.sec.data")).not.toContain("Massive");
  expect(text("apps.ask")).toContain("Ask your agent to make it");
  // With matches the ask is the last row, not the page's one act.
  await press(field(), "Enter");
  expect(open()).toBe(true);
  await type("broker");
  expect(heads()).toEqual(["Brokers"]);
  await type("discord");
  expect(heads()).toEqual(["Reach you"]);
  // A held plugin no category draws is found under its place in Yours.
  await type("tide");
  expect(heads()).toEqual(["Tools"]);
  await type("");
  expect(heads()).toHaveLength(6);
});

test("nothing matching leaves the ask alone, and Return drafts its words before the trader's own, unsent", async () => {
  keepDraft(DESK, { text: "size it at one lot" });
  flushDrafts();
  await show();
  await type("alert me when IV rank crosses 50");
  expect(heads()).toEqual([]);
  expect(text("apps.ask")).toContain("alert me when IV rank crosses 50");
  await press(field(), "Enter");
  await settle();
  expect(open()).toBe(false);
  expect(draftOf(DESK).text).toBe("alert me when IV rank crosses 50\nsize it at one lot");
  expect(posts).toEqual([]);
});

test("with no agent connected the ask connects one, and keeps the words", async () => {
  reads.agent = { ...wire.agent, platforms: wire.agent.platforms.map((one) => ({ ...one, current: false })) };
  await show();
  await type("a tide clock");
  await click("button", "Connect an agent to have it made");
  expect(get("tab", "Agents").getAttribute("aria-selected")).toBe("true");
  expect(heads()).toEqual(["Agents"]);
  expect(field().value).toBe("a tide clock");
  expect(draftOf(DESK).text).toBe("");
});

test("a broker's row opens its page in Connections, a keyless source's name its own, and a row's Link the link sheet", async () => {
  await show();
  await click("button", "Open Schwab");
  expect(pages).toEqual([{ kind: "provider", key: "schwab" }]);
  expect(views).toEqual(["connections"]);
  expect(open()).toBe(false);
  await act(async () => openApps());
  await settle();
  await click("button", "Coinbase");
  expect(pages.at(-1)).toEqual({ kind: "provider", key: "coinbase" });
  await act(async () => openApps());
  await settle();
  await press(document.querySelector('[data-eid="voice.gemini.link"]')!);
  expect(opened).toEqual([["gemini", undefined]]);
  expect(open()).toBe(false);
  await act(async () => setLinking(false));
  expect(open()).toBe(true);
});

test("a tool's detail adds a layer to the focused chart with its defaults, then says it is there", async () => {
  answers[`${CHART}/add_indicator`] = () => {
    reads[`${CHART}/indicators`] = [{ definition: { id: "gex.levels" } }];
    return { status: 200, body: { ok: true } };
  };
  await show();
  await click("button", /^GEX/);
  expect(has("heading", "GEX")).toBe(true);
  expect(has("heading", "On your chart")).toBe(true);
  expect(text("apps.detail.layer.gex.curve")).toContain("Needs option chains on equities: link Schwab");
  await click("button", "Add GEX levels");
  expect(posts).toEqual([{ route: `${CHART}/add_indicator`, body: { definition: "gex.levels", params: { strikes: 40 } } }]);
  expect(text("apps.detail.layer.gex.levels")).toBe("GEX levelsOn your chart");
  expect(has("button", "Add GEX levels")).toBe(false);
  await press(get("button", "Link Schwab"));
  expect(opened).toEqual([["schwab", undefined]]);
});

test("a refused Add says the kernel's sentence and keeps its Add; with no chart there is none", async () => {
  answers[`${CHART}/add_indicator`] = () => ({ status: 409, body: { error: "too_many", reason: "this chart holds its 32 indicators" } });
  await show();
  await click("button", /^GEX/);
  await click("button", "Add GEX levels");
  expect(text("apps.detail.layers.said")).toBe("This chart holds its 32 indicators");
  expect(has("button", "Add GEX levels")).toBe(true);
  reads[`desk/${DESK}/layout`] = { layout: { kind: "tree", value: { root: { stack: { id: 1, panes: [2], active: 2 } }, focused: 2 } }, panes: [{ paneId: 2, kind: "watchlist" }], popup: null, chart_pane_id: null };
  await act(async () => void queryClient.invalidateQueries());
  await settle();
  expect(has("button", /^Add /)).toBe(false);
  expect(has("heading", "Chart layers")).toBe(true);
});

test("a pane's Open places it on the desk and leaves for it", async () => {
  await show();
  await type("brief");
  await click("button", /^Brief/);
  await click("button", "Open Today's brief");
  expect(posts.map((one) => one.route)).toEqual([`desk/${DESK}/layout/add_pane`]);
  expect(posts[0]!.body).toMatchObject({ kind: "brief.today" });
  expect(views).toEqual(["desk"]);
  expect(open()).toBe(false);
});

test("an Open answered once its page is left moves nobody, and its refusal is the host's note", async () => {
  const PLACE = `desk/${DESK}/layout/add_pane`;
  const leaves = { back: () => click("button", "Results"), close: () => press(document.querySelector('[data-eid="apps.close"]')!), link: () => press(get("button", "Remove")) };
  const REFUSED = { status: 409, body: { error: "full", reason: "this layout holds its 16 panes" } };
  await show();
  for (const answer of [{ status: 200, body: {} }, REFUSED])
    for (const leave of Object.values(leaves)) {
      const { promise, resolve } = Promise.withResolvers<Answer>();
      answers[PLACE] = () => promise;
      await act(async () => openApps());
      await type("brief");
      await click("button", /^Brief/);
      await press(get("button", "Open Today's brief"));
      await leave();
      const stood = [open(), typed()];
      await act(async () => resolve(answer));
      await settle();
      expect([open(), typed()]).toEqual(stood);
      await act(async () => setLinking(false));
    }
  expect(views).toEqual([]);
  expect(notes).toEqual(Array(3).fill("This layout holds its 16 panes"));
});

test("a detail says what the tool is, adds and may do; its picture opens full size and Escape gives the focus back to it", async () => {
  await show();
  await click("button", /^GEX/);
  expect(text("apps.detail.about")).toBe("AboutWhere dealers hedge.Read it beside price.");
  expect(text("apps.detail.adds")).toContain("Agent tool: gex_backfillBuy and store a symbol's chain days from a date.");
  expect(text("apps.detail.may")).toContain("Sandboxed helper: fetch");
  expect(text("apps.detail.may")).toContain("Data budget $25.00 · $3.20 spent");
  expect(text("apps.detail.facts")).toContain("Ships with Taji");
  expect(get("region", "More tools").querySelectorAll("li")).toHaveLength(3);
  const picture = get("button", `View full size: ${SHOT.caption}`);
  picture.focus();
  await click("button", `View full size: ${SHOT.caption}`);
  expect(document.querySelector('[data-eid="apps.shot"] img')!.getAttribute("src")).toBe(SHOT.src);
  await escape();
  expect(document.querySelectorAll('[data-eid="apps.shot"]')).toHaveLength(0);
  expect(has("heading", "GEX")).toBe(true);
  expect(document.activeElement === picture).toBe(true);
});

test("Yours lists what it holds by how it came, each with its state and switch, the connected ones as Connections' rows", async () => {
  await show();
  await click("tab", "Yours");
  expect(heads()).toEqual(["Written by your agent", "Connected", "Installed", "Development", "Ships with Taji"]);
  expect(text("apps.levels")).toContain("On · Reaches a.example.com");
  const connected = get("region", "Connected").textContent!;
  for (const name of ["Alpaca", "Claude Code", "Discord", "OpenAI"]) expect(connected).toContain(name);
  for (const name of ["TradeStation", "Slack", "Gemini", "Coinbase"]) expect(connected).not.toContain(name);
  expect(has("button", "Turn off Brief")).toBe(true);
  expect(has("button", "Turn off Hello")).toBe(false);
  expect(has("button", "Remove")).toBe(false);
  expect(text("apps.sec.build")).not.toContain("Alpaca");
});

test("every act of a held plugin goes where it goes: the link sheet at its list, its budget or its install, or Connections", async () => {
  reads.plugins = [...WORLD.plugins, plugin("mill", "Mill", "installed", { enabled: false, reason: "disabled" })];
  await show();
  await click("tab", "Yours");
  const back = async () => {
    expect(open()).toBe(false);
    await act(async () => setLinking(false));
    await settle();
  };
  await press(get("button", "Turn off Brief"));
  await back();
  await press(get("button", "Turn on Mill"));
  await back();
  await click("button", "Open Brief");
  await press(get("button", "Remove"));
  await back();
  // The same detail shows again once the link sheet closes.
  expect(has("heading", "Brief")).toBe(true);
  await click("button", "Yours");
  await click("button", "Open GEX");
  await press(get("button", "Set budget"));
  await back();
  await click("tab", "Discover");
  await click("button", "All 7 tools");
  await click("button", /^Tide/);
  expect(text("apps.detail.may")).toBe(`What it may do${TIDE.lines.join("")}`);
  await press(get("button", "Install"));
  await back();
  expect(opened).toEqual([["plugins", undefined], ["plugins", undefined], ["plugins", undefined], ["plugins", "taji-gex"], ["install", "tide"]]);
});

test("a shipped connection opens in Connections from its detail; a tool has no such act", async () => {
  reads.plugins = [...WORLD.plugins.filter((row) => row.id !== "schwab"), { ...built.find((row) => row.id === "schwab")!, sidecars: [{ name: "window", confined: false }] }];
  await show();
  await click("tab", "Yours");
  await click("button", "Open GEX");
  expect(has("button", "Open in Connections")).toBe(false);
  await click("button", "Yours");
  await click("button", "Open Schwab", get("region", "Ships with Taji"));
  expect(text("apps.detail.may")).toContain("Its window helper runs outside Taji's sandbox, with your access");
  await click("button", "Open in Connections");
  expect(pages).toEqual([{ kind: "provider", key: "schwab" }]);
  expect(open()).toBe(false);
});

test("why a plugin is off is said on its row; a live-opted one wears LIVE; one granted trades says so in its detail", async () => {
  reads.plugins = [
    { ...BRIEF, live: true },
    plugin("mill", "Mill", "installed", { enabled: false, reason: "its process exited 5 times in 10 minutes: off until Taji restarts" }),
    plugin("scan", "Scan", "build", { enabled: false, reason: "consent", consent: { digest: "d", lines: ["Connects to api.scan.example."] }, sidecars: [{ name: "fetch", confined: true }] }),
    plugin("tape", "Tape", "build", { layers: [{ label: "Tape" }], relaunch: false }),
  ];
  await show();
  await click("tab", "Yours");
  expect(text("apps.mill")).toContain("Off · its process exited 5 times in 10 minutes: off until Taji restarts".replace(" · ", ""));
  expect(text("apps.scan")).toContain("Waits for your consent");
  expect(text("apps.tape.relaunch")).toBe("Off after relaunch");
  expect(has("button", "Turn on Tape")).toBe(true);
  expect(document.querySelectorAll('[data-eid="apps.brief.live"]')).toHaveLength(1);
  expect(document.querySelectorAll('[data-eid="apps.mill.live"]')).toHaveLength(0);
  await click("button", "Open Brief");
  expect(text("apps.detail.may")).toContain("Trades: reads every account");
});

test("the focus goes to Back in a detail, and back to what opened it", async () => {
  await show();
  await click("button", /^GEX/);
  expect(document.activeElement === get("button", "Discover")).toBe(true);
  await click("button", "Discover");
  expect(document.activeElement === get("button", /^GEX/)).toBe(true);
  await click("tab", "Yours");
  await click("button", "Open Brief");
  await click("button", "Yours");
  expect(document.activeElement === get("button", "Open Brief")).toBe(true);
});

test("Escape steps back once at a time: the detail, the search, the sheet; the scrim and Close close it whole", async () => {
  await show();
  await type("gex");
  await click("button", /^GEX/);
  await escape();
  expect(has("heading", "GEX")).toBe(false);
  expect(field().value).toBe("gex");
  await escape();
  expect(field().value).toBe("");
  expect(open()).toBe(true);
  await escape();
  expect(open()).toBe(false);
  for (const eid of ["apps.scrim", "apps.close"]) {
    await act(async () => openApps());
    await press(document.querySelector(`[data-eid="${eid}"]`)!);
    expect(open()).toBe(false);
  }
});

test("the tiles and rows keep their places while the reads pend", async () => {
  held = ["plugins", "data/coverage", "link/forms"];
  await show();
  expect(get("region", "Tools").querySelectorAll("[data-pending]")).toHaveLength(1);
  expect(get("region", "Brokers").querySelectorAll("[data-pending]")).toHaveLength(1);
  expect(has("alert", /./)).toBe(false);
});

test("a refused list or index says the kernel's sentence; no registry set up says so without an alert", async () => {
  refused = {
    plugins: { status: 503, body: { error: "busy", reason: "the plugin list could not be read" } },
    "plugins/index": { status: 502, body: { error: "signature", reason: "index.json.sig does not verify index.json under this build's registry key" } },
  };
  await show();
  expect(text("apps.tools.refused")).toBe("Taji could not read its plugins: The plugin list could not be read");
  expect(text("apps.index.refused")).toBe("The plugin index could not be read: Index.json.sig does not verify index.json under this build's registry key");
  await click("tab", "Yours");
  expect(has("alert", /^Taji could not read its plugins/)).toBe(true);
  refused = { "plugins/index": { status: 503, body: { error: "no_registry", reason: "the setting taji.plugins.registry names no registry" } } };
  await act(async () => void queryClient.invalidateQueries());
  await settle();
  await click("tab", "Discover");
  await click("tab", "Tools");
  expect(text("apps.foot")).toBe("Need something else? Ask your agent to write a plugin.");
  expect(has("alert", /./)).toBe(false);
});

/** A Taji that holds nothing and is connected to nothing, its phone's link never set up. */
const bare = () =>
  Object.assign(reads, {
    plugins: [],
    "link/forms": { ...forms, forms: [...forms.forms, { ...forms.forms.at(-1)!, form: "tailscale", plugin: "tailscale", post: { route: "remote/link", body: {} } }] },
    remote: { state: "unset", via: "Tailscale", error: null, host: null, owner: null, expires_utc: null, open: null, devices: [] },
    agent: { ...wire.agent, platforms: wire.agent.platforms.map((one) => ({ ...one, current: false })) },
    channels: [channel("slack", "Slack", "unlinked")],
    voice: [],
  });
const NOTHING = "Nothing installed or connected yet.";
const alerts = () => [...document.querySelectorAll('[data-eid="apps"] [role="alert"]')].map((one) => one.textContent).filter(Boolean);
const down = (reason: string) => ({ status: 503, body: { error: "busy", reason } });

test("Yours says each read refused, once, beside what the others hold, and never that nothing is there", async () => {
  bare();
  refused = { "data/coverage": down("no coverage"), agent: down("no apps"), channels: down("no channels"), voice: down("no voices"), remote: down("no remote") };
  await show();
  await click("tab", "Yours");
  expect(alerts()).toEqual([
    "Taji could not read what your providers offer: No coverage",
    "Taji could not read your agent apps: No apps",
    "Taji could not read Remote Control: No remote",
    "Taji could not read its channels: No channels",
    "Taji could not read its voice providers: No voices",
  ]);
  expect(document.body.textContent).not.toContain(NOTHING);
  refused = { voice: down("no voices") };
  reads.channels = [channel("discord", "Discord", "linked")];
  await act(async () => void queryClient.invalidateQueries());
  await settle();
  expect(text("apps.sec.connected")).toContain("Discord");
  expect(alerts()).toEqual(["Taji could not read its voice providers: No voices"]);
});

test("Yours keeps its rows' places while a read is out, and says nothing is there only once all are in", async () => {
  bare();
  await show();
  await click("tab", "Yours");
  const seen = () => [document.querySelectorAll("[data-pending]").length, document.body.textContent!.includes(NOTHING)];
  expect(seen()).toEqual([0, true]);
  for (const path of ["data/coverage", "agent", "channels", "voice", "remote"]) {
    held = [path];
    await act(async () => void queryClient.resetQueries({ queryKey: ["read", path] }));
    await quiet(() => document.body.textContent!);
    expect([path, ...seen()]).toEqual([path, 1, false]);
    release();
    await settle();
    expect([path, ...seen()]).toEqual([path, 0, true]);
  }
});

test("a search says a section's refused read under its matches, once, and holds Return while a section is refused or out", async () => {
  refused = { "data/coverage": down("no coverage"), voice: down("no voices") };
  await show();
  await type("discord");
  expect(heads()).toEqual(["Reach you"]);
  const lines = ["Taji could not read what your providers offer: No coverage", "Taji could not read its voice providers: No voices"];
  expect(alerts()).toEqual(lines);
  expect(get("region", "Reach you").compareDocumentPosition(get("alert", lines[0]!)) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await type("alert me when IV rank crosses 50");
  expect(alerts()).toEqual(lines);
  await press(field(), "Enter");
  expect([open(), document.querySelector("[data-lone]") === null]).toEqual([true, true]);
  refused = {};
  held = ["voice"];
  await act(async () => void queryClient.resetQueries({ queryKey: ["read", "voice"] }));
  await act(async () => void queryClient.invalidateQueries({ queryKey: ["read", "data/coverage"] }));
  await quiet(() => document.body.textContent!);
  expect([alerts(), document.querySelector("[data-lone]") === null]).toEqual([[], true]);
  release();
  await settle();
  expect(document.querySelector("[data-lone]") === null).toBe(false);
});

test("a picked plugin gone from the rows shows the list again", async () => {
  await show();
  await click("tab", "Yours");
  await click("button", "Open Brief");
  reads.plugins = WORLD.plugins.filter((row) => row.id !== "brief");
  await act(async () => void queryClient.invalidateQueries());
  await settle();
  expect(has("heading", "Brief")).toBe(false);
  expect(heads()).toContain("Ships with Taji");
});
