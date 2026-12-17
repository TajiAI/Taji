import { expect, test } from "bun:test";
import type { CatalogRow } from "./Catalog";
import { inputKeys, looksOf, panelTitle, shortOf, titleOf } from "./looks";
import type { Indicator, Meta } from "./marks";

const SHOWN = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const meta = (name: string, legend: Meta["legend"], rest: Partial<Meta> = {}): Meta => ({ name, definition: `${name.toLowerCase()}@1`, legend, levels: [], fills: [], show: SHOWN, ...rest });
const RSI = meta("RSI", [{ text: "14", key: "length" }, { text: "close", key: "source" }], {
  levels: [{ value: 70, color: "#c0c0c0" }, { value: 30, color: "#c0c0c0" }],
  fills: [{ between: { levels: [0, 1] }, title: "Background", colors: ["#9915ff"], alpha: 0.1 }],
});
const BB = meta("BB", [{ text: "20", key: "length" }, { text: "close" }, { text: "2", key: "mult" }], { fills: [{ between: { plots: [0, 2] }, title: "Background", colors: ["#138484"], alpha: 0.05 }] });
const tokens = { accent: "#d8b46a", up: "#089981", down: "#f23645" };
const out = (id: string, name: string, extra: Partial<Indicator> = {}): Indicator => ({ id, name, pane: "subplot", color: null, kind: "line", v: [], ...extra });

test("a legend title and its inputs are the kernel's", () => {
  expect(titleOf(RSI)).toEqual({ name: "RSI", inputs: ["14", "close"] });
  expect(titleOf(meta("Vol", []))).toEqual({ name: "Vol", inputs: [] });
  expect(titleOf(undefined, "series:x")).toEqual({ name: "series:x", inputs: [] });
});

test("the panels' title puts the inputs in brackets", () => {
  expect(panelTitle(titleOf(RSI))).toBe("RSI (14, close)");
  expect(panelTitle(titleOf(meta("Vol", [])))).toBe("Vol");
});

test("each legend input names its param for the tooltip: RSI's 14 is its Length; fixed text names none", () => {
  expect(inputKeys(RSI)).toEqual(["length", "source"]);
  expect(inputKeys(meta("X", [{ text: "Session" }]))).toEqual([null]);
  expect(inputKeys(undefined)).toEqual([]);
});

test("an output's colour is its served one, with accent read off the tokens; a binding override is no more", () => {
  const macd = meta("MACD", []);
  const plot = (title: string, color: string) => ({ title, color, offset: 0, width: 1, visible: true });
  const looks = looksOf(
    [out("r", "rsi", { meta: RSI, plot: plot("RSI", "#8e1599") }), out("m", "macd", { meta: macd, plot: plot("MACD", "accent") }), out("m", "signal", { meta: macd, plot: plot("Signal", "#ff6a00") }), out("m", "hist", { meta: macd, plot: plot("Histogram", "#26a69a"), color: "#26a69a" }), out("x", "x")],
    tokens,
  );
  expect(looks.map((one) => one.color)).toEqual(["#8e1599", "#d8b46a", "#ff6a00", "#26a69a", null]);
  expect(looks.map((one) => one.output)).toEqual([0, 0, 1, 2, 0]);
  expect(looks[2]!.study!.outputs).toEqual(["MACD", "Signal", "Histogram"]);
});

test("RSI's levels and fill, and Bollinger's fill between its outputs, come off the stream's metadata", () => {
  const [rsi] = looksOf([out("r", "rsi", { meta: RSI })], tokens);
  expect(rsi!.study).toEqual({
    levels: [{ value: 70, color: "#c0c0c0", visible: true }, { value: 30, color: "#c0c0c0", visible: true }],
    fills: [{ between: { levels: [0, 1] }, title: "Background", colors: ["#9915ff"], alpha: 0.1, visible: true }],
    outputs: ["rsi"],
  });
  const bands = looksOf([out("b", "upper", { meta: BB }), out("b", "basis", { meta: BB }), out("b", "lower", { meta: BB })], tokens);
  expect(bands[0]!.study!.fills).toEqual([{ between: { plots: [0, 2] }, title: "Background", colors: ["#138484"], alpha: 0.05, visible: true }]);
  expect(bands[0]!.study!.levels).toBeUndefined();
});

test("a painted fill keeps its palette, tokens read; a hidden level or fill says so; a binding with no metadata has no study", () => {
  const cloud = meta("Ichimoku", [], {
    levels: [{ value: 0.5, color: "accent" }, { value: 1, color: "#ffffff", visible: false }],
    fills: [{ between: { plots: [2, 3] }, title: "Cloud Fill", colors: ["#43a047", "down"], alpha: 0.1 }, { between: { levels: [0, 1] }, title: "Background", colors: ["accent"], alpha: 0.2, visible: false }],
  });
  const [one, bare] = looksOf([out("a", "a", { meta: cloud }), out("b", "b")], tokens);
  expect(one!.study!.levels).toEqual([{ value: 0.5, color: "#d8b46a", visible: true }, { value: 1, color: "#ffffff", visible: false }]);
  expect(one!.study!.fills.map(({ colors, visible }) => [colors, visible])).toEqual([[["#43a047", "#f23645"], true], [["#d8b46a"], false]]);
  expect(bare!.study).toBeUndefined();
});

test("a valueless entry, a binding with no outputs, has its binding's study, no colour and its name as its one title", () => {
  const zig = meta("Zigzag", []);
  const [one] = looksOf([out("z", "", { valueless: true, meta: zig, plot: { title: "Zigzag", color: "", offset: 0, width: 1, visible: true }, v: [null, null] })], tokens);
  expect(one).toEqual({ study: { fills: [], outputs: ["Zigzag"] }, output: 0, color: null });
});

test("the catalog row names an indicator by its legend name, else by the fallback", () => {
  const rows = [{ id: "bollinger@1", indicator: { short: "BB" } }] as CatalogRow[];
  expect([shortOf(rows, "bollinger@1"), shortOf(rows, "gone@1"), shortOf(rows, "gone@1", "Gone")]).toEqual(["BB", "gone@1", "Gone"]);
});
