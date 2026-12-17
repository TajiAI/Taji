import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Toolbar } from "@base-ui/react/toolbar";
import { loadSettings } from "@taji/plugin/test";
import { favourites, MINE, type CatalogRow } from "./Catalog";
import IndicatorMenus from "./IndicatorMenus";

// A kernel whose settings star one custom alone.
const real = globalThis.fetch;
// The settings' frame listener is the module's, so it would outlive this file and reread under the next one's fetch.
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input) === "/read/ui/settings" ? Response.json({ "taji.indicators.favorites": ["my_ma"] }) : new Response("{}", { status: 404 })) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const row = (name: string, category: string): CatalogRow => ({
  id: `${name}@1`,
  kind: "indicator",
  title: name,
  about: "",
  origin: category === MINE ? "yours" : "taji",
  schema: null,
  indicator: { name, short: name, category, defaults: {} },
});

const html = (chart: string | null) => {
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d1/catalog?kind=indicator,layer"], { rows: [row("sma", "Moving averages"), row("my_ma", MINE)] });
  client.setQueryData(["read", "desk/d1/chart/1/indicators"], []);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Toolbar.Root>
        <IndicatorMenus eid="w.1.favorites" chart={chart} symbol="SPY" timeframe="5m" onRefusal={() => {}} />
      </Toolbar.Root>
    </QueryClientProvider>,
  );
};
const trigger = (markup: string) => /<button[^>]*data-eid="w.1.favorites"[^>]*>/.exec(markup)![0];

test("the caret opens the favourites and the templates in one popover: enabled with a chart even with no star, disabled without", () => {
  expect(trigger(html("desk/d1/chart/1"))).not.toContain(' disabled=""');
  expect(trigger(html("desk/d1/chart/1"))).toContain('data-tip="Favorite indicators and indicators templates"');
  expect(trigger(html(null))).toContain(' disabled=""');
});

test("Favorite indicators lists a starred custom off the Desk's catalog, not the built-ins' alone", () => {
  const rows = [row("sma", "Moving averages"), row("my_ma", MINE)];
  expect(favourites(rows, ["my_ma"]).map((one) => one.indicator.name)).toEqual(["my_ma"]);
});
