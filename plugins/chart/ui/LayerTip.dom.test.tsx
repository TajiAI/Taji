// A layer's hover tip is dismissible (Esc, as the overlay stack's topmost) and hoverable (pins after a dwell): WCAG 1.4.13.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { Drawn } from "./PluginLayers";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { LayerTip } = await import("./PluginLayers");
const { signal } = await import("./frames");
const { closeTopmost } = await import("@taji/plugin/test");

const layer = {
  id: "h", plugin: "taji-heat", model: null, band: [0, 100], dropped: 0, error: null,
  decl: { id: "taji-heat.map", label: "Heat", product: "taji-heat.cells", renderer: "taji.heatmap", slot: "above" },
  cols: { units: { value: "count" }, estimated: new Set<string>(), names: ["ts_utc", "value"], shape: "cells" },
  built: {
    rows: { length: 1, ts_utc: Float64Array.of(0), value: Float64Array.of(7) },
    shapes: { rects: { x0: Float64Array.of(0), x1: Float64Array.of(1), y0: Float64Array.of(10), y1: Float64Array.of(20), row: Uint32Array.of(0), rgba: Uint32Array.of(0) } },
  },
} as unknown as Drawn;
const scales = { times: [0], plotW: 100, edges: [0, 100] as [number, number], x: (i: number) => i, y: (p: number) => p, foot: (v: number) => 100 - 100 * v, inPrice: () => true, price: (v: number) => String(v) };

test("Esc with focus on the body closes a shown layer tip as the topmost overlay and it stays hidden for the same hit", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const cursor = signal();
  let aim: { px: number; py: number } | null = { px: 50, py: 15 };
  await act(async () => root.render(h(LayerTip, { layers: [layer], s: scales, cursor, aim: () => aim })));
  const move = (to: typeof aim) => act(async () => void ((aim = to), cursor.fire()));
  await move(aim);
  expect(host.querySelector(".layer-tip")).not.toBeNull();
  expect(document.activeElement).toBe(document.body);
  // `Frame.tsx`'s Esc is `closeTopmost() || leavePage(...)`: true says the tip closed and the page is not also left.
  let closed = false;
  await act(async () => void (closed = closeTopmost()));
  expect(closed).toBe(true);
  expect(host.querySelector(".layer-tip")).toBeNull();
  await move({ px: 51, py: 15 });
  expect(host.querySelector(".layer-tip")).toBeNull();
  await move(null);
  await move({ px: 50, py: 15 });
  expect(host.querySelector(".layer-tip")).not.toBeNull();
  await act(async () => root.unmount());
  host.remove();
});

test("a foot layer's tip finds its column by the strip's 0..1, not by price", async () => {
  const foot = {
    ...layer,
    band: null,
    decl: { ...layer.decl, slot: "foot", renderer: "taji.columns" },
    built: { ...layer.built!, shapes: { rects: { x0: Float64Array.of(0), x1: Float64Array.of(60_000), y0: Float64Array.of(0), y1: Float64Array.of(0.5), row: Uint32Array.of(0), rgba: Uint32Array.of(0) } } },
  } as unknown as Drawn;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const cursor = signal();
  let aim = { px: 0.5, py: 70 };
  const s = { ...scales, times: [0, 60] };
  await act(async () => root.render(h(LayerTip, { layers: [foot], s, cursor, aim: () => aim })));
  await act(async () => void cursor.fire());
  expect(host.querySelector(".layer-tip")).not.toBeNull();
  aim = { px: 0.5, py: 30 };
  await act(async () => void cursor.fire());
  expect(host.querySelector(".layer-tip")).toBeNull();
  await act(async () => root.unmount());
  host.remove();
});
