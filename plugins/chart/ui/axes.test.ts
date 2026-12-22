import { expect, test } from "bun:test";
import { scaleLinear, scaleUtc } from "d3-scale";
import { AxisHold, axisWidth, boldTicks, heldAxisWidth, columns, edgeClose, hiLo, isDaily, lightFill, slotsAfter, stackTags, tagSpan, clearOfTags, priceFormat, priceTicks, stampOf, textWidth, thirtySecondsStep, thirtySecondsTicks, timeTicks } from "./axes";
import { priceStep } from "@taji/kit/chart/steps";
import type { Row } from "@taji/plugin";
import { TimeScale } from "./timescale";

/** `n` bars `step` seconds apart from `from`, prices nobody reads. */
const series = (from: number, step: number, n: number): Row[] =>
  Array.from({ length: n }, (_, i) => ({ t: from + i * step, o: 10, h: 11, l: 9, c: 10, v: 1 }));

// 2025-12-01 00:00 UTC, daily; 90 bars carries it past the new year.
const daily = series(1_764_547_200, 86_400, 90);
// 2026-03-02 13:30 UTC (08:30 ET), one minute a bar, past ET midnight.
const intraday = series(1_772_458_200, 60, 2_000);

const evenly = (rows: Row[], plotW: number) => (i: number) => (i / Math.max(rows.length - 1, 1)) * plotW;

test.each([
  [daily, "D"],
  [intraday, "1m"],
] as const)("no two kept time ticks overlap, and none is clipped at either edge (%#)", (rows, timeframe) => {
  const ticks = timeTicks(rows, 0, rows.length - 1, 900, timeframe, evenly(rows, 900));
  expect(ticks.length).toBeGreaterThanOrEqual(2);
  for (const tick of ticks) {
    const half = (tick.label.length * 6 + 10) / 2;
    expect(tick.x - half).toBeGreaterThanOrEqual(0);
    expect(tick.x + half).toBeLessThanOrEqual(900);
  }
  for (let n = 1; n < ticks.length; n++) {
    const right = ticks[n - 1]!.x + (ticks[n - 1]!.label.length * 6 + 10) / 2;
    const left = ticks[n]!.x - (ticks[n]!.label.length * 6 + 10) / 2;
    expect(left).toBeGreaterThan(right);
  }
});

test("a tick step under a minute labels the seconds, so a 1 s chart's labels are distinct", () => {
  // 300 one-second bars from 17:59:45 New York, 2026-12-01 (the first tick at x 0 is clipped): 1,800 px at 20 ticks gives a 15 s step.
  const rows = series(Date.UTC(2026, 11, 1, 22, 59, 45) / 1000, 1, 300);
  const ticks = timeTicks(rows, 0, rows.length - 1, 1800, "1s", evenly(rows, 1800));
  const labels = ticks.map((tick) => tick.label);
  expect(new Set(labels).size).toBe(labels.length);
  expect(labels.slice(0, 5)).toEqual(["18:00", "18:00:15", "18:00:30", "18:00:45", "18:01"]);
});

test("a daily tick reads the words: the year, the month's name, else the day's number", () => {
  const ticks = timeTicks(daily, 0, daily.length - 1, 900, "D", evenly(daily, 900));
  for (const tick of ticks) expect(tick.label).toMatch(tick.bold ? /^(\d{4}|[A-Z][a-z]{2})$/ : /^\d{1,2}$/);
  expect(ticks.some((tick) => tick.label === "2026")).toBe(true);
  expect(ticks.some((tick) => /^[A-Z]/.test(tick.label))).toBe(true);
});

test("a tick is bold at a boundary: a new month or year daily, a new day intraday", () => {
  const days = timeTicks(daily, 0, daily.length - 1, 900, "D", evenly(daily, 900));
  const month = (i: number) => new Date(daily[i]!.t * 1000).toLocaleDateString("en-US", { timeZone: "UTC", year: "numeric", month: "numeric" });
  days.forEach((tick, n) => expect(tick.bold).toBe(month(tick.i) !== month(n ? days[n - 1]!.i : 0)));
  expect(days.some((tick) => tick.bold)).toBe(true);
  for (const tick of timeTicks(intraday, 0, intraday.length - 1, 900, "1m", evenly(intraday, 900))) expect(tick.bold).toBe(!tick.label.includes(":"));
});

test("an intraday tick reads its time, and the first one of a new New York day its date alone", () => {
  const ticks = timeTicks(intraday, 0, intraday.length - 1, 900, "1m", evenly(intraday, 900));
  expect(ticks.length).toBeGreaterThan(4);
  for (const tick of ticks) expect(tick.label).toMatch(/^(\d\d:\d\d|[A-Z][a-z]{2} \d+)$/);
  const dates = ticks.filter((tick) => !tick.label.includes(":"));
  expect(dates.map((tick) => tick.label)).toEqual(["Mar 3"]);
  // The date stands on the first tick of Mar 3; every tick before it is Mar 2's.
  const at = ticks.indexOf(dates[0]!);
  for (const tick of ticks.slice(0, at)) expect(stampOf(intraday[tick.i]!.t, false)).toContain(" 02 Mar ");
  expect(stampOf(intraday[dates[0]!.i]!.t, false)).toContain(" 03 Mar ");
});

test("the crosshair's stamp: weekday and date, then the time intraday", () => {
  // 2025-04-09 14:30 UTC is 10:30 in New York.
  expect(stampOf(1_744_209_000, false)).toBe("Wed 09 Apr '25   10:30");
  expect(stampOf(1_744_209_000, true)).toBe("Wed 09 Apr '25");
  expect(stampOf(1_744_209_000, false, "America/New_York", false)).toBe("09 Apr '25   10:30");
});

/** Weekday sessions from `from` (a UTC midnight), `n` of them. */
const sessions = (from: number, n: number): Row[] => {
  const rows: Row[] = [];
  for (let t = from; rows.length < n; t += 86_400) if (![0, 6].includes(new Date(t * 1000).getUTCDay())) rows.push({ t, o: 10, h: 11, l: 9, c: 10, v: 1 });
  return rows;
};

/** Sessions from 2026-07-01 to 2026-10-23, Labor Day (Sep 7) closed, as the SPX 1D. */
const fall = sessions(Date.UTC(2026, 6, 1) / 1000, 83).filter((row) => row.t !== Date.UTC(2026, 8, 7) / 1000);

test("1D picks the tier by bar spacing: months alone at 12.8 px a bar, every fourth bar from a month's first at 13.45", () => {
  const from = fall.findIndex((row) => row.t === Date.UTC(2026, 7, 3) / 1000);
  const at = (pitch: number) => timeTicks(fall, from, fall.length - 1, 820, "D", (i) => 20 + (i - from) * pitch).map((t) => t.label);
  expect(at(12.8)).toEqual(["Aug", "Sep", "Oct"]);
  // At 12.83-13.45 px: Aug 31 and Sep 30, a bar before a month's first, give way to it.
  expect(at(13.45)).toEqual(["Aug", "7", "13", "19", "25", "Sep", "8", "14", "18", "24", "Oct", "7", "13", "19", "23"]);
});

test("past months' room 1D thins to every second month, then a year and July", () => {
  // 2023-2026 sessions less the nine closed weekdays a year, near enough: 252 a year.
  const rows = sessions(Date.UTC(2023, 0, 2) / 1000, 1300).filter((_, k) => k % 29 !== 28);
  const at = (pitch: number) => {
    const from = rows.length - 1 - Math.floor(1230 / pitch);
    return timeTicks(rows, from, rows.length - 1, 1271, "D", (i) => 20 + (i - from) * pitch).map((t) => t.label);
  };
  // Months 53 px apart stand, those nearer drop.
  expect(at(2.53).filter((label) => /^[A-Z]/.test(label)).length).toBeGreaterThan(12);
  expect(at(1.84).every((label) => /^(\d{4}|Mar|May|Jul|Sep|Nov)$/.test(label))).toBe(true);
  expect(at(1.2).every((label) => /^(\d{4}|Jul)$/.test(label))).toBe(true);
  // W and M by the same rule: 100 weeks from 2024-11-04 at 12.4 px a week, 24 months at 53 px.
  const labels = (rows: Row[], timeframe: string) => timeTicks(rows, 0, rows.length - 1, 1271, timeframe, (i) => 20 + (i / (rows.length - 1)) * 1230).map((t) => t.label);
  expect(labels(series(1_730_678_400, 7 * 86_400, 100), "W")).toEqual(["2024", "2025", "Mar", "May", "Jul", "Sep", "Nov", "2026", "Mar", "May", "Jul", "Sep"]);
  const months = Array.from({ length: 24 }, (_, i) => ({ t: Date.UTC(2024, 9 + i, 1) / 1000, o: 10, h: 11, l: 9, c: 10, v: 1 }));
  expect(labels(months, "M")).toEqual(["2024", "Nov", "Dec", "2025", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "2026", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep"]);
});

test("a series' first bar, in view, opens its year", () => {
  const rows = sessions(1_774_483_200, 140);
  expect(timeTicks(rows, 0, rows.length - 1, 1271, "D", (i) => 20 + i * 8.5)[0]).toMatchObject({ i: 0, label: "2026", bold: true });
});

test("a tick that would clip at zero is dropped rather than squeezed", () => {
  // Every index lands on x = 4: each label's half-width crosses the left edge.
  const ticks = timeTicks(daily, 0, daily.length - 1, 900, "D", () => 4);
  expect(ticks).toEqual([]);
});

test("an empty or single-bar window has no time axis at all", () => {
  expect(timeTicks([], 0, 3, 900, "D", () => 10)).toEqual([]);
  expect(timeTicks(daily, 0, 0, 900, "D", evenly(daily, 900))).toEqual([]);
});

test("price ticks are every multiple of the step off the two edges: the last tag draws over the one under it", () => {
  const y = scaleLinear().domain([100, 200]).range([400, 0]);
  // The grid and the labels' decimals count on every one; `clearOfTags` takes the covered ones off the drawn labels.
  expect(priceTicks(y)).toEqual([110, 120, 130, 140, 150, 160, 170, 180, 190]);
});

test("a tick label a tag stands over is not drawn, one a label's height clear of it is", () => {
  const y = scaleLinear().domain([100, 200]).range([400, 0]);
  const ticks = priceTicks(y);
  // 150 stands at y 200, each step 40 px.
  expect(clearOfTags(ticks, y, [tagSpan(200)])).toEqual([110, 120, 130, 140, 160, 170, 180, 190]);
  // A tag 10 px off its tick still covers its label: 184.20 over 184.00, not a smudge of both.
  expect(clearOfTags(ticks, y, [tagSpan(210)])).not.toContain(150);
  expect(clearOfTags(ticks, y, [tagSpan(190)])).not.toContain(150);
  // 16 px off: the label's ink is clear of the tag.
  expect(clearOfTags(ticks, y, [tagSpan(184)])).toContain(150);
  expect(clearOfTags(ticks, y, [])).toEqual(ticks);
});

test("a counting last tag covers the label under its countdown line", () => {
  const y = scaleLinear().domain([100, 200]).range([400, 0]);
  const ticks = priceTicks(y);
  // The countdown reaches 22 px under the last, to y 182: short of 150's label at 200.
  expect(clearOfTags(ticks, y, [tagSpan(160, true)])).toContain(150);
  // At y 185 the countdown reaches 207: 150's label at 200 is under it.
  expect(clearOfTags(ticks, y, [tagSpan(185, true)])).not.toContain(150);
  expect(clearOfTags(ticks, y, [tagSpan(185)])).toContain(150);
});

test("a 1D bar reads its session date in New York, UTC and Tokyo", () => {
  // 2026-07-22 00:00 UTC, the kernel's stamp of that session's bar: Jul 21 20:00 in New York.
  const days = series(1_784_678_400, 86_400, 60);
  for (const zone of ["America/New_York", "UTC", "Asia/Tokyo"]) {
    expect(stampOf(days[0]!.t, true, zone)).toBe("Wed 22 Jul '26");
    const ticks = timeTicks(days, 0, days.length - 1, 900, "D", evenly(days, 900), zone);
    expect(ticks.length).toBeGreaterThan(2);
    for (const tick of ticks.filter((t) => !t.bold)) expect(tick.label).toBe(String(new Date(days[tick.i]!.t * 1000).getUTCDate()));
  }
});

test("a strip's ticks stay inside its own band", () => {
  const y = scaleLinear().domain([0, 100]).range([500, 400]);
  for (const value of priceTicks(y)) {
    expect(y(value)).toBeGreaterThanOrEqual(408);
    expect(y(value)).toBeLessThanOrEqual(492);
  }
});

test("a price label carries at least the instrument's decimals", () => {
  const y = scaleLinear().domain([100, 200]).range([400, 0]);
  const ticks = priceTicks(y);
  expect(priceFormat(y, ticks, 2)(150)).toBe("150.00");
  const fine = scaleLinear().domain([1.2, 1.205]).range([400, 0]);
  expect(priceFormat(fine, fine.ticks(8), 2)(1.2015)).toBe("1.2015");
  expect(priceFormat(fine, fine.ticks(8), 5)(1.2015)).toBe("1.20150");
});

test("a price label groups thousands", () => {
  const y = scaleLinear().domain([21400, 21540]).range([400, 0]);
  expect(priceFormat(y, priceTicks(y), 2)(21480.25)).toBe("21,480.25");
});

test("a treasury's axis steps in whole 32nds or points, near d3's density, never under the tick", () => {
  expect(thirtySecondsStep(0.06, 1 / 64)).toBe(2 / 32);
  expect(thirtySecondsStep(0.01, 1 / 64)).toBe(1 / 64);
  expect(thirtySecondsStep(0.01, 1 / 32)).toBe(1 / 32);
  expect(thirtySecondsStep(0.4, 1 / 64)).toBe(16 / 32);
  expect(thirtySecondsStep(1.6, 1 / 32)).toBe(2);
  expect(thirtySecondsStep(4, 1 / 32)).toBe(5);
  // 110 to 111.2 on 768 px: 16 ticks wanted, 0.075 a tick, so 2/32 apart.
  const y = scaleLinear().domain([110, 111.2]).range([768, 0]);
  const ticks = thirtySecondsTicks(y, 1 / 64);
  expect(ticks.length).toBeGreaterThan(10);
  for (let i = 1; i < ticks.length; i++) expect(ticks[i]! - ticks[i - 1]!).toBeCloseTo(2 / 32, 9);
  for (const t of ticks) expect((t * 32) % 2).toBeCloseTo(0, 9);
});

test("intraday labels and stamps read in the display zone; a daily date stays the session's", () => {
  // 2025-04-09 22:00 UTC: 18:00 in New York, 07:00 the next day in Tokyo.
  expect(stampOf(1_744_236_000, false, "America/New_York")).toBe("Wed 09 Apr '25   18:00");
  expect(stampOf(1_744_236_000, false, "Asia/Tokyo")).toBe("Thu 10 Apr '25   07:00");
  expect(stampOf(1_744_236_000, true, "Asia/Tokyo")).toBe("Wed 09 Apr '25");
  const at = (zone: string) => timeTicks(intraday, 0, intraday.length - 1, 900, "1m", evenly(intraday, 900), zone);
  const [york, tokyo] = [at("America/New_York"), at("Asia/Tokyo")];
  // Each zone's ticks land on its own clock's steps (3 h at this width): 09:00, 12:00 in Tokyo as 09:00, 12:00 in New York.
  for (const tick of [...york, ...tokyo].filter((one) => !one.bold)) expect(tick.label).toMatch(/^(00|03|06|09|12|15|18|21):00$/);
  for (const tick of tokyo) expect(stampOf(intraday[tick.i]!.t, false, "Asia/Tokyo")).toContain(tick.bold ? tick.label.split(" ")[0]! : tick.label);
  expect(tokyo[0]!.label).not.toBe(york[0]!.label);
  const days = (zone: string) => timeTicks(daily, 0, daily.length - 1, 900, "D", evenly(daily, 900), zone).map((t) => t.label);
  expect(days("Asia/Tokyo")).toEqual(days("America/New_York"));
});

test("hiLo is the highest high and lowest low of the bars in the window, by index", () => {
  const rows = series(0, 60, 10).map((row, i) => ({ ...row, h: [11, 12, 30, 13, 12, 11, 14, 11, 11, 11][i]!, l: [9, 2, 8, 7, 8, 5, 8, 9, 9, 9][i]! }));
  expect(hiLo(rows, 0, 9)).toEqual({ high: { i: 2, price: 30 }, low: { i: 1, price: 2 } });
  // A bar whose centre is off screen is not in the window.
  expect(hiLo(rows, 2.6, 8.4)).toEqual({ high: { i: 6, price: 14 }, low: { i: 5, price: 5 } });
  expect(hiLo(rows, -5, 0)).toEqual({ high: { i: 0, price: 11 }, low: { i: 0, price: 9 } });
  expect(hiLo(rows, 20, 30)).toBeNull();
  expect(hiLo([], 0, 5)).toBeNull();
});

test("the price axis is the widest label's ink and its room, rounded up to even", () => {
  // The widest label's ink, digits as 0, to the width.
  const measured = [[52.48, 72], [50.01, 70], [47.98, 68], [51.52, 72], [52.59, 72], [40.42, 60], [40.48, 60], [32.92, 52], [65.72, 86], [70.65, 90]];
  for (const [ink, w] of measured) expect(axisWidth(["0"], () => ink!)).toBe(w!);
});

test("a step of 2.5 or 5 bolds every other label, any other step every fifth, counted from zero", () => {
  expect([...boldTicks([700, 710, 720, 730, 740, 750], 10)]).toEqual([700, 750]);
  expect([...boldTicks([702.5, 705, 707.5, 710], 2.5)]).toEqual([705, 710]);
  expect([...boldTicks([12, 16, 20, 24, 40], 4)]).toEqual([20, 40]);
  expect([...boldTicks([0.0005, 0.001, 0.0015], 0.0005)]).toEqual([0.001]);
  expect(boldTicks([705], 5).size).toBe(0);
  // Two ticks left two steps apart (the rest cleared off the tag or a Precision): the step is the axis's, not their gap.
  expect([...boldTicks([700, 720], 10)]).toEqual([700]);
});

test("a left axis puts the axis rect at x 0 and the plot after it; a right one the other way round", () => {
  expect(columns("left", 900, 60)).toEqual({ plot: { x: 60, w: 840 }, axis: { x: 0, w: 60 } });
  expect(columns("right", 900, 60)).toEqual({ plot: { x: 0, w: 840 }, axis: { x: 840, w: 60 } });
});

test("the price step is the least of 1, 2, 2.5, 4 and 5 times a power of ten standing 30 px tall, 2.5 and 4 only from 1 up", () => {
  expect(priceStep(700, 740, 594)).toBe(2.5);
  expect(priceStep(0, 40, 300)).toBe(4);
  expect(priceStep(0.07, 0.074, 594)).toBe(0.0005);
  expect(priceStep(0.01, 0.45, 594)).toBe(0.05);
});

test("a known tick steps the price axis on whole ticks: an ES-like 0.25 never labels 5,000.40", () => {
  const y = scaleLinear().domain([4999.7, 5001.1]).range([600, 0]);
  // Today's rule wants 0.1 here; the least multiple of the tick at or over it is the tick.
  expect(priceStep(4999.7, 5001.1, 600, 0.25)).toBe(0.25);
  const ticks = priceTicks(y, 0.25);
  expect(ticks).toEqual([4999.75, 5000, 5000.25, 5000.5, 5000.75, 5001]);
  // A wider window steps on the price ladder where it lands on whole ticks: 0.5, 1, 2.5…
  expect(priceStep(4990, 5010, 600, 0.25)).toBe(1);
  expect(priceStep(4950, 5050, 600, 0.25)).toBe(5);
});

test("an equity's cent tick and no tick keep the price ladder's steps", () => {
  const y = scaleLinear().domain([187.3, 189.1]).range([600, 0]);
  expect(priceTicks(y, 0.01)).toEqual(priceTicks(y));
  expect(priceStep(187.3, 189.1, 600, 0.01)).toBe(priceStep(187.3, 189.1, 600));
  expect(priceStep(4999.7, 5001.1, 600, null)).toBe(0.1);
  expect(priceTicks(scaleLinear().domain([4999.7, 5001.1]).range([600, 0]), null)).toContain(5000.4);
});

test("RSI's pane reads 30 to 80 every 10 with 50 bold, at 198 px", () => {
  const ticks = priceTicks(scaleLinear().domain([25, 85]).range([198, 0]));
  expect(ticks).toEqual([30, 40, 50, 60, 70, 80]);
  expect([...boldTicks(ticks, 10)]).toEqual([50]);
});

test("tags stack past the last tag and each other on their own side, a tie on its own, inside the pane", () => {
  const free = [0, 1000] as const;
  expect(stackTags([{ at: 130, tie: 1 }], 100, false, ...free)).toEqual([130]);
  expect(stackTags([{ at: 104, tie: -1 }], 100, false, ...free)).toEqual([117]);
  expect(stackTags([{ at: 96, tie: 1 }], 100, false, ...free)).toEqual([83]);
  expect(stackTags([{ at: 110, tie: 1 }], 100, true, ...free)).toEqual([130.5]);
  expect(stackTags([{ at: 110, tie: 1 }], null, false, ...free)).toEqual([110]);
  // The close at the window's high: High above the last.
  expect(stackTags([{ at: 100, tie: -1 }], 100, false, ...free)).toEqual([83]);
  expect(stackTags([{ at: 100, tie: 1 }], 100, false, ...free)).toEqual([117]);
  // Post just under the last, High just over it, Low under Post: High / last / Post / Low, none overlapping.
  expect(stackTags([{ at: 103, tie: 1 }, { at: 97, tie: -1 }, { at: 105, tie: 1 }], 100, false, ...free)).toEqual([117, 83, 134]);
  // Held inside the pane: a High at its top edge stays whole.
  expect(stackTags([{ at: 2, tie: -1 }], null, false, 0, 500)).toEqual([8.5]);
  expect(stackTags([{ at: 499, tie: 1 }], null, false, 0, 500)).toEqual([491.5]);
  // High at the pane's top with the last just under it: no room above, so it stacks under the last, not back over it.
  expect(stackTags([{ at: 2, tie: -1 }], 12, false, 0, 500)).toEqual([29]);
});

test("the last visible bar's outlined close tags a price of its own: none where it prints as the last price's filled tag does", () => {
  const text = (price: number) => price.toFixed(2);
  const rows = [9, 10, 11].map((c, i) => ({ t: i * 60, o: c, h: c, l: c, c, v: 1 }));
  // The 10:39 close and the newest 10:40 close both 5,000.00, the newest scrolled off: one tag, the last's.
  expect(edgeClose([...rows, { ...rows[2]!, c: 11 }], 2, 11, text)).toBeNull();
  expect(edgeClose(rows, 1, 11.004, text)).toBe(10);
  expect(edgeClose(rows, 1, 10.001, text)).toBeNull();
  expect(edgeClose(rows, null, 11, text)).toBeNull();
});

test("a 16 px session tag stacked past the 17 px last tag clears it by the step's half-pixel", () => {
  const [post] = stackTags([{ at: 105, tie: 1 }], 100, false, 0, 1000);
  expect(post! - 8 - (100 + 8.5)).toBe(0.5);
});

test("a tag fill takes whichever of white and black words reads higher, at the axis tags' fills", () => {
  const lum = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)).reduce((s, c, i) => s + c * [0.2126, 0.7152, 0.0722][i]!, 0);
  const wins = (hex: string) => (1.05 / (lum(hex) + 0.05) < (lum(hex) + 0.05) / 0.05 ? "black" : "white");
  const fills = ["#ff9800", "#b48cff", "#d8b46a", "#6494f2", "#fb8c00", "#f7525f", "#26a69a", "#7e57c2", "#2962ff", "#089981", "#555555", "#fdd835"];
  for (const fill of fills) expect(`${fill} ${lightFill(fill) ? "black" : "white"}`).toBe(`${fill} ${wins(fill)}`);
  expect(lightFill("#ff9800")).toBe(true);
  expect(lightFill("#2962ff")).toBe(false);
  expect(lightFill("var(--up)")).toBe(false);
});

test("after a pan, 1D labels the empty space past the last bar on weekdays, and no label on a bar moves", () => {
  // Thu 2026-03-26 on, 145 sessions to Wed 2026-10-14, 7.1 px a bar after a pan: Nov 2 is 13 weekdays on.
  const rows = sessions(1_774_483_200, 145);
  const xOf = (i: number) => 20 + i * 7.1;
  const bars = timeTicks(rows, 0, rows.length - 1, 1271, "D", xOf);
  const panned = timeTicks(rows, 0, rows.length - 1 + 30, 1271, "D", xOf);
  expect(panned.filter((t) => t.i < rows.length)).toEqual(bars);
  const ahead = panned.filter((t) => t.i >= rows.length);
  expect(ahead).toEqual([{ i: rows.length - 1 + 13, x: xOf(rows.length - 1 + 13), label: "Nov", bold: true }]);
  // Weekly by weeks, monthly by months.
  const weeks = series(1_730_678_400, 7 * 86_400, 60);
  expect(timeTicks(weeks, 0, weeks.length - 1 + 12, 1271, "W", (i) => 20 + i * 15).filter((t) => t.i >= weeks.length)).toEqual([
    { i: 61, x: 935, label: "2026", bold: true },
    { i: 65, x: 995, label: "Feb", bold: true },
    { i: 69, x: 1055, label: "Mar", bold: true },
  ]);
  const months = Array.from({ length: 30 }, (_, i) => ({ t: Date.UTC(2024, i, 1) / 1000, o: 10, h: 11, l: 9, c: 10, v: 1 }));
  expect(timeTicks(months, 0, months.length - 1 + 7, 1271, "M", (i) => 20 + i * 30).filter((t) => t.i >= months.length).map((t) => t.label)).toEqual(["Jul", "Sep", "Nov", "2027"]);
  // A series that trades weekends (crypto) runs on by calendar days: Fri 2026-01-30 + 2 is Sun 1 Feb.
  const everyDay = series(Date.UTC(2026, 0, 1) / 1000, 86_400, 30);
  expect(timeTicks(everyDay, 0, everyDay.length - 1 + 2, 1271, "D", (i) => 20 + i * 30).at(-1)).toMatchObject({ i: 31, label: "Feb" });
});

test("1D's future takes the calendar's sessions, skipping Thanksgiving and Christmas", () => {
  // To Wed 2026-11-18; the kernel's sessions after it close Thu 26 Nov and Fri 25 Dec.
  const rows = sessions(Date.UTC(2026, 6, 1) / 1000, 200).filter((row) => row.t <= Date.UTC(2026, 10, 18) / 1000);
  const closed = [Date.UTC(2026, 10, 26) / 1000, Date.UTC(2026, 11, 25) / 1000];
  const ahead = sessions(Date.UTC(2026, 10, 19) / 1000, 40).map((row) => row.t).filter((t) => !closed.includes(t));
  const last = rows.length - 1;
  const at = (calendar: number[]) => timeTicks(rows, last - 60, last + 40, 1271, "D", (i) => 20 + (i - last + 60) * 12, "UTC", calendar).filter((t) => t.i > last).map((t) => [t.label, t.i - last]);
  // Dec 1 is the 8th session on, Fri 1 Jan (its closing unlisted here) the 30th; by weekdays the 9th and the 32nd.
  expect(at(ahead)).toEqual([["Dec", 8], ["2027", 30]]);
  expect(at([])).toEqual([["Dec", 9], ["2027", 32]]);
});

test("an intraday future runs on through its sessions' hours: the last whole session's span, weekdays it opens on (chart-polish P3)", () => {
  // Thu 2026-10-15 and Fri 10-16, 09:30-16:00 ET (13:30-20:00 UTC) every 5 minutes.
  const day = (date: number) => Array.from({ length: 79 }, (_, k) => ({ t: date + 13.5 * 3600 + k * 300, o: 10, h: 11, l: 9, c: 10, v: 1 }));
  const rows = [...day(Date.UTC(2026, 9, 15) / 1000), ...day(Date.UTC(2026, 9, 16) / 1000).slice(0, 70)];
  const slots = slotsAfter(rows, 12);
  const iso = (t: number) => new Date(t * 1000).toISOString().slice(5, 16);
  // Friday's 9 bars to its 20:00 close, then Monday's 13:30.
  expect(slots.map(iso).slice(7, 11)).toEqual(["10-16T19:55", "10-16T20:00", "10-19T13:30", "10-19T13:35"]);
  const ticks = timeTicks(rows, 100, rows.length - 1 + 120, 1000, "5m", (i) => (i - 100) * 6, "America/New_York");
  expect(ticks.filter((t) => t.i >= rows.length).map((t) => t.label)).toContain("Oct 19");
  // The bars' own labels stay as they were with no future in view: its closed nights coarsen nothing.
  const xOf = (i: number) => (i - 100) * 6;
  const w = (rows.length - 1 + 60 - 100) * 6;
  const bars = timeTicks(rows, 100, rows.length - 1, w, "5m", xOf, "America/New_York");
  const panned = timeTicks(rows, 100, rows.length - 1 + 60, w, "5m", xOf, "America/New_York");
  expect(panned.filter((t) => t.i < rows.length).map((t) => t.label)).toEqual(bars.map((t) => t.label));
  // A pair with no session gap runs on a bar apart.
  expect(slotsAfter(series(0, 300, 10), 2)).toEqual([3000, 3300]);
});

test("mid-gesture the price axis only grows: a narrower measure waits for the settle", () => {
  // The last visible bar's volume tag reads 10.46 K, then 5.11 K, as a pan moves it: 68 px, then 64.
  expect(heldAxisWidth(64, 68, true)).toBe(68);
  expect(heldAxisWidth(68, 64, true)).toBe(68);
  expect(heldAxisWidth(68, 64, false)).toBe(64);
  expect(heldAxisWidth(64, 68, false)).toBe(68);
});

test("at rest the price axis never narrows back after it grew, on the real time scale, until the camera moves (e8: React #185)", () => {
  // The plot is the pane less the axis, and `TimeScale.size` keeps the right edge and the bar's width, so bars enter or
  // leave on the left: with the narrow axis bar `wide`, whose label is wider, is in view; with the wide one it is not.
  // Windows across the history and past its first bar, some zoomed, as a pan back for older bars leaves them.
  const [pane, count] = [1000, 600];
  let [seed, tried, grew] = [7, 0, 0];
  const random = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;
  for (let k = 0; k < 400; k++) {
    const time = new TimeScale();
    time.size(pane - 64, count);
    const a = random() * 700 - 200;
    time.frame(a, a + 20 + random() * 400);
    if (random() < 0.5) time.zoom(1 + random(), random() * 900);
    const narrowLeft = time.window()[0];
    time.size(pane - 68, count);
    const wide = Math.ceil(narrowLeft);
    if (wide >= time.window()[0]) continue;
    tried++;
    const hold = new AxisHold();
    let w = 64;
    const widths: number[] = [];
    for (let n = 0; n < 12; n++) {
      time.size(pane - w, count);
      w = hold.width(w, wide >= time.window()[0] ? 68 : 64, false);
      widths.push(w);
    }
    // It settles (before the hold, the narrow and the wide took turns every render, React's update loop).
    const settled = widths.slice(2);
    expect(settled).toEqual(settled.map(() => settled[0]!));
    if (settled[0] === 68) grew++;
    // A camera that moved since may narrow again.
    hold.moved();
    expect(hold.width(68, 64, false)).toBe(64);
  }
  expect(tried).toBeGreaterThan(100);
  expect(grew).toBeGreaterThan(50);
});

test("a slow pan across a weekend keeps the intraday time axis's step: hourly at 6 px a 5m bar, whatever gap is in view", () => {
  // Thu 2026-10-15, Fri 10-16, Mon 10-19 and Tue 10-20, 09:30-16:00 ET (13:30-20:00 UTC) every 5 minutes.
  const day = (date: number) => Array.from({ length: 79 }, (_, k) => ({ t: date + 13.5 * 3600 + k * 300, o: 10, h: 11, l: 9, c: 10, v: 1 }));
  const rows = [15, 16, 19, 20].flatMap((d) => day(Date.UTC(2026, 9, d) / 1000));
  const plotW = 1170;
  const minutes = (label: string) => Number(label.slice(0, 2)) * 60 + Number(label.slice(3));
  const steps = new Set<number>();
  // The left edge from Thursday's afternoon across the weekend into Monday, a quarter bar at a time.
  for (let i0 = 60; i0 <= 200; i0 += 0.25) {
    const ticks = timeTicks(rows, i0, i0 + plotW / 6, plotW, "5m", (i) => (i - i0) * 6, "America/New_York");
    for (let n = 1; n < ticks.length; n++)
      if (!ticks[n]!.bold && !ticks[n - 1]!.bold) steps.add(minutes(ticks[n]!.label) - minutes(ticks[n - 1]!.label));
  }
  expect([...steps]).toEqual([60]);
});

test("bricks keep the wall-clock time axis: a renko box's time is not a bar's step, so its ticks are d3's over the window's span", () => {
  // 120 bricks from 2026-10-12 13:30 UTC, each 5 minutes to 7 hours after the last, on a 5m series.
  const rows: Row[] = [];
  for (let i = 0, t = 1_791_811_800; i < 120; i++, t += 300 * (1 + ((i * 37) % 84))) rows.push({ t, o: 10, h: 11, l: 9, c: 10, v: 1 });
  const plotW = 900;
  const xOf = (i: number) => (i / 119) * plotW;
  const ticks = timeTicks(rows, 0, 119, plotW, "5m", xOf, "America/New_York", [], true);
  // d3's ticks on New York's wall clock, EDT (UTC−4) through the bricks' span.
  const EDT = 4 * 3_600_000;
  const instants = scaleUtc().domain([new Date(rows[0]!.t * 1000 - EDT), new Date(rows[119]!.t * 1000 - EDT)]).ticks(Math.floor(plotW / 90));
  const opened = new Set(instants.map((at) => rows.findIndex((row) => row.t * 1000 >= at.getTime() + EDT)));
  expect(ticks.length).toBeGreaterThan(1);
  for (const tick of ticks) expect(opened.has(tick.i)).toBe(true);
});

test("an hourly axis opens each hour of a zone whose clock moves at a half hour: Adelaide and Lord Howe's spring forward", () => {
  // Sun 4 Oct '26: Adelaide's 02:00 ACST is 03:00 ACDT at 16:30 UTC, an hour on; Lord Howe's 02:00 is 02:30 at 15:30 UTC, half an hour.
  for (const [zone, from] of [["Australia/Adelaide", Date.UTC(2026, 9, 3, 15) / 1000], ["Australia/Lord_Howe", Date.UTC(2026, 9, 3, 14) / 1000]] as const) {
    const rows = series(from, 300, 61);
    const plotW = 450;
    const xOf = (i: number) => i * 7.5;
    const hour = (i: number) => stampOf(rows[i]!.t, false, zone).slice(-5, -3);
    // At 7.5 px a 5m bar the step is an hour: a tick on every bar whose hour is not the bar before's, clear of the edges.
    const opened = rows.map((_, i) => i).filter((i) => i > 0 && hour(i) !== hour(i - 1) && xOf(i) >= 20 && xOf(i) <= plotW - 20);
    const ticks = timeTicks(rows, 0, 60, plotW, "5m", xOf, zone);
    expect(ticks.map((tick) => tick.i)).toEqual(opened);
  }
});

test("past half a day a tick, an intraday axis picks its days in the display zone, not the machine's", () => {
  // Hourly bars round the clock for 30 days from 1 Jun '26 UTC: d3's day ticks at Tokyo's midnights.
  const rows = series(Date.UTC(2026, 5, 1) / 1000, 3600, 720);
  const ticks = timeTicks(rows, 0, 719, 900, "1h", evenly(rows, 900), "Asia/Tokyo");
  expect(ticks.length).toBeGreaterThan(3);
  for (const tick of ticks) expect(stampOf(rows[tick.i]!.t, false, "Asia/Tokyo").slice(-5)).toBe("00:00");
});

test("the first tick reads its date only where its day is not the day of the bar before the window: wherever the edge falls in a day, its labels stay", () => {
  const plotW = 900;
  const day = (i: number) => stampOf(intraday[i]!.t, false).slice(0, 15);
  const labels = new Map<number, Set<string>>();
  // A 600-bar window whose left edge walks across New York's midnight (bar 930), a bar at a time.
  for (let i0 = 700; i0 <= 1_100; i0++) {
    const ticks = timeTicks(intraday, i0, i0 + 600, plotW, "1m", (i) => (i - i0) * 1.5);
    expect(ticks[0]!.bold).toBe(day(ticks[0]!.i) !== day(i0 - 1));
    for (const tick of ticks.slice(1)) labels.set(tick.i, (labels.get(tick.i) ?? new Set()).add(tick.label));
  }
  // Past the first, a tick's label never changes with the edge.
  for (const seen of labels.values()) expect(seen.size).toBe(1);
});

test("where a zone's midnight does not exist, its day's tick lands on the day: Santiago's 6 Sep '26 opens at 01:00", () => {
  // Hourly bars round the clock, 2 to 11 Sep '26 UTC: a tick a day, Santiago's clock jumping 00:00 → 01:00 on the 6th.
  const rows = series(Date.UTC(2026, 8, 2) / 1000, 3600, 240);
  const zone = "America/Santiago";
  const day = (i: number) => stampOf(rows[i]!.t, false, zone).slice(0, 13);
  const ticks = timeTicks(rows, 0, 239, 900, "1h", evenly(rows, 900), zone);
  expect(ticks.length).toBeGreaterThan(5);
  // Each tick is its day's first bar.
  for (const tick of ticks) expect(day(tick.i)).not.toBe(day(tick.i - 1));
  expect(ticks.some((tick) => stampOf(rows[tick.i]!.t, false, zone) === "Sun 06 Sep '26   01:00")).toBe(true);
});

test("a label measured in a fallback while its font loads is measured again once the font has loaded", () => {
  const globals = globalThis as Record<string, unknown>;
  const was = { document: globals.document, getComputedStyle: globals.getComputedStyle };
  let loaded = false;
  const ink = { font: "", measureText: () => ({ width: loaded ? 52.9 : 50.6 }) };
  Object.assign(globals, {
    document: { fonts: { check: () => loaded }, createElement: () => ({ getContext: () => ink }) },
    getComputedStyle: () => ({ fontStyle: "normal", fontWeight: "400", fontSize: "12px", fontFamily: "Geist" }),
  });
  try {
    const tick = { className: "tk" } as Element;
    expect(textWidth(tick, "0,000.00")).toBe(50.6);
    loaded = true;
    expect(textWidth(tick, "0,000.00")).toBe(52.9);
  } finally {
    Object.assign(globals, was);
  }
});

test("a yearly series and a multiple of days, weeks, months or years take the daily axis, never the clock's, past the last bar too", () => {
  const utc = (y: number, m = 0, d = 1) => Date.UTC(y, m, d) / 1000;
  const labels = (at: number[], timeframe: string, past = 0) => timeTicks(at.map((t) => ({ t }) as Row), 0, at.length - 1 + past, 1271, timeframe, (i) => 20 + i * 80).map((tick) => tick.label);
  const years = [2021, 2022, 2023, 2024, 2025].map((y) => utc(y));
  expect(labels(years, "Y", 2)).toEqual(["2021", "2022", "2023", "2024", "2025", "2026", "2027"]);
  expect(labels(years.filter((_, i) => i % 2 === 0), "2Y", 1)).toEqual(["2021", "2023", "2025", "2027"]);
  expect(labels([0, 3, 6, 9].map((m) => utc(2025, m)), "3M", 2)).toEqual(["2025", "Apr", "Jul", "Oct", "2026", "Apr"]);
  // Monday 5 January 2026 on, every second session, then the weekdays after the last.
  expect(labels([5, 7, 9, 13].map((d) => utc(2026, 0, d)), "2D", 2)).toEqual(["2026", "7", "9", "13", "15", "19"]);
  for (const one of ["1m", "4h", "30s", null]) expect(isDaily(one)).toBe(false);
});
