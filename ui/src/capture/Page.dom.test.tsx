import { registerDom } from "@taji/kit/test/dom";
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
  await mountIn(createElement(CapturePage));
  const wait = (ms: number) => act(async () => void (await new Promise((tick) => setTimeout(tick, ms))));
  await act(async () => hear("changed", { path: "ui/capture", record: { id: "a", of: "pane", pane: "1" } }));
  await wait(200);
  await act(async () => arrive());
  for (let i = 0; i < 50 && shot.seen === null; i++) await wait(20);
  expect(shot.seen).toBe(true);
  expect(posts).toContainEqual({ id: "a", png: "PNG" });
});
