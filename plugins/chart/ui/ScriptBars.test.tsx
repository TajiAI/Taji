import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import type { Indicator, Meta, ScriptBars as Bars } from "./marks";
import ScriptBars, { panelCaption, panelFit, panelScale, panelTick } from "./ScriptBars";

const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const panel = (values: (number | null)[], more: Partial<Bars> = {}): Bars => ({
  caption: "net by expiry",
  unit: "usd",
  signed: true,
  estimate: true,
  categories: values.map((value, i) => ({ label: `C${i}`, sub: `${i}d`, value })),
  ...more,
});
/** A valueless binding `id` on `pane` holding `bars`. */
const expiries = (id: string, bars: Bars, o: { pane?: "overlay" | "subplot"; show?: Partial<Meta["show"]> } = {}): Indicator => ({
  id,
  name: "",
  valueless: true,
  pane: o.pane ?? "subplot",
  meta: { name: "GEX expiries", definition: "gex_expiries@1", legend: [], levels: [], fills: [], show: { ...SHOWN, ...o.show }, drawings: { lines: [], tables: [], bars } },
  v: [null],
});
const BAND = { top: 400, h: 168, p0: -1e9, p1: 3e9 };
const sy = (v: number) => BAND.top + BAND.h - ((v - BAND.p0) / (BAND.p1 - BAND.p0)) * BAND.h;
const draw = (indicators: Indicator[], strips: number[], o: { hidden?: string[]; w?: number } = {}) =>
  renderToStaticMarkup(<ScriptBars indicators={indicators} strips={strips} bands={[BAND]} ys={[{ sy, ticks: [-1e9, 0, 1e9, 2e9] }]} w={o.w ?? 1200} hidden={new Set(o.hidden)} price={(v) => v.toFixed(2)} />);
const count = (html: string, what: string) => html.split(what).length - 1;

test("a counted unit scales by its largest value, others not; the caption adds the scale's word and estimate", () => {
  expect(panelScale(panel([2.48e9, -0.6e9]))).toEqual({ size: 1e9, word: "billions" });
  expect(panelScale(panel([4200, null]))).toEqual({ size: 1e3, word: "thousands" });
  expect(panelScale(panel([999]))).toEqual({ size: 1, word: "" });
  expect(panelScale(panel([2.48e9], { unit: "percent" }))).toEqual({ size: 1, word: "" });
  expect(panelCaption(panel([2.48e9]))).toBe("net by expiry, billions, estimate");
  expect(panelCaption(panel([12], { caption: "", estimate: false }))).toBe("");
});

test("the fit holds zero and every value, 40 px clear at the top and 46 at the foot; ticks print in the scale to one place", () => {
  expect(panelFit(panel([3, -1, null]), 168)).toEqual([-1 - (4 / 82) * 46, 3 + (4 / 82) * 40]);
  expect(panelFit(panel([null]), 168)).toEqual([-(1 / 82) * 46, 1 + (1 / 82) * 40]);
  const tick = panelTick(panel([3e9]), (v) => v.toFixed(2));
  expect([tick(-1e9), tick(0), tick(3e9)]).toEqual(["−1.0", "0.0", "3.0"]);
  expect(panelTick(panel([4], { unit: "percent" }), (v) => v.toFixed(2))(2)).toBe("2.00%");
});

test("twelve categories draw twelve bars, each labelled, its value signed in the panel's scale; below zero hatched", () => {
  const values = Array.from({ length: 12 }, (_, i) => (i - 2) * 1e8);
  const html = draw([expiries("g", panel(values))], [0]);
  expect(html).toContain('<div class="script-bars" data-eid="pane.bars" data-binding="g" style="top:400px;height:168px">');
  expect(html).toContain('role="img" aria-label="net by expiry, millions, estimate"');
  expect(count(html, 'class="sb-bar"')).toBe(12);
  expect(count(html, 'class="sb-label"')).toBe(12);
  expect(count(html, 'class="sb-sub"')).toBe(12);
  expect(count(html, 'data-sign="negative"')).toBe(2);
  expect(count(html, "fill:url(#")).toBe(2);
  expect(html).toContain("<title>C0 0d: −200.00</title>");
  expect(html).toContain("<title>C2 2d: +0.00</title>");
});

test("fifty categories in a 600 px plot thin the labels to every fourth (a 12 px slot) and still draw fifty bars", () => {
  const html = draw([expiries("g", panel(Array.from({ length: 50 }, (_, i) => (i + 1) * 1e7)))], [0], { w: 600 });
  expect(count(html, 'class="sb-bar"')).toBe(50);
  expect(count(html, 'class="sb-label"')).toBe(13);
  expect(count(html, 'class="sb-value"')).toBe(13);
});

test("a null value draws no bar and no value label; its category labels stay", () => {
  const html = draw([expiries("g", panel([1e9, null]))], [0]);
  expect(count(html, 'class="sb-bar"')).toBe(1);
  expect(count(html, 'class="sb-value"')).toBe(1);
  expect(count(html, 'class="sb-label"')).toBe(2);
  expect(html).toContain("<title>C1 1d: —</title>");
});

test("a hidden binding, one off its interval and one on the price pane draw nothing", () => {
  expect(draw([expiries("g", panel([1e9]))], [0], { hidden: ["g"] })).toBe("");
  expect(draw([expiries("g", panel([1e9]), { show: { interval: false } })], [0])).toBe("");
  expect(draw([expiries("g", panel([1e9]), { pane: "overlay" })], [-1])).toBe("");
});
