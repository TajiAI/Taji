import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Toolbar } from "@base-ui/react/toolbar";
import { loadSettings } from "@taji/plugin/test";
import Intervals, { lengthOf, SECTIONS, sectionOf, UNITS } from "./Intervals";
import { parseInterval } from "./gesture";

const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input) === "/read/ui/settings" ? Response.json({ "taji.intervals": { favourites: ["5m", "1h", "D", "1m"] } }) : new Response("{}", { status: 404 })) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

test("the head shows the last three starred intervals, shortest first, each named by its visible text first, then the long form", () => {
  const html = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <Toolbar.Root>
        <Intervals eid="w.1.interval" chart="desk/d1/chart/1" timeframe="5m" disabled={false} onRefusal={() => {}} />
      </Toolbar.Root>
    </QueryClientProvider>,
  );
  const buttons = [...html.matchAll(/<button[^>]*data-eid="w\.1\.interval\.favorite"[^>]*>(.*?)<\/button>/g)].map((one) => ({
    name: /aria-label="([^"]*)"/.exec(one[0])![1],
    text: /<span[^>]*>([^<]*)<\/span>/.exec(one[1]!)![1],
  }));
  expect(buttons).toEqual([
    { name: "1m, 1 minute", text: "1m" },
    { name: "1h, 1 hour", text: "1h" },
    { name: "D, 1 day", text: "D" },
  ]);
});

test("the menu opens on a Seconds section of TradingView's stock set, a user's own seconds sorted in", () => {
  expect(SECTIONS[0]).toEqual({ label: "Seconds", units: "s", items: ["1s", "5s", "10s", "15s", "30s", "45s"] });
  expect(lengthOf("30s")).toBe(0.5);
  expect(lengthOf("1m")).toBe(1);
  expect(sectionOf("s", SECTIONS[0]!.items, ["7s", "20s", "5m"])).toEqual(["1s", "5s", "7s", "10s", "15s", "20s", "30s", "45s"]);
});

test("the Add dialog's units include seconds, which a count names as seconds", () => {
  const seconds = UNITS.find((one) => one.word === "seconds")!;
  expect(seconds.letter).toBe("S");
  expect(parseInterval(`5${seconds.letter}`)).toBe("5s");
});
