// The Plugins dialog in a DOM: the sections from mixed rows, each card's mark, by-line, state, description and adds
// line, each act handing over to the link sheet, the ways to close it, the index's refusals, the trades grant's line, and
// a card opened to its detail in place.
import { answered, press, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
/** The reads a test serves, by path, else `{status, body}` refused; any other is a 404. */
let reads: Record<string, unknown> = {};
let refused: Record<string, { status: number; body: unknown }> = {};
globalThis.fetch = (async (url: string) => {
  const path = String(url).replace("/read/", "");
  const no = refused[path];
  if (no) return new Response(JSON.stringify(no.body), { status: no.status });
  const body = reads[path];
  return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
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
}));

const picked: unknown[] = [];
mock.module("../connections/Page", () => ({ pick: (next: unknown) => void picked.push(next) }));

const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Apps, openApps, closeApps } = await import("./Apps");
const { KINDS } = await import("./layout");
const { bindShell } = await import("@taji/plugin/host");
const { setProviders } = await import("@taji/kit/link/forms");

const row = (id: string, source: string, enabled = true, more: object = {}) => ({
  id,
  name: id[0]!.toUpperCase() + id.slice(1),
  version: "1.0.0",
  source,
  publisher: source === "installed" ? "Acme" : undefined,
  enabled,
  reason: enabled ? null : "disabled",
  ...more,
});
const offer = (id: string, more: object = {}) => ({ id, name: id[0]!.toUpperCase() + id.slice(1), version: "0.3.0", publisher: "Gate", panes: [], lines: [], added: [], digest: "x", refused: null, installed: null, ...more });
const MIXED = {
  plugins: [
    row("alpaca", "build"),
    row("brief", "installed", true, { ui: { panes: [{ kind: "brief.today", label: "Today's brief" }] } }),
    row("echo", "installed", false),
    row("hello", "dev"),
  ],
  "plugins/index": [offer("tide", { panes: ["Tides", "Moon"] }), offer("brief", { installed: { version: "1.0.0", publisher: "Acme", enabled: true } }), offer("ping")],
};

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  opened.length = 0;
  reads = {};
  refused = {};
});
afterEach(async () => {
  await act(async () => closeApps());
  await act(async () => root?.unmount());
  root = null;
});

async function show() {
  await act(async () => root?.unmount());
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Apps))));
  await act(async () => openApps());
  await answered(queryClient);
}
const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
const cards = (section: string) => [...document.querySelectorAll(`[data-eid="apps.sec.${section}"] .pl-card`)].map((card) => card.getAttribute("data-eid"));

test("closed it draws nothing; opened it is titled Plugins over its say line", async () => {
  reads = MIXED;
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Apps))));
  expect(find("apps")).toBeNull();
  await act(async () => openApps());
  expect(find("apps")!.querySelector(".pl-title")!.textContent).toBe("Plugins");
  expect(find("apps.say")!.textContent).toBe("Panes, chart layers and tools for your desk.");
});

test("mixed rows fall into Installed, Development, Built in and Available; the built-in rows and an installed offer are not cards", async () => {
  reads = MIXED;
  await show();
  expect(cards("installed")).toEqual(["apps.brief", "apps.echo"]);
  expect(cards("development")).toEqual(["apps.hello"]);
  expect(cards("builtin")).toEqual(["apps.taji"]);
  expect(cards("available")).toEqual(["apps.offer.tide", "apps.offer.ping"]);
  expect(find("apps.brief")!.textContent).toContain("Acme");
  expect(find("apps.brief")!.textContent).toContain("Today's brief");
  expect(find("apps.brief.turn")!.textContent).toBe("Turn off");
  expect(find("apps.echo.turn")!.textContent).toBe("Turn on");
  expect(find("apps.taji")!.textContent).toContain("Chart");
  expect(find("apps.offer.tide.adds")!.textContent).toBe("2 panes · Tides, Moon");
  expect(find("apps.offer.ping.adds")).toBeNull();
  expect(document.querySelector(".pl-pane")).toBeNull();
});

test("an empty Installed draws no section", async () => {
  reads = { plugins: [row("alpaca", "build")], "plugins/index": [] };
  await show();
  expect(find("apps.sec.builtin")).not.toBeNull();
  expect(find("apps.sec.installed")).toBeNull();
  expect(find("apps.none")).toBeNull();
});

test("a card's state: On with a switch, none without, Off when turned off, Off and why otherwise", async () => {
  reads = {
    plugins: [
      row("brief", "installed"),
      row("echo", "installed", false),
      row("mill", "installed", false, { reason: "its process exited 5 times in 10 minutes: off until Taji restarts" }),
      row("hello", "dev"),
      row("tape", "build", true, { layers: [{ label: "Tape" }] }),
      row("scan", "build", false, { reason: "consent", consent: { digest: "d" } }),
    ],
    "plugins/index": [],
  };
  await show();
  const state = (id: string) => find(`apps.${id}.state`)?.textContent ?? null;
  const why = (id: string) => find(`apps.${id}.why`)?.textContent ?? null;
  expect([state("brief"), why("brief")]).toEqual(["On", null]);
  expect([state("echo"), why("echo")]).toEqual(["Off", null]);
  expect([state("mill"), why("mill")]).toEqual(["Off", "its process exited 5 times in 10 minutes: off until Taji restarts"]);
  expect([state("hello"), why("hello")]).toEqual([null, null]);
  expect([state("tape"), why("tape")]).toEqual(["On", null]);
  expect([state("scan"), why("scan")]).toEqual(["Off", "Waits for your consent"]);
  expect(state("taji")).toBeNull();
});

test("the adds line counts then names what a card adds; the build's own row joins the Taji card and has none of its own", async () => {
  const layers = [{ label: "Session levels" }, { label: "Path bands" }, { label: "Path fan" }];
  reads = {
    plugins: [
      row("brief", "installed", true, { ui: { panes: [{ kind: "brief.today", label: "Today's brief" }] } }),
      row("taji-gex", "build", true, { layers: [{ label: "GEX levels" }, { label: "GEX profile" }, { label: "GEX curve" }] }),
      row("taji", "build", true, { panes: [{ kind: "taji.table", label: "Table" }], layers }),
    ],
    "plugins/index": [],
  };
  await show();
  expect(find("apps.brief.adds")!.textContent).toBe("1 pane · Today's brief");
  expect(find("apps.taji-gex.adds")!.textContent).toBe("3 chart layers · GEX levels, GEX profile, GEX curve");
  expect(cards("builtin")).toEqual(["apps.taji", "apps.taji-gex"]);
  expect(document.querySelectorAll('[data-eid="apps.taji"]').length).toBe(1);
  const names = [...KINDS.map((one) => one.word), "Session levels", "Path bands", "Path fan"].join(", ");
  expect(find("apps.taji.adds")!.textContent).toBe(`${KINDS.length} panes, 3 chart layers · ${names}`);
  expect(find("apps.taji.adds")!.getAttribute("data-tip")).toBe(names);
});

test("a card says its plugin's own description, else its manifest's about; one with neither says none", async () => {
  reads = {
    plugins: [
      row("taji-gex", "build", true, { card: { value: "Dealer gamma levels by strike." }, layers: [{ label: "GEX levels" }] }),
      row("tailscale", "build", true, { card: null, sidecars: [{ name: "tailscale", confined: false }] }),
      row("brief", "installed", true, { card: null }),
    ],
    "plugins/index": [],
    "data/panels": { providers: [{ provider: "tailscale", about: "Taji on your phone." }, { provider: "taji-gex", about: "Not this one." }], serves: [] },
  };
  await show();
  expect(find("apps.taji-gex.say")!.textContent).toBe("Dealer gamma levels by strike.");
  expect(find("apps.tailscale.say")!.textContent).toBe("Taji on your phone.");
  expect(find("apps.brief.say")).toBeNull();
  expect(find("apps.taji.say")!.textContent).toBe("The panes and chart layers that ship with Taji.");
});

test("an Available card says its offer's description under its by-line; one with none says nothing", async () => {
  reads = {
    plugins: [],
    "plugins/index": [offer("tide", { description: "Tide tables beside your chart." }), offer("ping", { description: null })],
  };
  await show();
  const say = find("apps.offer.tide.say")!;
  expect(say.textContent).toBe("Tide tables beside your chart.");
  expect(say.className).toBe("pl-say");
  expect(find("apps.offer.tide")!.querySelector(".pl-by")!.compareDocumentPosition(say) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(find("apps.offer.ping.say")).toBeNull();
});

test("a card's tile is the mark its plugin declares, drawn when the plugin rows arrive, else a glyph of how it came; the Taji card's is Taji's mark", async () => {
  try {
    reads = { ...MIXED, plugins: [...MIXED.plugins, row("levels", "written", true, { written: { head: 1, seated: 1, hosts: [] } })] };
    await show();
    const tile = (eid: string) => find(eid)!.querySelector(".pl-mark")!;
    const glyph = (eid: string) => tile(eid).querySelector("svg")?.getAttribute("class");
    expect(tile("apps.brief").querySelector("img")).toBeNull();
    await act(async () => setProviders([{ id: "brief", mark: { src: "/plugin/brief/mark", optical: null } }]));
    expect(tile("apps.brief").querySelector("img")!.getAttribute("src")).toBe("/plugin/brief/mark");
    expect(tile("apps.echo").querySelector("img")).toBeNull();
    expect(glyph("apps.echo")).toContain("lucide-blocks");
    expect(glyph("apps.offer.tide")).toContain("lucide-blocks");
    expect(glyph("apps.hello")).toContain("lucide-flask-conical");
    expect(glyph("apps.levels")).toContain("lucide-sparkles");
    expect(tile("apps.taji").querySelector("img")).toBeNull();
    expect(tile("apps.taji").querySelector("svg.tb-mark")).not.toBeNull();
    expect(tile("apps.taji").textContent).toBe("");
  } finally {
    await act(async () => setProviders([]));
  }
});

test("by-lines: publisher and version, <id>@<n>, the version alone; a Built in card has none", async () => {
  reads = {
    plugins: [
      row("brief", "installed"),
      row("levels", "written", true, { written: { head: 3, seated: 2, hosts: [] } }),
      row("hello", "dev"),
      row("tape", "build", true, { layers: [{ label: "Tape" }] }),
    ],
    "plugins/index": [offer("tide")],
  };
  await show();
  const by = (eid: string) => find(eid)!.querySelector(".pl-by")?.textContent ?? null;
  expect(by("apps.brief")).toBe("Acme · 1.0.0");
  expect(by("apps.levels")).toBe("levels@2");
  expect(by("apps.hello")).toBe("1.0.0");
  expect(by("apps.tape")).toBeNull();
  expect(by("apps.offer.tide")).toBe("Gate · 0.3.0");
  expect(by("apps.taji")).toBeNull();
  expect(document.body.textContent).not.toContain("Built in ·");
});

test("each act hands over to the link sheet and closes the dialog, which shows again once the link sheet closes", async () => {
  reads = MIXED;
  for (const [eid, call] of [
    ["apps.brief.turn", ["plugins", undefined]],
    ["apps.echo.turn", ["plugins", undefined]],
    ["apps.brief.remove", ["plugins", undefined]],
    ["apps.offer.tide.install", ["install", "tide"]],
  ] as const) {
    opened.length = 0;
    await show();
    await press(find(eid)!);
    expect(opened).toEqual([call as unknown as [string, string | undefined]]);
    expect(find("apps")).toBeNull();
    await act(async () => setLinking(false));
    expect(find("apps")).not.toBeNull();
    await answered(queryClient);
  }
});

test("Development says where its plugins are loaded from; a development card has no acts", async () => {
  reads = MIXED;
  await show();
  expect(find("apps.sec.development")!.querySelector(".pl-sec-say")!.textContent).toBe("Loaded from your development folder.");
  expect([...find("apps.hello")!.querySelectorAll("button")].map((button) => button.getAttribute("data-eid"))).toEqual(["apps.hello.open"]);
  expect(find("apps.hello.turn")).toBeNull();
  expect(find("apps.hello.remove")).toBeNull();
});

test("a written plugin's card sits under Yours: its <id>@N, its state, the hosts its seated version reaches and its switch, which hands over to the link sheet; it has no Remove", async () => {
  const written = (seated: number, hosts: string[], added: string[] = []) => ({ head: seated, seated, follow: true, hosts, added });
  reads = {
    plugins: [
      row("levels", "written", true, { written: written(2, ["a.example.com", "b.example.com"], ["b.example.com"]), layers: [{ label: "Levels" }] }),
      row("calc", "written", false, { written: written(1, []) }),
      row("brief", "installed"),
    ],
    "plugins/index": [],
  };
  await show();
  expect(cards("yours")).toEqual(["apps.levels", "apps.calc"]);
  expect(cards("installed")).toEqual(["apps.brief"]);
  expect(find("apps.sec.yours")!.querySelector(".pl-sec-say")!.textContent).toBe("Written by your agent.");
  const levels = find("apps.levels")!;
  expect(levels.querySelector(".pl-by")!.textContent).toBe("levels@2");
  expect(find("apps.levels.state")!.textContent).toBe("On");
  expect([...levels.querySelectorAll(".pl-host")].map((host) => host.textContent)).toEqual(["a.example.com", "b.example.com"]);
  expect(find("apps.levels.adds")!.textContent).toBe("1 chart layer · Levels");
  expect(find("apps.levels.remove")).toBeNull();
  expect(find("apps.calc")!.querySelector(".pl-by")!.textContent).toBe("calc@1");
  expect(find("apps.calc.state")!.textContent).toBe("Off");
  expect(find("apps.calc")!.querySelector(".pl-hosts")).toBeNull();
  expect(find("apps.calc.turn")!.textContent).toBe("Turn on");

  await press(find("apps.levels.turn")!);
  expect(find("apps.levels.turn")).toBeNull();
  expect(opened).toEqual([["plugins", undefined]]);
  await act(async () => setLinking(false));
  await answered(queryClient);
});

test("a built-in card names its helpers, one outside the sandbox said so; each has its switch, which hands over to the link sheet, and says what the next launch makes of a compiled-in one's", async () => {
  const asked = { lines: ["Runs from the moment Taji starts, whether or not anything reads it."], digest: "d" };
  reads = {
    plugins: [
      row("alpaca", "build"),
      row("tailscale", "build", true, { sidecars: [{ name: "tailscale", confined: false }] }),
      row("scan", "build", false, { reason: "consent", consent: asked, sidecars: [{ name: "fetch", confined: true }] }),
      row("tape", "build", true, { consent: asked }),
      row("pair", "build", true, { sidecars: [{ name: "fetch", confined: true }, { name: "window", confined: false }, { name: "parse", confined: true }] }),
      // Seated on your consent but off: its switch withdraws the consent.
      row("mill", "build", false, { reason: "its process exited 5 times in 10 minutes: off until Taji restarts", consent: asked }),
      // Compiled in and turned off: it runs until the next launch leaves it out.
      row("robinhood", "build", true, { sidecars: [{ name: "window", confined: false }], relaunch: false }),
      // Turned off: out of the registry, it lists nothing it adds.
      row("taji-gex", "build", false),
    ],
    "plugins/index": [],
  };
  await show();
  expect(cards("builtin")).toEqual(["apps.taji", "apps.tailscale", "apps.scan", "apps.tape", "apps.pair", "apps.mill", "apps.robinhood", "apps.taji-gex"]);
  expect(find("apps.mill.turn")!.textContent).toBe("Turn off");
  expect(find("apps.tailscale.helpers")!.textContent).toBe("Its tailscale helper runs outside Taji's sandbox, with your access");
  expect(find("apps.tailscale.turn")!.textContent).toBe("Turn off");
  expect(find("apps.tailscale.relaunch")).toBeNull();
  expect([find("apps.robinhood.state")!.textContent, find("apps.robinhood.relaunch")!.textContent]).toEqual(["On", "Off after relaunch"]);
  expect(find("apps.robinhood.turn")!.textContent).toBe("Turn on");
  expect([find("apps.taji-gex.state")!.textContent, find("apps.taji-gex.why")]).toEqual(["Off", null]);
  expect(find("apps.taji-gex.turn")!.textContent).toBe("Turn on");
  expect(find("apps.scan.state")!.textContent).toBe("Off");
  expect(find("apps.scan.why")!.textContent).toBe("Waits for your consent");
  expect(find("apps.scan.helpers")!.textContent).toBe("Sandboxed helper: fetch");
  expect(find("apps.scan.turn")!.textContent).toBe("Turn on");
  expect(find("apps.tape.turn")!.textContent).toBe("Turn off");
  expect(find("apps.tape.helpers")).toBeNull();
  expect(find("apps.pair.helpers")!.textContent).toBe("Its window helper runs outside Taji's sandbox, with your access · Sandboxed helpers: fetch, parse");

  await press(find("apps.tape.turn")!);
  expect(opened).toEqual([["plugins", undefined]]);
  expect(find("apps")).toBeNull();
  await act(async () => setLinking(false));
  await answered(queryClient);
});

test("Escape, the scrim and the ✕ close it", async () => {
  reads = MIXED;
  await show();
  await act(async () => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  expect(find("apps")).toBeNull();
  await act(async () => openApps());
  await press(find("apps.scrim")!);
  expect(find("apps")).toBeNull();
  await act(async () => openApps());
  await press(find("apps.close")!);
  expect(find("apps")).toBeNull();
});

test("no registry set up draws no Available and no alert, only the foot line", async () => {
  reads = { plugins: [row("alpaca", "build")] };
  refused = { "plugins/index": { status: 503, body: { error: "no_registry", reason: "the setting taji.plugins.registry names no registry" } } };
  await show();
  expect(find("apps.sec.available")).toBeNull();
  expect(find("apps.index.refused")).toBeNull();
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(find("apps.foot")!.textContent).toBe("No plugin registry is set up. Ask your agent to write a plugin.");
  expect(find("apps.sec.development")).toBeNull();
  expect(cards("builtin")).toEqual(["apps.taji"]);
});

test("any other refused index keeps the alert in the kernel's words, and no foot line", async () => {
  reads = { plugins: [row("alpaca", "build")] };
  refused = { "plugins/index": { status: 502, body: { error: "signature", reason: "index.json.sig does not verify index.json under this build's registry key" } } };
  await show();
  expect(find("apps.index.refused")!.getAttribute("role")).toBe("alert");
  expect(find("apps.index.refused")!.textContent).toBe("The plugin index could not be read: Index.json.sig does not verify index.json under this build's registry key");
  expect(find("apps.foot")).toBeNull();
});

test("a process plugin with verbs shows its data budget and spend, and Set budget hands over to the link sheet at its budget; one without verbs, or compiled in, shows neither", async () => {
  const buys = { verbs: [{ route: "desk/{desk}/taji-gex/backfill" }], data_budget: "25", spent_usd: "3.2", sandbox: "bubblewrap" };
  const { sandbox: _, ...compiled } = buys;
  reads = {
    plugins: [
      row("taji-gex", "build", true, { layers: [{ label: "GEX levels" }], ...buys }),
      row("flow", "installed", true, buys),
      row("hello", "dev", true, buys),
      row("brief", "installed"),
      row("levels", "build", true, { layers: [{ label: "Levels" }], ...compiled }),
    ],
    "plugins/index": [],
  };
  await show();
  expect(find("apps.taji-gex.budget")!.textContent).toBe("Data budget $25.00 · $3.20 spent");
  expect(find("apps.flow.budget")!.textContent).toBe("Data budget $25.00 · $3.20 spent");
  expect(find("apps.hello.budget")!.textContent).toBe("Data budget $25.00 · $3.20 spent");
  expect(find("apps.hello.set-budget")!.textContent).toBe("Set budget");
  expect(find("apps.brief.budget")).toBeNull();
  expect(find("apps.brief.set-budget")).toBeNull();
  expect(find("apps.levels.budget")).toBeNull();
  expect(find("apps.levels.set-budget")).toBeNull();

  expect(find("apps.taji-gex.set-budget")!.textContent).toBe("Set budget");
  await press(find("apps.taji-gex.set-budget")!);
  expect(opened).toEqual([["plugins", "taji-gex"]]);
  expect(find("apps")).toBeNull();
  await act(async () => setLinking(false));
  await answered(queryClient);
});

test("a plugin granted trades says so on its card, written, installed or built in, beneath its helpers; one without the grant says nothing", async () => {
  const ui = (trades: boolean) => ({ ui: { panes: [{ kind: "x.pane", label: "Pane" }], trades } });
  reads = {
    plugins: [
      row("ladder", "written", true, { written: { head: 1, seated: 1, hosts: [] }, ...ui(true) }),
      row("flow", "installed", true, { ...ui(true), sidecars: [{ name: "fetch", confined: true }] }),
      row("brief", "installed", true, ui(false)),
      row("tape", "build", true, ui(true)),
      row("calc", "written", true, { written: { head: 1, seated: 1, hosts: [] } }),
    ],
    "plugins/index": [],
  };
  await show();
  const said = "Trades: reads every account, stages orders in your ticket and asks to send them; each send waits for your approval.";
  for (const id of ["ladder", "flow", "tape"]) expect(find(`apps.${id}.trades`)!.textContent).toBe(said);
  const flow = [...find("apps.flow")!.querySelectorAll(".pl-line")].map((line) => line.getAttribute("data-eid"));
  expect(flow).toEqual(["apps.flow.helpers", "apps.flow.trades"]);
  expect(find("apps.brief.trades")).toBeNull();
  expect(find("apps.calc.trades")).toBeNull();
});

test("a live-opted installed card wears the LIVE mark; a not-opted one none", async () => {
  reads = { plugins: [row("trend", "installed", true, { live: true }), row("brief", "installed", true, { live: false })], "plugins/index": [] };
  await show();
  expect(find("apps.trend.live")!.textContent).toBe("LIVE");
  expect(find("apps.brief.live")).toBeNull();
});

test("a provider's built-in card opens its Connections card and closes the dialog", async () => {
  reads = { plugins: [row("robin", "build", true, { kind: "data", sidecars: [{ name: "window", confined: false }] }), row("pair", "build", true, { sidecars: [{ name: "fetch", confined: true }] })], "plugins/index": [] };
  const views: string[] = [];
  const unbind = bindShell({ openView: (next: string) => void views.push(next) } as never);
  await show();
  expect(find("apps.pair.connections")).toBeNull();
  await press(find("apps.robin.connections")!);
  await act(async () => {});
  expect(views).toEqual(["connections"]);
  expect(picked).toEqual([{ kind: "provider", key: "robin" }]);
  expect(find("apps")).toBeNull();
  unbind();
});

const GEX = row("taji-gex", "build", true, {
  card: { value: "Dealer gamma levels by strike." },
  layers: [
    { label: "GEX levels", readiness: [{ class: "equity", missing: [], sentence: "Ready: chains from Alpaca" }] },
    { label: "GEX curve", readiness: [{ class: "equity", missing: [{ product: "chain", providers: ["schwab"], span: "now" }], sentence: "Needs option chains on equities: link Schwab" }] },
  ],
  verbs: [
    { route: "desk/{desk}/taji-gex/backfill", name: "gex_backfill", description: "Buy and store a symbol's chain days from a date." },
    { route: "desk/{desk}/taji-gex/hidden", description: "Not a tool." },
  ],
  sidecars: [{ name: "fetch", confined: true }],
  sandbox: "bubblewrap",
  data_budget: "25",
  spent_usd: "3.2",
});
const SHOTS = { text: "Where dealers hedge.\n\nRead it beside price.", shots: [{ src: "/plugin/taji-gex/shot/0", caption: "Call wall, put wall, flip and magnet on SPX" }] };

test("a card's name opens its detail in place: its layers with readiness, its agent tools and helpers; Back draws the grid and focuses that card's name", async () => {
  reads = { plugins: [GEX, row("brief", "installed")], "plugins/index": [] };
  await show();
  expect(find("apps.taji.open")).toBeNull();
  await press(find("apps.taji-gex.open")!);
  const detail = find("apps.detail")!;
  expect(find("apps.sec.builtin")).toBeNull();
  expect(detail.querySelector(".pl-name")!.textContent).toBe("Taji-gex");
  expect(find("apps.detail.state")!.textContent).toBe("On");
  const adds = find("apps.detail.adds")!.textContent!;
  expect(adds).toContain("Chart layer: GEX levelsReady: chains from Alpaca");
  expect(adds).toContain("Chart layer: GEX curveNeeds option chains on equities: link Schwab");
  expect(adds).toContain("Agent tool: gex_backfillBuy and store a symbol's chain days from a date.");
  expect(adds).not.toContain("Not a tool.");
  expect(find("apps.detail.may")!.textContent).toContain("Sandboxed helper: fetch");
  expect(find("apps.detail.may")!.textContent).toContain("Data budget $25.00 · $3.20 spent");
  expect(document.activeElement).toBe(find("apps.detail.back"));
  await press(find("apps.detail.back")!);
  expect(find("apps.detail")).toBeNull();
  expect(cards("builtin")).toEqual(["apps.taji", "apps.taji-gex"]);
  expect(document.activeElement).toBe(find("apps.taji-gex.open"));
});

test("the detail's acts hand over as the card's do, and the sheet shows the same detail again once the link sheet closes", async () => {
  reads = { plugins: [GEX, row("brief", "installed")], "plugins/index": [] };
  for (const [id, eid, call] of [
    ["taji-gex", "apps.detail.turn", ["plugins", undefined]],
    ["taji-gex", "apps.detail.set-budget", ["plugins", "taji-gex"]],
    ["brief", "apps.detail.remove", ["plugins", undefined]],
  ] as const) {
    opened.length = 0;
    await show();
    await press(find(`apps.${id}.open`)!);
    await press(find(eid)!);
    expect(opened).toEqual([call as unknown as [string, string | undefined]]);
    expect(find("apps")).toBeNull();
    await act(async () => setLinking(false));
    await answered(queryClient);
    expect(find("apps.detail")!.querySelector(".pl-name")!.textContent).toBe(id === "brief" ? "Brief" : "Taji-gex");
  }
  await act(async () => closeApps());
  await act(async () => openApps());
  expect(find("apps.detail")).toBeNull();
});

test("a row with details draws its screenshots and its text; one without draws no screenshots and says its card's line", async () => {
  reads = { plugins: [{ ...GEX, details: SHOTS }, row("brief", "installed", true, { card: { value: "Your morning in one pane." } })], "plugins/index": [] };
  await show();
  await press(find("apps.taji-gex.open")!);
  const img = find("apps.detail.shots")!.querySelector<HTMLImageElement>('img[src="/plugin/taji-gex/shot/0"]')!;
  expect(img.getAttribute("alt")).toBe("Call wall, put wall, flip and magnet on SPX");
  expect(find("apps.detail.shots")!.querySelector("figcaption")!.textContent).toBe("Call wall, put wall, flip and magnet on SPX");
  expect([...find("apps.detail.about")!.querySelectorAll("p")].map((p) => p.textContent)).toEqual(["Where dealers hedge.", "Read it beside price."]);
  await act(async () => void img.dispatchEvent(new Event("error")));
  expect(img.hidden).toBe(true);
  await press(find("apps.detail.back")!);
  await press(find("apps.brief.open")!);
  expect(find("apps.detail.shots")).toBeNull();
  expect(find("apps.detail.about")!.querySelector("p")!.textContent).toBe("Your morning in one pane.");
});

test("pressing a screenshot opens it full size with its caption; Escape closes it and gives focus back to the shot", async () => {
  reads = { plugins: [{ ...GEX, details: SHOTS }], "plugins/index": [] };
  await show();
  await press(find("apps.taji-gex.open")!);
  const shot = find("apps.detail.shot")!;
  expect(shot.getAttribute("aria-label")).toBe("View full size: Call wall, put wall, flip and magnet on SPX");
  await press(shot);
  const view = find("apps.shot")!;
  expect(view.querySelector("img")!.getAttribute("src")).toBe("/plugin/taji-gex/shot/0");
  expect(view.textContent).toContain("Call wall, put wall, flip and magnet on SPX");
  await press(view, "Escape");
  expect(find("apps.shot")).toBeNull();
  expect(find("apps.detail")).not.toBeNull();
  expect(document.activeElement).toBe(shot);
});

test("a written plugin's detail lists the hosts it reaches and has no Remove; an offer's has Install and its consent lines, no screenshots", async () => {
  const lines = ["Tide (tide) 0.3.0, published by Gate.", "Connects to api.tide.example."];
  reads = {
    plugins: [row("levels", "written", true, { written: { head: 2, seated: 2, hosts: ["a.example.com"] }, details: SHOTS })],
    "plugins/index": [offer("tide", { lines, description: "Tide tables beside your chart.", refused: { error: "unsupported", reason: "not on this system" } })],
  };
  await show();
  await press(find("apps.levels.open")!);
  expect(find("apps.detail")!.querySelector(".pl-by")!.textContent).toBe("levels@2");
  expect(find("apps.detail.may")!.textContent).toContain("Reaches a.example.com");
  expect(find("apps.detail.turn")!.textContent).toBe("Turn off");
  expect(find("apps.detail.remove")).toBeNull();
  expect(find("apps.detail.facts")!.textContent).toContain("Written by your agent");
  await press(find("apps.detail.back")!);
  await press(find("apps.offer.tide.open")!);
  expect(find("apps.detail.install")!.textContent).toBe("Install");
  expect(find<HTMLButtonElement>("apps.detail.install")!.disabled).toBe(true);
  expect([...find("apps.detail.may")!.querySelectorAll(".pl-item")].map((item) => item.textContent)).toEqual(lines);
  expect(find("apps.detail.about")!.textContent).toContain("Tide tables beside your chart.");
  expect(find("apps.detail.shots")).toBeNull();
});

test("a picked plugin gone from the rows draws the grid", async () => {
  reads = { plugins: [GEX, row("brief", "installed")], "plugins/index": [] };
  await show();
  await press(find("apps.brief.open")!);
  expect(find("apps.detail")).not.toBeNull();
  reads = { plugins: [GEX], "plugins/index": [] };
  await act(async () => void queryClient.invalidateQueries());
  await answered(queryClient);
  expect(find("apps.detail")).toBeNull();
  expect(cards("builtin")).toEqual(["apps.taji", "apps.taji-gex"]);
});
