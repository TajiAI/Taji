import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://127.0.0.1:7780/");

type Hear = (event: string, data: unknown) => void;
let hear: Hear = () => {};
const real = await import("@taji/plugin");
mock.module("@taji/plugin", () => ({ ...real, onFrame: (next: Hear) => ((hear = next), () => {}) }));

const { act, createElement, lazy } = await import("react");
const { register } = await import("@taji/plugin/host");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: CapturePage } = await import("./Page");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");

const NODE = { layout: { kind: "tree", value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 } }, popup: null, chart_pane_id: null, sync: { symbol: true, interval: true, crosshair: true }, panes: [{ paneId: 1, kind: "late.pane" }] };
const READS: Record<string, unknown> = { desks: [{ id: "d", active: true }], "desk/d/layout": NODE };
const posts: unknown[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method === "POST") posts.push(JSON.parse(String(init.body)));
  return Promise.resolve(Response.json(init?.method === "POST" ? {} : (READS[url.replace("/read/", "")] ?? null)));
}) as unknown as typeof fetch;

test("a pane whose body is still loading is waited for: the shot is taken of the loaded body, not of nothing", async () => {
  let arrive: () => void = () => {};
  const chunk = new Promise<void>((done) => (arrive = done));
  const Body = lazy(async () => (await chunk, { default: () => createElement("div", { "data-eid": "late-body" }) }));
  register([{ id: "late", panes: [{ kind: "late.pane", label: "Late", Icon: () => createElement("i"), Body }] }]);
  const shot: { seen: boolean | null } = { seen: null };
  Object.assign(window, { taji: { snapshot: { png: async () => ((shot.seen = document.querySelector('[data-eid="late-body"]') !== null), "PNG") } } });
  // The app's Realm gives the page its reads' cache, which the pane head reads a stored table's hosts through.
  await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(CapturePage)));
  await act(async () => hear("changed", { path: "ui/capture", record: { id: "a", of: "pane", pane: "1" } }));
  // The page is drawn and its body still loading. `settled` needs three quiet frames of this clock to pass a drawn pane: six give a shot taken too early the time to be taken.
  await until(() => document.querySelector("[data-pending]") !== null);
  for (let frames = 0; frames < 6; frames++) await act(async () => void (await new Promise((frame) => requestAnimationFrame(frame))));
  expect(shot.seen).toBeNull();
  await act(async () => arrive());
  await until(() => shot.seen !== null);
  expect(shot.seen).toBe(true);
  expect(posts).toContainEqual({ id: "a", png: "PNG" });
});

test("a captured pane and a captured answer read from the provider each pins, as the open window's do", async () => {
  const { PaneSource } = await import("@taji/plugin");
  const { useContext } = await import("react");
  const Body = () => createElement("div", { "data-eid": "picked" }, useContext(PaneSource)?.provider ?? "auto");
  register([{ id: "picked", panes: [{ kind: "picked.pane", label: "Picked", Icon: () => createElement("i"), source: "filings", Body }] }]);
  READS["desk/d/layout"] = { ...NODE, panes: [{ paneId: 1, kind: "picked.pane", provider: "one" }], answers: [{ pane_id: 2, kind: "picked.pane", props: null, title: null, provider: "two" }] };
  const shots: (string | null)[] = [];
  Object.assign(window, { taji: { snapshot: { png: async () => (shots.push(document.querySelector('[data-eid="picked"]')?.textContent ?? null), "PNG") } } });
  await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(CapturePage)));
  for (const pane of ["1", "2"]) {
    await act(async () => hear("changed", { path: "ui/capture", record: { id: pane, of: "pane", pane } }));
    await until(() => shots.length === Number(pane));
  }
  expect(shots).toEqual(["one", "two"]);
});

test("a captured pane and a captured answer this Taji cannot read draw the sentence, not their kind's empty body", async () => {
  register([{ id: "held", panes: [{ kind: "held.pane", label: "Held", Icon: () => createElement("i"), Body: () => createElement("div", { "data-eid": "held" }) }] }]);
  const row = { kind: "held.pane", props: null, title: null, state: "unread", sentence: "This Taji cannot read this pane as it was saved", unread: "root: unknown variant `gauge`" };
  READS["desk/d/layout"] = { ...NODE, panes: [{ paneId: 1, ...row }], answers: [{ pane_id: 2, ...row }] };
  const shots: unknown[] = [];
  const drawn = () => ["pane.state", "held"].map((eid) => document.querySelector(`[data-eid="${eid}"]`)?.textContent ?? null);
  Object.assign(window, { taji: { snapshot: { png: async () => (shots.push(drawn()), "PNG") } } });
  await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(CapturePage)));
  for (const pane of ["1", "2"]) {
    await act(async () => hear("changed", { path: "ui/capture", record: { id: pane, of: "pane", pane } }));
    await until(() => shots.length === Number(pane));
  }
  expect(shots).toEqual(Array(2).fill([row.sentence + row.unread, null]));
});
