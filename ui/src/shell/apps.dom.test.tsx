// The Plugins dialog in a DOM: the four sections from mixed rows, each act handing over to the link sheet, the ways to
// close it, the unreadable index's line, and the trades grant's line.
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

const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Apps, openApps, closeApps } = await import("./Apps");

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

test("closed it draws nothing; opened it names itself", async () => {
  reads = MIXED;
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Apps))));
  expect(find("apps")).toBeNull();
  await act(async () => openApps());
  expect(find("apps")!.textContent).toContain("Add panes and commands to Taji");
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
  expect([...find("apps.offer.tide")!.querySelectorAll(".pl-pane")].map((pane) => pane.textContent)).toEqual(["Tides", "Moon"]);
  expect(find("apps.offer.ping")!.querySelector(".pl-panes")).toBeNull();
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

test("a development card says where it is loaded from and has no acts", async () => {
  reads = MIXED;
  await show();
  expect(find("apps.hello")!.textContent).toContain("1.0.0 · On · loaded from your development folder");
  expect(find("apps.hello")!.querySelector("button")).toBeNull();
  expect(find("apps.hello.turn")).toBeNull();
  expect(find("apps.hello.remove")).toBeNull();
});

test("a written plugin's card reads Yours, its <id>@N, the hosts its seated version reaches and its switch, which hands over to the link sheet; it has no Remove", async () => {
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
  const levels = find("apps.levels")!;
  expect(levels.querySelector(".pl-by")!.textContent).toBe("Yours");
  expect(levels.querySelector(".pl-line")!.textContent).toBe("levels@2 · On");
  expect([...levels.querySelectorAll(".pl-host")].map((host) => host.textContent)).toEqual(["a.example.com", "b.example.com"]);
  expect([...levels.querySelectorAll(".pl-pane")].map((pane) => pane.textContent)).toEqual(["Levels"]);
  expect(find("apps.levels.remove")).toBeNull();
  expect(find("apps.calc")!.querySelector(".pl-line")!.textContent).toBe("calc@1 · Off");
  expect(find("apps.calc")!.querySelector(".pl-hosts")).toBeNull();
  expect(find("apps.calc.turn")!.textContent).toBe("Turn on");

  await press(find("apps.levels.turn")!);
  expect(find("apps.levels.turn")).toBeNull();
  expect(opened).toEqual([["plugins", undefined]]);
  await act(async () => setLinking(false));
  await answered(queryClient);
});

test("a built-in card names its helpers, one outside the sandbox said so; one shipped to run from boot has its switch, which hands over to the link sheet", async () => {
  const asked = { lines: ["Runs from the moment Taji starts, whether or not anything reads it."], digest: "d" };
  reads = {
    plugins: [
      row("alpaca", "build"),
      row("tailscale", "build", true, { sidecars: [{ name: "tailscale", confined: false }] }),
      row("scan", "build", false, { reason: "consent", consent: asked, sidecars: [{ name: "fetch", confined: true }] }),
      row("tape", "build", true, { consent: asked }),
      // Seated on your consent but off: its switch withdraws the consent.
      row("mill", "build", false, { reason: "its process exited 5 times in 10 minutes: off until Taji restarts", consent: asked }),
    ],
    "plugins/index": [],
  };
  await show();
  expect(cards("builtin")).toEqual(["apps.taji", "apps.tailscale", "apps.scan", "apps.tape", "apps.mill"]);
  expect(find("apps.mill.turn")!.textContent).toBe("Turn off");
  expect(find("apps.tailscale.helpers")!.textContent).toBe("Runs beside it: tailscale (outside the sandbox)");
  expect(find("apps.tailscale.turn")).toBeNull();
  expect(find("apps.scan")!.querySelector(".pl-line")!.textContent).toBe("1.0.0 · Waits for your consent");
  expect(find("apps.scan.helpers")!.textContent).toBe("Runs beside it: fetch");
  expect(find("apps.scan.turn")!.textContent).toBe("Turn on");
  expect(find("apps.tape.turn")!.textContent).toBe("Turn off");
  expect(find("apps.tape.helpers")).toBeNull();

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

test("nothing installed and an unreadable index each say so, with the kernel's reason", async () => {
  reads = { plugins: [row("alpaca", "build")] };
  refused = { "plugins/index": { status: 503, body: { error: "no_registry", reason: "the setting taji.plugins.registry names no registry" } } };
  await show();
  expect(find("apps.none")!.textContent).toBe("Nothing installed yet.");
  expect(find("apps.index.refused")!.textContent).toBe("The plugin index could not be read: The setting taji.plugins.registry names no registry");
  expect(find("apps.sec.development")).toBeNull();
  expect(cards("builtin")).toEqual(["apps.taji"]);
});

test("a process plugin with verbs shows its data budget and spend, and Set budget hands over to the link sheet at its budget; one without verbs, or compiled in, shows neither", async () => {
  const buys = { verbs: [{ route: "desk/{desk}/taji-gex/backfill" }], data_budget: "25", spent_usd: "3.2", sandbox: "bubblewrap" };
  const { sandbox: _, ...compiled } = buys;
  reads = {
    plugins: [
      row("taji-gex", "build", true, { layers: [{ label: "GEX levels" }], ...buys }),
      row("flow", "installed", true, buys),
      row("brief", "installed"),
      row("levels", "build", true, { layers: [{ label: "Levels" }], ...compiled }),
    ],
    "plugins/index": [],
  };
  await show();
  expect(find("apps.taji-gex.budget")!.textContent).toBe("Data budget $25.00 · $3.20 spent");
  expect(find("apps.flow.budget")!.textContent).toBe("Data budget $25.00 · $3.20 spent");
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
  expect(flow).toEqual([null, "apps.flow.helpers", "apps.flow.trades"]);
  expect(find("apps.brief.trades")).toBeNull();
  expect(find("apps.calc.trades")).toBeNull();
});

test("a live-opted installed card wears the LIVE mark; a not-opted one none", async () => {
  reads = { plugins: [row("trend", "installed", true, { live: true }), row("brief", "installed", true, { live: false })], "plugins/index": [] };
  await show();
  expect(find("apps.trend.live")!.textContent).toBe("LIVE");
  expect(find("apps.brief.live")).toBeNull();
});
