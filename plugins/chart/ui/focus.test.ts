import { expect, test } from "bun:test";
import { barWords, dataAt, removeAct } from "./focus";
import { volume } from "./marks";

const CHART = "desk/d/chart/1";
// Fri 31 Jul and Mon 3 Aug 2026, each at its 09:30 ET open.
const rows = [
  { t: Date.UTC(2026, 6, 31, 13, 30) / 1000, o: 98, h: 101, l: 97, c: 99, v: 50_000_000 },
  { t: Date.UTC(2026, 7, 3, 13, 30) / 1000, o: 100, h: 105, l: 99, c: 104, v: 60_000_000 },
];
const f = {
  title: "SPY · 1D · AMEX",
  rows,
  daily: true,
  zone: "America/New_York",
  price: (v: number) => v.toFixed(2),
  groups: [
    { id: "v", title: "Vol", outputs: [{ name: "Volume", color: "", v: rows.map((r) => r.v), format: "volume" as const, colors: ["#ef535080", "#26a69a80"] }] },
    { id: "r", title: "RSI (14, close)", outputs: [{ name: "RSI", color: "#8e1599", v: [null, 60], format: "value" as const }] },
  ],
};

test("the Data window reads the hovered bar in the rows and words, the volume in its column's colour unblended", () => {
  const items = dataAt(f, 1).map(({ group, title, text, tone, color }) => [group, title, text, tone ?? color]);
  expect(items).toEqual([
    ["", "Date", "Mon 03 Aug '26", null],
    ["SPY · 1D · AMEX", "Open", "100.00", "up"],
    ["SPY · 1D · AMEX", "High", "105.00", "up"],
    ["SPY · 1D · AMEX", "Low", "99.00", "up"],
    ["SPY · 1D · AMEX", "Close", "104.00", "up"],
    ["SPY · 1D · AMEX", "Change", "+5.00 (+5.05%)", "up"],
    ["SPY · 1D · AMEX", "Vol", volume(60_000_000), "up"],
    ["SPY · 1D · AMEX", "Last day change", "+5.00 (+5.05%)", "up"],
    ["Vol", "Volume", volume(60_000_000), "#26a69a"],
    ["RSI (14, close)", "RSI", "60.00", "#8e1599"],
  ]);
});

test("a bar with no previous one has no change, an output with no value reads ∅", () => {
  const items = dataAt(f, 0);
  expect(items.find((one) => one.title === "Change")!.text).toBe("∅");
  expect(items.find((one) => one.title === "RSI")!.text).toBe("∅");
});

test("an intraday bar splits its date and its time", () => {
  const titles = dataAt({ ...f, daily: false }, 1).slice(0, 2).map((one) => one.title);
  expect(titles).toEqual(["Date", "Time"]);
});

test("a tree row's Remove posts what the agent's tool posts; the series has none", () => {
  expect(removeAct(CHART, { id: "o1", kind: "drawing", title: "", tool: "hline" })).toEqual({ path: `${CHART}/delete_object`, body: { id: "o1" } });
  const { path, body } = removeAct(CHART, { id: "i1", kind: "indicator", title: "RSI (14, close)" })!;
  expect({ path, body }).toEqual({ path: `${CHART}/remove_indicator`, body: { id: "i1" } });
  expect(removeAct(CHART, { id: "series", kind: "series", title: "SPY · AMEX, 1D" })).toBeNull();
});

test("a bar in words, as the keyboard's crosshair reads it: the date, or date and time, then its open, high, low, close and volume", () => {
  expect(barWords(rows, 1, true, "America/New_York", f.price)).toBe(`Mon 03 Aug '26, open 100.00, high 105.00, low 99.00, close 104.00, volume ${volume(60_000_000)}`);
  expect(barWords(rows, 0, false, "America/New_York", f.price)).toBe(`Fri 31 Jul '26   09:30, open 98.00, high 101.00, low 97.00, close 99.00, volume ${volume(50_000_000)}`);
});
