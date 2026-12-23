import { expect, test } from "bun:test";
import { baseline, missed, parked, posts, watched, type Watch } from "../src/alerts";

const watch = (fires: { at_utc: number; muted?: boolean }[], toast = true): Watch => ({ id: "w", symbol: "equity:AAPL", message: "AAPL crossed 190", notify: { toast }, fires });

test("an unfocused window hears each new fire once, in the alert's words", () => {
  const seen = new Map();
  baseline([watch([{ at_utc: 10 }])], seen);
  expect(posts(watch([{ at_utc: 10 }]), seen, false)).toEqual([]);
  expect(posts(watch([{ at_utc: 10 }, { at_utc: 20 }]), seen, false)).toEqual([{ title: "Alert on AAPL", body: "AAPL crossed 190" }]);
  expect(posts(watch([{ at_utc: 10 }, { at_utc: 20 }]), seen, false)).toEqual([]);
});

test("a fire the page toasts, mutes or declines is no notification, and is still spent", () => {
  const seen = new Map();
  expect(posts(watch([{ at_utc: 5 }]), seen, true)).toEqual([]);
  expect(posts(watch([{ at_utc: 5 }]), seen, false)).toEqual([]);
  expect(posts(watch([{ at_utc: 6, muted: true }]), seen, false)).toEqual([]);
  expect(posts(watch([{ at_utc: 7 }], false), seen, false)).toEqual([]);
  expect(posts(watch([{ at_utc: 8 }]), seen, false)).toHaveLength(1);
});

test("an act waiting for you is told in its row's words, and not while the window shows its card", () => {
  const title = "AAPL · BUY · LIMIT 190.00 · 10 shares · DAY on alpaca_live_0000";
  expect(parked(title, false)).toEqual([{ title: "Waiting for your approval", body: title }]);
  expect(parked(title, true)).toEqual([]);
});

test("an alert made after the baseline is told from its first fire", () => {
  expect(posts(watch([{ at_utc: 3 }]), new Map(), false)).toHaveLength(1);
});

const DESK = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
const ALERT = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5c";

test("a path names an alert by its Desk and id, and nothing else does", () => {
  expect(watched(`desk/${DESK}/watches/${ALERT}`)).toEqual([DESK, ALERT]);
  expect(watched(`desk/${DESK}/watches`)).toBeNull();
  expect(watched("ui/settings")).toBeNull();
});

test("a reopen's hello names the alerts that fired while the socket was down; a resync or a lag is every Desk's", () => {
  const paths = ["ui/settings", `desk/${DESK}/watches/${ALERT}`, `desk/${DESK}/layout`];
  expect(missed({ seq: 9, paths, reread: false })).toEqual([[DESK, ALERT]]);
  expect(missed({ seq: 9, paths: [], reread: false })).toEqual([]);
  expect(missed({ seq: 9, reread: true })).toBe("all");
  expect(missed({ seq: 9, paths, reread: true })).toBe("all");
});
