import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Toolbar } from "@base-ui/react/toolbar";
import { loadSettings } from "@taji/plugin/test";
import Intervals from "./Intervals";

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
