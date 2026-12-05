import { afterAll, beforeAll, expect, test } from "bun:test";
import { loadSettings } from "../state/settings";
import { heard } from "../state/store";
import { held, previewTrading, TRADING, tradingSettings } from "./settings";

let served: Record<string, unknown> = {};
const real = globalThis.fetch;
const fake = (async (input: RequestInfo | URL) => {
  const path = String(input);
  if (path === "/read/ui/settings") return Response.json(served);
  return new Response("{}", { status: 404 });
}) as typeof fetch;
beforeAll(() => void (globalThis.fetch = fake));
// The settings' frame listener is the module's, so it would outlive this file and reread under the next one's fetch.
let unload = () => {};
afterAll(() => {
  globalThis.fetch = real;
  unload();
});
const framed = async (next: Record<string, unknown>) => {
  served = next;
  heard("changed", { path: "ui/settings" });
  await Bun.sleep(20);
};

test("one-click is on only for a saved true; a wrong-typed field falls back to its default", async () => {
  unload = await loadSettings();
  for (const one_click of ["false", "true", 1, "off", {}, null]) {
    await framed({ "taji.trading": { one_click, sound_volume: "80", sound: true } });
    expect(held().one_click).toBe(false);
    expect(held().sound_volume).toBe(TRADING.sound_volume);
    expect(held().sound).toBe(true);
  }
});

test("a framed change to taji.trading reaches the running window under a dialog's draft", async () => {
  await framed({ "taji.trading": { one_click: true } });
  expect(tradingSettings().one_click).toBe(true);
  previewTrading({ ...TRADING, rejections_only: true });
  await framed({ "taji.trading": { one_click: false } });
  expect(tradingSettings().rejections_only).toBe(true);
  previewTrading(null);
  expect(tradingSettings().one_click).toBe(false);
});
