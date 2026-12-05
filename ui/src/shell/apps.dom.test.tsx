// The Plugins dialog in a DOM: the four sections from mixed rows, each act handing over to the link sheet, the ways to
// close it, and the unreadable index's line.
import { press, registerDom } from "@taji/kit/test/dom";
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
  await act(async () => void (await new Promise((done) => setTimeout(done, 20))));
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
    await act(async () => void (await new Promise((done) => setTimeout(done, 0))));
  }
});

test("a development card says where it is loaded from and has no acts", async () => {
  reads = MIXED;
  await show();
  expect(find("apps.hello")!.textContent).toContain("1.0.0 · On · loaded from TAJI_PLUGINS");
  expect(find("apps.hello")!.querySelector("button")).toBeNull();
  expect(find("apps.hello.turn")).toBeNull();
  expect(find("apps.hello.remove")).toBeNull();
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
