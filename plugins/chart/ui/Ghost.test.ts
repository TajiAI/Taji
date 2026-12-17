import { expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { placement } from "./AgentPoint";
import { signal } from "./frames";
import Ghost from "./Ghost";
import { layoutPanes, move, resolve } from "./panes";

// The price's pane moved below Volume: price at 2 under Volume at 1 on a 450px plot, a 1px separator between.
const stack = move(resolve([{ main: false, indicators: ["vol"], share: 1, collapsed: false, maximized: false }], [{ id: "vol", pane: "overlay" }]), 0, 1);
const band = layoutPanes(stack, 450)[stack.findIndex((one) => one.main)]!;

test("the price's pane sits below Volume", () => {
  expect(band).toEqual({ top: 151, h: 299 });
});

test("an agent point near the price pane's top is drawn there; one above it, in Volume, is chipped at the price pane's top", () => {
  expect(placement(100, 160, 800, band)).toEqual({ edge: null, at: { left: 100, top: 160 } });
  expect(placement(100, 440, 800, band)).toEqual({ edge: null, at: { left: 100, top: 440 } });
  expect(placement(100, 60, 800, band)).toEqual({ edge: "up", at: { left: 100, top: 155 } });
  expect(placement(-5, 60, 800, band).at.top).toBe(163);
});

test("a vertical's ghost spans the price pane, not the plot's top", () => {
  const view = { current: { x: (i: number) => i * 10, y: (p: number) => p, w: 800, band, edge: () => ({ i0: 0, i1: 80, p0: 0, p1: 450 }) } };
  const svg = renderToStaticMarkup(createElement("svg", null, createElement(Ghost, { shape: { kind: "vertical", i: 3 } as never, view, camera: signal(), stroke: signal() })));
  expect(svg).toContain('y1="151"');
  expect(svg).toContain('y2="450"');
});
