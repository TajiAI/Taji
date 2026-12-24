import { expect, test } from "bun:test";
import type { components } from "@taji/wire";
import type { Item, PlanEntry, Tool } from "../transcript";
import { atOf, IDLE, panesOf, postedIn, rowOf, turnOf, waitingOf, wroteOf } from "./turn";

type Approval = components["schemas"]["Approval"];

const user = (text: string, steer?: true, images?: string[]): Item => ({ kind: "user", text, ...(steer && { steer }), ...(images && { images }) });
const plan = (...statuses: PlanEntry["status"][]): Item => ({ kind: "plan", entries: statuses.map((status, n) => ({ content: `step ${n}`, status, priority: "medium" })) });
const call = (route: string, body?: object, answer?: object): Tool => ({
  kind: "tool",
  id: route,
  title: "call",
  status: "completed",
  rawInput: { route, ...(body && { body }) },
  ...(answer && { content: [{ type: "content", content: { type: "text", text: JSON.stringify(answer) } }] }),
});

test("a turn is the last question that was not a steer and the items after it", () => {
  const said: Item = { kind: "message", text: "Done." };
  expect(turnOf({ items: [user("A"), said, user("B"), plan("pending"), user("faster", true), said], busy: true })).toEqual({
    ask: "B",
    images: [],
    items: [plan("pending"), user("faster", true), said],
  });
  expect(turnOf({ items: [said, plan("pending")], busy: false })).toEqual({ ask: null, images: [], items: [said, plan("pending")] });
});

test("a turn carries its question's images, not a steer's nor an earlier question's", () => {
  const shots = ["data:image/png;base64,AA", "data:image/png;base64,BB"];
  expect(turnOf({ items: [user("A", undefined, ["data:image/png;base64,ZZ"]), user("B", undefined, shots), user("x", true, ["data:image/png;base64,CC"])], busy: true }).images).toEqual(shots);
  expect(IDLE).toMatchObject({ sourced: false, images: [] });
});

test("the status row is the turn's last plan's first in-progress entry, else its last completed, else its first; else the hand's last words", () => {
  expect(rowOf([plan("completed", "in_progress", "in_progress")], "x")).toEqual({ text: "step 1", running: true });
  expect(rowOf([plan("completed", "completed", "pending")], "x")).toEqual({ text: "step 1", running: false });
  expect(rowOf([plan("pending", "pending")], "x")).toEqual({ text: "step 0", running: true });
  expect(rowOf([plan("in_progress"), { kind: "message", text: "…" }, plan("completed", "completed")], null)).toEqual({ text: "step 1", running: false });
  expect(rowOf([plan()], "Reading AAPL bars")).toEqual({ text: "Reading AAPL bars", running: true });
  expect(rowOf([{ kind: "message", text: "…" }], "Reading AAPL bars")).toEqual({ text: "Reading AAPL bars", running: true });
  expect(rowOf([], null)).toBeNull();
});

test("the lit panes are every call's named panes the shown layout holds, first named first, once each", () => {
  const items: Item[] = [
    call("read/desk/d/chart/3/indicators"),
    { kind: "message", text: "…" },
    call("verb/desk/d/layout/add_pane", { kind: "chain" }, { pane_ids: [9, 1] }),
    call("verb/desk/d/layout/set_kind", { pane_id: 3, kind: "chain" }),
    call("read/desk/e/chart/2/indicators"),
  ];
  expect(panesOf(items, "claude", "d", [1, 2, 3])).toEqual([3, 1]);
  expect(panesOf(items, "claude", "d", [])).toEqual([]);
});

test("the panes a turn wrote are those its posts added or changed, once each: not one it read, focused or was refused", () => {
  const items: Item[] = [
    call("read/desk/d/chart/3/indicators"),
    call("verb/desk/d/layout/add_pane", { kind: "taji.view" }, { pane_ids: [9] }),
    call("verb/desk/d/layout/set_props", { pane_id: 9, edits: [] }, { pane_ids: [] }),
    call("verb/desk/d/chart/add_indicator", { name: "vwap" }),
    call("verb/desk/d/layout/focus_pane", { pane_id: 5 }),
    { ...call("verb/desk/d/layout/set_kind", { pane_id: 6, kind: "chain" }), status: "failed" },
    call("verb/desk/e/layout/set_kind", { pane_id: 7, kind: "chain" }),
  ];
  expect(wroteOf(items, "claude", "d", 4)).toEqual([9, 4]);
  expect(wroteOf(items, "claude", "d")).toEqual([9]);
});

test("a chart route naming no pane lights the desk's one chart, and only that route", () => {
  expect(panesOf([call("read/desk/d1/chart/indicators")], "claude", "d1", [4], 4)).toEqual([4]);
  expect(panesOf([call("read/desk/d1/chart/indicators")], "claude", "d1", [4], null)).toEqual([]);
  expect(panesOf([call("read/desk/d1/chart/3/indicators")], "claude", "d1", [3, 4], 4)).toEqual([3]);
  expect(panesOf([call("verb/desk/d1/chart/study", { pane_id: 3 })], "claude", "d1", [3, 4], 4)).toEqual([3]);
  expect(panesOf([call("read/desk/d1/charts")], "claude", "d1", [4], 4)).toEqual([]);
});

test("a turn has answered once a call posts ui/takeaway, and no other verb counts", () => {
  expect(postedIn([call("verb/ui/takeaway", { facts: [] })], "claude", "ui/takeaway")).toBe(true);
  expect(postedIn([call("verb/ui/focus"), call("read/ui/takeaway"), { kind: "message", text: "…" }], "claude", "ui/takeaway")).toBe(false);
});

test("a turn has sourced once a call posts ui/sources, and no read or other post counts", () => {
  expect(postedIn([call("verb/ui/sources", { desk: "d", items: [] })], "claude", "ui/sources")).toBe(true);
  expect(postedIn([call("read/ui/sources"), call("verb/ui/takeaway", { facts: [] })], "claude", "ui/sources")).toBe(false);
});

test("a running turn's hand says what it waits on: an approval its chat parked, else its why", () => {
  const approval = (session: string, state: Approval["state"] = "pending"): Approval => ({
    id: "a1",
    account: "acct",
    act: "Sell 1 NQ",
    editable: false,
    missed: "",
    agent: { session, agent: "claude", name: "Claude Code" },
    client: null,
    pane: null,
    item: null,
    body: {},
    by: null,
    expires_at: 0,
    origin: [],
    parked_at: 0,
    preview: null,
    result: null,
    route: "positions/NQ/close",
    stakes: { verb: "Close position", sentence: "Sell 1 NQ at market", side: "paper", standing: false, notional: null, buying_power_pct: null, stops: [], risk: null, fee: null, rationale: null, details: [] },
    state,
    summary: "Sell 1 NQ on acct",
    why: "an order",
  });
  const asking = (why: string | null) => ({ session: "s1", state: "asking" as const, why });
  expect(waitingOf(asking("commit"), [approval("s1")])).toBe("Waiting for your approval · Sell 1 NQ");
  expect(waitingOf(asking("commit"), [approval("s1", "declined"), approval("s2")])).toBe("Waiting for you · commit");
  expect(waitingOf(asking(null), undefined)).toBe("Waiting for you");
  expect(waitingOf({ session: "s1", state: "needs_you", why: "Log in to Schwab" }, [approval("s1")])).toBe("Log in to Schwab");
  expect(waitingOf({ session: "s1", state: "needs_you", why: null }, [])).toBe("Waiting for you");
  expect(waitingOf({ session: "s1", state: "working", why: "x" }, [approval("s1")])).toBeNull();
  expect(waitingOf(undefined, [approval("s1")])).toBeNull();
});

test("the turn's current pane is the last tool item naming a held pane, its last such pane, and whether that item wrote", () => {
  const read = call("read/desk/d/chart/7/indicators");
  const wrote = call("verb/desk/d/layout/add_pane", { kind: "chain" }, { pane_ids: [3] });
  expect(atOf([read], "claude", "d", [3, 7])).toEqual({ pane: 7, wrote: false, call: 0 });
  expect(atOf([read, wrote], "claude", "d", [3, 7])).toEqual({ pane: 3, wrote: true, call: 1 });
  expect(atOf([read, wrote, call("read/desk/d/chart/9/indicators")], "claude", "d", [3, 7])).toEqual({ pane: 3, wrote: true, call: 1 });
  expect(atOf([call("verb/desk/d/layout/add_pane", {}, { pane_ids: [3, 7, 9] })], "claude", "d", [3, 7])).toEqual({ pane: 7, wrote: true, call: 0 });
  expect(atOf([call("read/desk/d/chart/4/indicators")], "claude", "d", [3, 7])).toBeNull();
  expect(atOf([], "claude", "d", [3, 7])).toBeNull();
  expect(IDLE.at).toBeNull();
});
