import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { registerDom } from "@taji/kit/test/dom";
import type { Columns } from "../layer/contract";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Chart, treemap } = await import("./index");
const { closeTopmost } = await import("../ui/overlays");

// happy-dom lays nothing out: the plot reads its size from this observer.
globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width: 400, height: 200 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};

type Row = { symbol: string; weight: number };
const rows = { length: 2, symbol: ["AAA", "BBB"], weight: Float64Array.from([3, 1]) } as Columns<Row>;

test("Esc with focus on the body closes a hovered tile's tip as the topmost overlay, and it stays hidden until another tile is hovered", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Chart label="Members" rows={rows} shapes={(size, tokens) => treemap(rows, { size: "weight" }, size, tokens)} />));
  const [a, b] = [...host.querySelectorAll(".chart-tile")];
  const hover = (tile: Element) => act(async () => void tile.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", clientX: 10, clientY: 10 })));
  await hover(a!);
  expect(host.querySelector(".chart-tip")).not.toBeNull();
  expect(document.activeElement).toBe(document.body);
  // The window's and a frame's Esc is `closeTopmost()`: true says the tip was the topmost, so the page is not also left.
  let closed = false;
  await act(async () => void (closed = closeTopmost()));
  expect(closed).toBe(true);
  expect(host.querySelector(".chart-tip")).toBeNull();
  await hover(a!);
  expect(host.querySelector(".chart-tip")).toBeNull();
  await hover(b!);
  expect(host.querySelector(".chart-tip")).not.toBeNull();
  await act(async () => root.unmount());
  host.remove();
});

const render = async (node: Parameters<ReturnType<typeof createRoot>["render"]>[0]) => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(node));
  return {
    host,
    done: async () => {
      await act(async () => root.unmount());
      host.remove();
    },
  };
};
const f64 = (...v: number[]) => Float64Array.from(v);
/** Two rects side by side, and in the left one two points, the second drawn the further left. */
const both = () => ({
  rects: { x0: f64(0, 200), x1: f64(199, 400), y0: f64(0, 0), y1: f64(200, 200), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
  scatter: { x: f64(100, 50), y: f64(50, 50), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
});

test("lines, areas and bands draw in an SVG the plot's size, a labelled one an image of that name", async () => {
  const { host, done } = await render(
    <Chart
      label="Paths"
      rows={rows}
      shapes={() => ({
        lines: [{ points: f64(0, 0, 400, 200), rgba: 0xff0000ff, width: 2, dashed: true, label: "Spot" }],
        areas: [{ points: f64(0, 10, 400, 20), baseline: 200, rgba: 0x00ff0080, label: "Payoff" }],
        bands: [{ upper: f64(0, 1, 400, 2), lower: f64(0, 8, 400, 9), rgba: 0x0000ff40, label: "Range" }],
      })}
    />,
  );
  expect(host.querySelector("svg.chart-marks")!.getAttribute("viewBox")).toBe("0 0 400 200");
  expect([...host.querySelectorAll('path[role="img"]')].map((p) => p.getAttribute("aria-label"))).toEqual(["Range", "Payoff", "Spot"]);
  const spot = host.querySelector('[aria-label="Spot"]')!;
  expect([spot.getAttribute("class"), spot.getAttribute("fill"), spot.getAttribute("stroke"), spot.getAttribute("stroke-width")]).toEqual(["chart-path dashed", "none", "#ff0000ff", "2"]);
  await done();
});

test("a scatter point is a named button: hover shows its tip, a click, Enter or Space picks its row, arrows move between points", async () => {
  const picked: number[] = [];
  const { host, done } = await render(
    <Chart label="Members" rows={rows} onPick={(row) => picked.push(row)} shapes={() => ({ scatter: { x: f64(10, 100), y: f64(50, 50), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([1, 0]) } })} />,
  );
  const [a, b] = [...host.querySelectorAll<SVGElement>("circle.chart-dot")];
  expect(a!.getAttribute("role")).toBe("button");
  expect(a!.getAttribute("aria-label")).toBe("Symbol BBB, Weight 1");
  expect([a!.getAttribute("tabindex"), b!.getAttribute("tabindex")]).toEqual(["0", "-1"]);
  await act(async () => void a!.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", clientX: 10, clientY: 50 })));
  expect(host.querySelector(".chart-tip")!.textContent).toBe("SymbolBBBWeight1");
  const key = (el: Element, key: string) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key })));
  await act(async () => a!.focus());
  await key(a!, "ArrowRight");
  expect(document.activeElement).toBe(b!);
  expect(b!.getAttribute("tabindex")).toBe("0");
  await key(b!, "Enter");
  await key(b!, " ");
  await act(async () => void a!.dispatchEvent(new MouseEvent("click", { bubbles: true })));
  expect(picked).toEqual([0, 0, 1]);
  expect(host.querySelector(".chart-box")!.getAttribute("data-chart-shapes")).toBe('{"rects":0,"labels":0,"marks":2}');
  await done();
});

test("marks past 10,000 points draw nothing but the refusal", async () => {
  const { host, done } = await render(<Chart label="Big" rows={rows} shapes={() => ({ lines: [{ points: new Float64Array(20_002), rgba: 1 }] })} />);
  expect(host.querySelector(".chart-said")!.textContent).toBe("Chart draws up to 10,000 points of lines, areas, bands and scatter; got 10,001");
  expect(host.querySelector("svg")).toBeNull();
  await done();
});

test("rects and the points inside them are two tab stops, each roved by its own arrows", async () => {
  const { host, done } = await render(
    <Chart
      label="Both"
      rows={rows}
      shapes={() => ({
        rects: { x0: f64(0, 200), x1: f64(199, 400), y0: f64(0, 0), y1: f64(200, 200), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
        scatter: { x: f64(50, 100), y: f64(50, 50), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
      })}
    />,
  );
  const all = [...host.querySelectorAll<HTMLElement>("[data-tile]")];
  const stops = () => all.map((el) => el.getAttribute("tabindex"));
  const right = async (from: HTMLElement) => {
    await act(async () => from.focus());
    await act(async () => void from.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "ArrowRight" })));
    return all.indexOf(document.activeElement as HTMLElement);
  };
  expect(stops()).toEqual(["0", "-1", "0", "-1"]);
  expect(await right(all[0]!)).toBe(1);
  expect(await right(all[2]!)).toBe(3);
  expect(stops()).toEqual(["-1", "0", "-1", "0"]);
  expect(host.querySelector(".chart-box")!.getAttribute("data-chart-shapes")).toBe('{"rects":2,"labels":0,"marks":2}');
  await done();
});

test("with no onPick a tile and a dot are images, not buttons, and the arrows still move between them", async () => {
  const { host, done } = await render(
    <Chart
      label="Both"
      rows={rows}
      shapes={() => ({
        rects: { x0: f64(0, 200), x1: f64(199, 400), y0: f64(0, 0), y1: f64(200, 200), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
        scatter: { x: f64(50, 100), y: f64(50, 50), rgba: Uint32Array.from([1, 2]), row: Uint32Array.from([0, 1]) },
      })}
    />,
  );
  const all = [...host.querySelectorAll<HTMLElement>("[data-tile]")];
  expect(all.map((el) => [el.getAttribute("role"), el.getAttribute("tabindex")])).toEqual([["img", "0"], ["img", "-1"], ["img", "0"], ["img", "-1"]]);
  await act(async () => all[0]!.focus());
  await act(async () => void all[0]!.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "ArrowRight" })));
  expect(document.activeElement).toBe(all[1]!);
  expect(host.querySelector(".chart-tip")!.textContent).toBe("SymbolBBBWeight1");
  await done();
});

test("Home and End reach the first and the last, of rects in their order and of points across the plot", async () => {
  const { host, done } = await render(<Chart label="Both" rows={rows} shapes={both} />);
  const all = [...host.querySelectorAll<HTMLElement>("[data-tile]")];
  const pressed = async (from: number, key: string) => {
    await act(async () => all[from]!.focus());
    const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, key });
    await act(async () => void all[from]!.dispatchEvent(event));
    return [all.indexOf(document.activeElement as HTMLElement), event.defaultPrevented];
  };
  expect([await pressed(0, "End"), await pressed(1, "Home"), await pressed(1, "End")]).toEqual([[1, true], [0, true], [1, true]]);
  expect([await pressed(2, "Home"), await pressed(3, "End")]).toEqual([[3, true], [2, true]]);
  await done();
});

test("a finger drawn across moves the tip to the rect under it and leaves it there; one drawn down, or tapped, moves none", async () => {
  const picked: number[] = [];
  const { host, done } = await render(<Chart label="Members" rows={rows} onPick={(row) => picked.push(row)} shapes={() => ({ rects: both().rects })} />);
  const [a] = [...host.querySelectorAll<HTMLElement>(".chart-tile")];
  // A finger's events all go to what it pressed.
  const touch = (type: string, clientX: number, clientY: number) => act(async () => void a!.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: "touch", clientX, clientY })));
  const tip = () => host.querySelector(".chart-tip")?.textContent;
  await touch("pointerdown", 100, 100);
  await touch("pointermove", 104, 100);
  await touch("pointermove", 130, 160);
  expect(tip()).toBeUndefined();
  await touch("pointerdown", 100, 100);
  await touch("pointermove", 120, 104);
  expect(tip()).toBe("SymbolAAAWeight3");
  await touch("pointermove", 260, 150);
  expect(tip()).toBe("SymbolBBBWeight1");
  await touch("pointermove", 120, 150);
  expect(tip()).toBe("SymbolAAAWeight3");
  // Past the plot's edge the finger is on the rect at that edge.
  await touch("pointermove", 900, 260);
  await touch("pointerup", 900, 260);
  await touch("pointerleave", 900, 260);
  expect(tip()).toBe("SymbolBBBWeight1");
  expect(picked).toEqual([]);
  expect(/^\.chart-box \{[^}]*\}/m.exec(readFileSync(join(import.meta.dir, "chart.css"), "utf8"))![0]).toContain("touch-action: pan-y pinch-zoom;");
  await done();
});
