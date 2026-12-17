import { afterEach, beforeEach, expect, test } from "bun:test";
import { SETS } from "@taji/kit/screener/fields";
import { paneSetting } from "@taji/plugin";
import plugin, { runScreen } from "./plugin";

type Call = { url: string; body: unknown };
const calls: Call[] = [];
const realFetch = globalThis.fetch;
let popupReply: { status: number; body: unknown } = { status: 200, body: { node: "desk/d1/layout", pane_ids: [7] } };

beforeEach(() => {
  calls.length = 0;
  popupReply = { status: 200, body: { node: "desk/d1/layout", pane_ids: [7] } };
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const body = init?.body ? JSON.parse(String(init.body)) : null;
    calls.push({ url, body });
    if (url.endsWith("/layout/popup")) return Response.json(popupReply.body, { status: popupReply.status });
    return Response.json({ ok: true });
  }) as typeof fetch;
});

afterEach(() => {
  globalThis.fetch = realFetch;
});

test("screener plugin declares the /screen composer.command@1 item", () => {
  expect(plugin.items).toHaveLength(1);
  const item = plugin.items![0]!;
  expect(item.slot).toBe("composer.command@1");
  expect(item.id).toBe("screener.screen");
  expect(item.label).toBe("Screen");
  if (item.slot === "composer.command@1") expect(item.hint).toBe("a column set: Overview, Performance, …");
});

test("/screen with no argument opens the screener popup without writing a set", async () => {
  await runScreen("", { deskId: "d1", chart: null });
  expect(calls).toEqual([{ url: "/verb/desk/d1/layout/popup", body: { kind: "screener" } }]);
});

test("/screen with a case-insensitive prefix opens the popup and writes that column set for its pane", async () => {
  await runScreen("  perf ", { deskId: "d1", chart: "desk/d1/chart/1" });
  expect(calls[0]).toEqual({ url: "/verb/desk/d1/layout/popup", body: { kind: "screener" } });
  expect((paneSetting<{ set?: string } | null>("taji.screener", "d1/7", null))?.set).toBe("Performance");

  calls.length = 0;
  popupReply = { status: 200, body: { node: "desk/d1/layout", pane_ids: [8] } };
  await runScreen("TECH", { deskId: "d1", chart: null });
  expect((paneSetting<{ set?: string } | null>("taji.screener", "d1/8", null))?.set).toBe("Technicals");
});

test("/screen with an unknown column set rejects with all real names and opens nothing", async () => {
  const err = await runScreen("nope", { deskId: "d1", chart: null }).then(
    () => null,
    (e: unknown) => e,
  );
  expect(err).toBeInstanceOf(Error);
  expect((err as Error).message).toBe(`No column set "nope": ${SETS.map(([name]) => name).join(", ")}`);
  expect(calls).toEqual([]);
});

test("/screen rejects when no desk is open or layout/popup is refused", async () => {
  await expect(runScreen("", { deskId: null, chart: null })).rejects.toThrow("No desk open");
  expect(calls).toEqual([]);

  popupReply = { status: 409, body: { error: "popup_open", reason: "a pane of another kind is the popup" } };
  await expect(runScreen("over", { deskId: "d1", chart: null })).rejects.toThrow("A pane of another kind is the popup");
  expect(calls).toEqual([{ url: "/verb/desk/d1/layout/popup", body: { kind: "screener" } }]);
});
