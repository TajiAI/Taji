import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { install, sent } from "@taji/plugin/test";
import { SESSIONS } from "./acts";
import { dividendsOf, feedOf, hasSession, holdWarm, nextSession, sessionOf, sessionRefusal, unpickedFace } from "./data";
import { setProviders } from "@taji/kit/link/forms";
setProviders([
  { id: "alpaca", name: "Alpaca" },
]);

test("an alert's unpicked Session menu names the class's served default, nothing before coverage answers", () => {
  expect(unpickedFace("equity", "24h")).toBe("24 hours");
  expect(unpickedFace("equity", "regular")).toBe("Regular trading hours");
  expect(unpickedFace("future", "extended")).toBe("Electronic trading hours");
  expect(unpickedFace("equity", undefined)).toBeUndefined();
});

test("a failed load names no feed, so a reason reads This feed, not failed", () => {
  expect(feedOf("failed")).toBeNull();
  expect(feedOf(null)).toBeNull();
  expect(feedOf("alpaca")).not.toBeNull();
});

test("ADJ is live where the provider toggles dividends, says why where it does not, keeps the pick while it or the providers load, and lets a refused pick off", () => {
  expect(dividendsOf("alpaca", true, true)).toEqual({ value: true, why: null, note: "Alpaca adjusts past prices for cash dividends", tip: "Adjust data for dividends" });
  expect(dividendsOf("alpaca", true, false).value).toBe(false);
  const refused = dividendsOf("tradestation", false, false);
  expect([refused.value, refused.why === refused.note, refused.why?.endsWith("doesn't serve dividend-adjusted bars")]).toEqual([false, true, true]);
  expect(dividendsOf(null, false, true)).toMatchObject({ value: true, why: null });
  expect(dividendsOf("alpaca", undefined, true)).toMatchObject({ value: true, why: null });
  // A pick the provider refuses stays pressed and switchable off, its ? saying why.
  const stuck = dividendsOf("failed", false, true);
  expect([stuck.value, stuck.why, stuck.note]).toEqual([true, null, "This feed doesn't serve dividend-adjusted bars"]);
  // Its tooltip says the refusal too, not the name of the switch.
  expect(stuck.tip).toBe("This feed doesn't serve dividend-adjusted bars");
  // An older day's window reads the stored bars alone: disabled, saying so.
  expect(dividendsOf("alpaca", true, false, true).why).toBe("An older day's window shows the stored bars, not adjusted for dividends");
});

test("the session pick is the kernel's word where the view has one, else regular alone with its reason", () => {
  expect(sessionOf("regular")).toEqual({ value: "regular", why: null, off: {}, items: SESSIONS });
  expect(sessionOf("extended")).toEqual({ value: "extended", why: null, off: {}, items: SESSIONS });
  expect(sessionOf("24h")).toEqual({ value: "24h", why: null, off: {}, items: SESSIONS });
  for (const none of [null, undefined]) expect(sessionOf(none, undefined, "equity", "regular")).toEqual({ value: "regular", why: "Only an intraday chart on live bars has a session to pick", off: {}, items: SESSIONS });
  // The served default stands for no pick; before coverage answers, the first item.
  expect(sessionOf(null, undefined, "equity", "24h").value).toBe("24h");
  expect(sessionOf(null).value).toBe("regular");
});

test("a session no linked source's bars serve is disabled with its reason, the pick itself never", () => {
  const set = () => {};
  const served = { ...sessionOf("regular", ["regular", "extended"]), set };
  expect(served.off).toEqual({ "24h": "No linked source serves 24H bars" });
  expect(sessionRefusal(served, "24h")).toBe("No linked source serves 24H bars");
  expect(sessionRefusal(served, "extended")).toBeUndefined();
  expect(sessionRefusal(served, "regular")).toBeUndefined();
  // A pick no source serves stays pressed; unknown coverage refuses none.
  expect(sessionOf("24h", ["regular"]).off).toEqual({ extended: "No linked source serves ETH bars" });
  expect(sessionOf("regular", undefined).off).toEqual({});
});

test("the pane's session act cycles regular, extended and 24 hours, past one it cannot pick", () => {
  const set = () => {};
  const all = (value: "regular" | "extended" | "24h") => ({ ...sessionOf(value, ["regular", "extended", "24h"]), set });
  expect([nextSession(all("regular")), nextSession(all("extended")), nextSession(all("24h"))]).toEqual(["extended", "24h", "regular"]);
  expect(nextSession({ ...sessionOf("extended", ["regular", "extended"]), set })).toBe("regular");
  expect(nextSession({ ...sessionOf("regular", ["regular", "24h"]), set })).toBe("24h");
  expect(nextSession({ ...sessionOf("regular", ["regular"]), set })).toBeNull();
  expect(nextSession({ ...sessionOf(null), set })).toBeNull();
});

test("a session pick exists on an intraday bar alone, none on D, W and M", () => {
  for (const timeframe of ["1m", "5m", "1h", "4h"]) expect(hasSession(timeframe)).toBe(true);
  for (const timeframe of ["D", "W", "M", null, undefined]) expect(hasSession(timeframe)).toBe(false);
});

test("the warm rungs ask the session on an intraday rung, regular alone on D, W and M", async () => {
  install();
  const held = new Map<string, () => void>();
  holdWarm(held, "equity:AAPL", ["15m", "D", "W", "M"], undefined, "extended", undefined);
  const streams = () => sent.filter((ask) => ask.type === "stream");
  await until(() => streams().length >= 4);
  const asks = streams();
  expect(asks.map((ask) => [ask.timeframe, ask.session])).toEqual([["15m", "extended"], ["D", "regular"], ["W", "regular"], ["M", "regular"]]);
  expect([...held.keys()]).toEqual(["equity:AAPL|15m||extended|", "equity:AAPL|D|||", "equity:AAPL|W|||", "equity:AAPL|M|||"]);
  held.forEach((stop) => stop());
  sent.length = 0;
});

test("a future's session items are regular (RTH) and extended (Electronic trading hours), narrow to wide, no 24h; a stock's stay the three", () => {
  expect(sessionOf("regular", undefined, "future").items).toEqual([
    { id: "regular", word: "RTH", name: "Regular trading hours" },
    { id: "extended", word: "ETH", name: "Electronic trading hours" },
  ]);
  expect(sessionOf("regular").items).toEqual(SESSIONS);
  expect(sessionOf("extended", ["regular", "extended", "24h"]).items).toEqual(SESSIONS);
});

test("a future with no pick reads its served default, and a pick stands; the daily reason holds for either", () => {
  expect(sessionOf(null, undefined, "future", "extended")).toMatchObject({ value: "extended", why: "Only an intraday chart on live bars has a session to pick" });
  expect(sessionOf(undefined, undefined, "future", "regular").value).toBe("regular");
  expect(sessionOf("regular", ["regular", "extended"], "future")).toMatchObject({ value: "regular", why: null, off: {} });
  expect(sessionOf("extended", ["regular", "extended"], "future")).toMatchObject({ value: "extended", why: null, off: {} });
  // A source serving one view disables the other, saying so in the future's own words.
  expect(sessionOf("extended", ["extended"], "future").off).toEqual({ regular: "No linked source serves RTH bars" });
});

test("a future's session act is a two-step toggle, extended to regular and back, never 24h", () => {
  const set = () => {};
  const both = (value: "regular" | "extended") => ({ ...sessionOf(value, ["regular", "extended"], "future"), set });
  expect([nextSession(both("extended")), nextSession(both("regular"))]).toEqual(["regular", "extended"]);
  expect(nextSession({ ...sessionOf("extended", ["extended"], "future"), set })).toBeNull();
  expect(nextSession({ ...sessionOf(null, undefined, "future", "extended"), set })).toBeNull();
});
