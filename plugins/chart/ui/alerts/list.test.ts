import { onSettings } from "@taji/plugin";
import { queryClient, send, type Post } from "@taji/plugin/window";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { formOf } from "../alerts";
import { defaultMessage, type Watch, badge, unread } from "@taji/kit/chart/alerts";
import * as acts from "../acts";
import { loadSettings, withPending, heard } from "@taji/plugin/test";
import { clearLog, cloneRefusal, csvName, deleteInactive, eventsOf, listed, logCsv, logOf, markAllRead, markRead, pauseAll, PREFS, readPrefs, restartInactive, shown, sorted, SORTS, ticked, typeCount, typeOf, type Focus } from "./list";

const DESK = "01994f5c-8f00-7000-8000-00000000cafe";

function row(id: string, symbol: string, price: number, more: Partial<Watch> = {}): Watch {
  const fires = more.fires ?? [];
  return {
    id, symbol, when: "crosses", price, upper: null, trigger: "once", expires_utc: null, message: defaultMessage(symbol, "crosses", price, null),
    name: null, notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, state: "active", added_utc: 0, spot: null, source: "alpaca", refused: null, ...more, fires, fired: fires.at(-1) ?? null,
  };
}

const fire = (at_utc: number, read = false) => ({ at_utc, price: 1, read });
const ROWS = [
  row("a", "MSFT", 400, { added_utc: 30, name: "breakout", fires: [fire(500)] }),
  row("b", "AAPL", 190, { added_utc: 10, state: "paused", message: "zeta" }),
  row("c", "AAPL", 180, { added_utc: 20, state: "triggered", fires: [fire(100, true), fire(900)] }),
  row("d", "NVDA", 120, { added_utc: 40, state: "expired", name: "Alpha", expires_utc: 5 }),
];
const ids = (rows: Watch[]) => rows.map((one) => one.id).join("");
const NONE: Focus = { symbol: null, interval: null };
const on = (symbol: string | null, interval: string | null = null): Focus => ({ symbol, interval });

test("each of the ten sorts orders the alerts", () => {
  const want: Record<string, string> = {
    "symbol-asc": "bcad", // AAPL's two oldest first
    "symbol-desc": "dabc",
    "name-asc": "bcda", // unnamed sort as empty, oldest first
    "name-desc": "adbc",
    "message-asc": "cadb",
    "message-desc": "bdac",
    "created-asc": "bcad",
    "created-desc": "dacb",
    "fired-asc": "acbd", // never fired last either way
    "fired-desc": "cabd",
  };
  expect(SORTS.map(([id]) => id)).toEqual(Object.keys(want) as typeof SORTS[number][0][]);
  for (const [sort] of SORTS) expect(`${sort} ${ids(sorted(ROWS, sort))}`).toBe(`${sort} ${want[sort]}`);
});

test("Show alerts, Current symbol and the search filter the list", () => {
  expect(ids(shown(ROWS, { ...PREFS, show: "active" }, NONE, ""))).toBe("a");
  expect(ids(shown(ROWS, { ...PREFS, show: "inactive" }, NONE, ""))).toBe("bcd");
  expect(ids(shown(ROWS, { ...PREFS, symbol: true }, on("AAPL"), ""))).toBe("bc");
  expect(ids(shown(ROWS, PREFS, NONE, " alp"))).toBe("d");
  expect(ids(shown(ROWS, PREFS, NONE, "aapl crossing 180"))).toBe("c");
  expect(ids(shown(ROWS, { ...PREFS, show: "inactive", symbol: true }, on("AAPL"), "zeta"))).toBe("b");
});

test("the alert an import page's ref asked for is listed, in its sort place, even where a filter hides it", () => {
  const active = { ...PREFS, show: "active" as const, sort: "created-asc" as const };
  expect(ids(listed(ROWS, active, NONE, "", null))).toBe("a");
  expect(ids(listed(ROWS, active, NONE, "", "b"))).toBe("ba");
  expect(ids(listed(ROWS, active, NONE, "", "a"))).toBe("a");
  expect(ids(listed(ROWS, active, NONE, "", "gone"))).toBe("a");
});

/** What a post puts on the wire: its patches are the window's alone. */
const wire = ({ path, body }: Post) => ({ path, body });

test("the bulk acts post one existing verb per alert", () => {
  expect(restartInactive(DESK, ROWS).map(wire)).toEqual([acts.editAlert(DESK, "b", formOf(ROWS[1]!)), acts.editAlert(DESK, "c", formOf(ROWS[2]!))]);
  expect(pauseAll(DESK, ROWS).map(wire)).toEqual([wire(acts.pauseAlert(DESK, "a"))]);
  expect(deleteInactive(DESK, ROWS).map(wire)).toEqual(["b", "c", "d"].map((id) => wire(acts.removeAlert(DESK, id))));
  expect(wire(markAllRead(DESK, ROWS, PREFS.log, on("AAPL")))).toEqual(acts.readAlerts(DESK));
  expect(wire(markAllRead(DESK, ROWS, { ...PREFS.log, symbol: true }, on("AAPL")))).toEqual(acts.readAlerts(DESK, ["b", "c"]));
});

test("Mark as read and Clear log show in the alerts before the kernel answers, and a refusal restores them", async () => {
  const key = `desk/${DESK}/watches`;
  const cached = () => queryClient.getQueryData(["read", key]) as Watch[];
  const unreadOf = (id: string) => cached().find((one) => one.id === id)!.fires.filter((one) => !one.read).length;
  const cases: [() => Post, () => void, () => void][] = [
    [() => markRead(DESK), () => expect(unread(cached())).toBe(0), () => expect(unread(cached())).toBe(2)],
    [() => markRead(DESK, ["a"]), () => expect([unreadOf("a"), unreadOf("c")]).toEqual([0, 1]), () => expect([unreadOf("a"), unreadOf("c")]).toEqual([1, 1])],
    [() => markRead(DESK, ["c"], 900), () => expect([unreadOf("a"), unreadOf("c")]).toEqual([1, 0]), () => expect([unreadOf("a"), unreadOf("c")]).toEqual([1, 1])],
    [() => clearLog(DESK), () => expect(cached().flatMap((one) => one.fires)).toEqual([]), () => expect(cached().flatMap((one) => one.fires)).toHaveLength(3)],
  ];
  for (const [post, shown, restored] of cases)
    await withPending(async (answer) => {
      for (const status of [200, 409]) {
        queryClient.setQueryData(["read", key], ROWS);
        const sent = send(post());
        shown();
        await answer(status);
        await sent;
        if (status === 200) shown();
        else restored();
      }
    });
  expect(wire(markRead(DESK, ["a"], 500))).toEqual(wire(acts.readAlerts(DESK, ["a"], 500)));
  expect(wire(clearLog(DESK))).toEqual(wire(acts.clearAlertLog(DESK)));
  // Unread, or already so: the list is left as it is.
  expect(markRead(DESK).patches![0]!.apply(undefined)).toBeUndefined();
  expect(clearLog(DESK).patches![0]!.apply([ROWS[1]])).toEqual([ROWS[1]]);
  const read = [ROWS[0]!].map((one) => ({ ...one, fires: one.fires.map((f) => ({ ...f, read: true })) }));
  expect(markRead(DESK).patches![0]!.apply(read)).toBe(read);
});

test("Clone copies by id, enabled on an active or paused alert, refused once its expiry has passed", () => {
  expect(acts.cloneAlerts(DESK, ["a"])).toEqual({ path: `desk/${DESK}/watches/clone`, body: { ids: ["a"] } });
  expect([ROWS.map(cloneRefusal)]).toEqual([[null, null, null, "Its expiry has passed"]]);
});

test("the log is newest first under each day, and the badge caps at 99+", () => {
  const log = logOf(ROWS, PREFS.log, NONE, "UTC");
  expect(log.map((group) => [group.day, group.events.map((one) => `${one.watch.id}${one.fire.at_utc}`)])).toEqual([["January 1", ["c900", "a500", "c100"]]]);
  const days = logOf([row("x", "SPY", 1, { fires: [fire(86_400 * 2), fire(86_400 * 3 + 5)] })], PREFS.log, NONE, "UTC");
  expect(days.map((group) => group.day)).toEqual(["January 4", "January 3"]);
  expect(logOf(ROWS, { ...PREFS.log, symbol: true }, on("MSFT"), "UTC")[0]!.events.length).toBe(1);
  expect(unread(ROWS)).toBe(2);
  expect([badge(7), badge(99), badge(100)]).toEqual(["7", "99", "99+"]);
});

// Three more alerts: RSI against a level and a 1h move (a Technicals and a Price on 1h), and a price against an EMA.
const RSI = { indicator: { name: "rsi", params: { length: 14 }, plot: "rsi" } };
const EMA = { indicator: { name: "ema", params: { period: 20 }, plot: "ema" } };
const MORE = [
  row("e", "AAPL", 70, { of: RSI, interval: "1h", fires: [fire(300)] }),
  row("f", "AAPL", 0, { when: "moving_up", price: null, value: 1, bars: 3, interval: "1h" }),
  row("g", "SPY", 0, { price: EMA, interval: "D", notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, fires: [fire(400)] }),
];
const ALL = [...ROWS, ...MORE];

test("Show alerts by type: Technicals any plot operand, the rest Price; none ticked shows every type, counted per type", () => {
  expect(ALL.map(typeOf).join(" ")).toBe("price price price price technicals price technicals");
  expect([typeCount(ALL, "price"), typeCount(ALL, "technicals")]).toEqual([5, 2]);
  expect(ids(shown(ALL, PREFS, NONE, ""))).toBe("abcdefg");
  expect(ids(shown(ALL, { ...PREFS, types: { price: false, technicals: true } }, NONE, ""))).toBe("eg");
  expect(ids(shown(ALL, { ...PREFS, types: { price: true, technicals: false } }, NONE, ""))).toBe("abcdf");
  expect(ids(shown(ALL, { ...PREFS, types: { price: true, technicals: true } }, NONE, ""))).toBe("abcdefg");
  expect([ticked(PREFS.types), ticked({ price: true, technicals: false }), ticked({ price: true, technicals: true })]).toEqual([0, 1, 2]);
  const log = logOf(ALL, { ...PREFS.log, types: { price: false, technicals: true } }, NONE, "UTC");
  expect(log.flatMap((group) => group.events.map((one) => one.watch.id))).toEqual(["g", "e"]);
});

test("Current time interval keeps the alerts on the focused chart's interval; a price alert has none", () => {
  expect(ids(shown(ALL, { ...PREFS, interval: true }, on("AAPL", "1h"), ""))).toBe("ef");
  expect(ids(shown(ALL, { ...PREFS, interval: true }, on("AAPL", "D"), ""))).toBe("g");
  expect(ids(shown(ALL, { ...PREFS, interval: true }, NONE, ""))).toBe("");
  expect(ids(shown(ALL, { ...PREFS, interval: true, symbol: true }, on("SPY", "1h"), ""))).toBe("");
  const log = logOf(ALL, { ...PREFS.log, interval: true }, on("AAPL", "1h"), "UTC");
  expect(log.flatMap((group) => group.events.map((one) => one.watch.id))).toEqual(["e"]);
  expect(wire(markAllRead(DESK, ALL, { ...PREFS.log, interval: true }, on("AAPL", "1h")))).toEqual(acts.readAlerts(DESK, ["e", "f"]));
});

test("Download log as CSV: the columns but Webhook status, a comma quoted, CRLF between lines", () => {
  const named = row("t", "SPY", 452.1, { name: "Open, then fade", fires: [{ at_utc: 1_792_174_486, price: 452.1, read: false }] });
  const quoted = row("u", "QQQ", 480.5, { message: 'QQQ "breaks" 480', fires: [{ at_utc: 1_792_174_400, price: 480.5, read: true }] });
  expect(logCsv(eventsOf([quoted, named]))).toBe(
    [
      "Alert ID,Ticker,Name,Description,Time",
      `t,SPY,"Open, then fade",SPY Crossing 452.10,2026-10-16T18:14:46Z`,
      `u,QQQ,,"QQQ ""breaks"" 480",2026-10-16T18:13:20Z`,
    ].join("\r\n"),
  );
  // A field a spreadsheet would run as a formula is led by an apostrophe, then quoted as any other.
  const formulas = ["=HYPERLINK(\"x\")", "+1", "-2,5", "@SUM(A1)", "\tTAB"].map((message, at) => row(`f${at}`, "SPY", 1, { message, fires: [fire(0)] }));
  expect(logCsv(eventsOf(formulas)).split("\r\n").slice(1).map((line) => line.split(",").slice(3).join(","))).toEqual([
    `"'=HYPERLINK(""x"")",1970-01-01T00:00:00Z`,
    "'+1,1970-01-01T00:00:00Z",
    `"'-2,5",1970-01-01T00:00:00Z`,
    "'@SUM(A1),1970-01-01T00:00:00Z",
    "'\tTAB,1970-01-01T00:00:00Z",
  ]);
  expect(csvName(new Date(Date.UTC(2026, 9, 16, 3)), "America/New_York")).toBe("Taji_Alerts_Log_2026-10-15.csv");
});

// The kernel's `taji.alerts` is any JSON (the agent may set any key): every field read back is one the panel can draw.
describe("readPrefs over the kernel's taji.alerts", () => {
  let served: Record<string, unknown> = {};
  const real = globalThis.fetch;
  // The settings' frame listener is the module's, so it would outlive this file and reread under the next one's fetch.
  let unload = () => {};
  beforeAll(async () => {
    globalThis.fetch = (async (input: RequestInfo | URL) =>
      String(input) === "/read/ui/settings" ? Response.json(served) : new Response("{}", { status: 404 })) as typeof fetch;
    unload = await loadSettings();
  });
  afterAll(() => {
    globalThis.fetch = real;
    unload();
  });
  const framed = (value: unknown) =>
    new Promise<void>((reread) => {
      const stop = onSettings(() => (stop(), reread()));
      served = { "taji.alerts": value };
      heard("changed", { path: "ui/settings" });
    });

  test("a sort, a show or a flag outside its set reads as the default", async () => {
    await framed({ sort: "price-asc", show: "paused", symbol: "yes", fields: { name: 0, logo: false }, log: { symbol: [], fields: "all" } });
    expect(readPrefs()).toEqual({ ...PREFS, fields: { ...PREFS.fields, logo: false } });
    await framed({ sort: 3, show: null });
    expect(readPrefs()).toEqual(PREFS);
  });

  test("a value that is not an object reads as the defaults", async () => {
    for (const value of ["created-asc", 7, true, [1, 2]]) {
      await framed(value);
      expect(readPrefs()).toEqual(PREFS);
    }
  });

  test("a partial value keeps what it holds over the defaults", async () => {
    await framed({ sort: "symbol-asc", log: { fields: { message: false } } });
    expect(readPrefs()).toEqual({ ...PREFS, sort: "symbol-asc", log: { ...PREFS.log, fields: { ...PREFS.log.fields, message: false } } });
  });
});
