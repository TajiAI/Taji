import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Refused } from "@taji/plugin";
import { fixture as kernel } from "@taji/plugin/test";
import { setProviders } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/test/text";
import Details from "./Details";
import { pick } from "./picked";

const fixture = kernel<{ rows: object[] }>("wire/desk-watchlist.json");
const PATH = "desk/d/watchlist";

/** A client whose watchlist read is `seed`: the node, a refusal, or nothing (pending). */
function client(seed?: { node: unknown } | { refused: Refused }): QueryClient {
  // A refusal as the mounted panel holds it once the read failed: a fresh mount would retry it, and so read pending.
  const held = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  if (seed && "node" in seed) held.setQueryData(["read", PATH], seed.node);
  if (seed && "refused" in seed)
    held.getQueryCache().build(held, { queryKey: ["read", PATH] }).setState({ status: "error", error: seed.refused, fetchStatus: "idle" });
  return held;
}

const render = (held: QueryClient, deskId: string | null = "d", chart: string | null = null) =>
  renderToStaticMarkup(
    <QueryClientProvider client={held}>
      <Details deskId={deskId} chart={chart} />
    </QueryClientProvider>,
  );

test("a pending list draws the details' frame: the symbol line, the price and receipt lines and Key stats, all blank", () => {
  const markup = render(client());
  expect(markup).toMatch(/^<div class="dt" data-eid="details" data-pending="">/);
  expect(markup).toContain('<div class="dt-head" data-eid="details.head"><span class="dt-sym"></span></div>');
  expect(markup).toContain('data-eid="details.now"');
  expect(markup).toContain('<div class="dt-time" data-eid="details.time"></div>');
  expect(markup).toContain(">Key stats<");
  expect(markup).not.toContain("dt-price");
  expect(markup).not.toContain("could not be read");
});

test("a refused list keeps the details' frame and says so, never a frame forever", () => {
  const markup = render(client({ refused: new Refused(PATH, 500, { error: "read_failed", reason: "the desk's watchlist could not be read" }) }));
  expect(markup).not.toContain("data-pending");
  expect(markup).toContain('data-eid="details.head"');
  expect(markup).toContain('data-eid="details.refused"');
  expect(markup).toContain("Details could not be read");
});

test("an answered list fills the frame: the first symbol, its price off its row", () => {
  const markup = render(client({ node: fixture }));
  expect(markup).not.toContain("data-pending");
  expect(markup).toContain('<span class="dt-sym">AAPL</span>');
  expect(markup).toContain("231.50");
  expect(markup).not.toContain('data-eid="details.refused"');
});

test("the details are of the row the desk's watchlist picked, a pane of its own reading it", () => {
  pick("d", null, "crypto:BTC/USD", null);
  const markup = render(client({ node: fixture }));
  pick("d", null, null, null);
  expect(markup).toContain('<span class="dt-sym">BTC/USD</span>');
});

test("a pick is the chart's it followed: another chart's details do not show it", () => {
  const one = "desk/d/chart/1";
  pick("d", one, "crypto:BTC/USD", null);
  const own = render(client({ node: fixture }), "d", one);
  const other = render(client({ node: fixture }), "d", "desk/d/chart/2");
  const none = render(client({ node: fixture }));
  pick("d", one, null, null);
  expect(own).toContain('<span class="dt-sym">BTC/USD</span>');
  expect(other).not.toContain('<span class="dt-sym">BTC/USD</span>');
  expect(none).not.toContain('<span class="dt-sym">BTC/USD</span>');
});

test("an answered list with no symbol has nothing to detail", () => {
  expect(render(client({ node: { ...fixture, rows: [] } }))).toBe('<div data-eid="details"></div>');
});

test("no desk has no list to wait on: a bare panel, never a pending frame", () => {
  expect(render(client(), null)).toBe('<div data-eid="details"></div>');
});

test("a refetch after hello keeps the filled details, in flight or refused with the list held", () => {
  for (const state of [{ fetchStatus: "fetching" as const }, { status: "error" as const, error: new Refused(PATH, 500, { error: "read_failed", reason: "gone" }), fetchStatus: "idle" as const }]) {
    const held = client({ node: fixture });
    held.getQueryCache().find({ queryKey: ["read", PATH] })!.setState(state);
    const markup = render(held);
    expect(markup).not.toContain("data-pending");
    expect(markup).not.toContain('data-eid="details.refused"');
    expect(markup).toContain('<span class="dt-sym">AAPL</span>');
  }
});

test("a refused details read over a row says so; a not_served one says nothing", () => {
  const over = (error: Refused) => {
    const held = client({ node: fixture });
    held.getQueryCache().build(held, { queryKey: ["read", `get/details?symbols=${encodeURIComponent("equity:AAPL")}`] }).setState({ status: "error", error, fetchStatus: "idle" });
    return render(held);
  };
  const refused = over(new Refused("get/details", 500, { error: "io", reason: "details unreadable" }));
  expect(refused).toContain('data-eid="details.row.refused"');
  expect(refused).toContain("Symbol details could not be read");
  expect(refused).toContain('<span class="dt-sym">AAPL</span>');
  const unserved = over(new Refused("get/details", 501, { error: "not_served", reason: "serves no details" }));
  expect(unserved).not.toContain('data-eid="details.row.refused"');
  expect(render(client({ node: fixture }))).not.toContain('data-eid="details.row.refused"');
});

test("the details follow the chart's symbol even when it is not on the watchlist", () => {
  const held = client({ node: fixture });
  held.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:NQZ26" });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={held}>
      <Details deskId="d" chart="desk/d/chart/1" />
    </QueryClientProvider>,
  );
  expect(markup).toContain('<span class="dt-sym">NQZ26</span>');
  expect(markup).not.toContain('<span class="dt-sym">AAPL</span>');
});

test("while the chart's symbol has its row but not its details, Key stats stands as the frame's empty section", () => {
  const held = client();
  held.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:NQZ26" });
  const markup = render(held, "d", "desk/d/chart/1");
  expect(markup).toContain('<span class="dt-sym">NQZ26</span>');
  expect(markup).toContain('data-eid="details.stats"');
  expect(markup).toContain(">Key stats<");
});

test("outside regular hours the headline is the session close beside the regular change, and the extended line the last beside its move under its session", () => {
  const [night] = fixture.rows as Record<string, unknown>[];
  const markup = render(client({ node: { ...fixture, rows: [{ ...night, session: "overnight" }] } }));
  const now = markup.split('data-eid="details.now"')[1]!.split('data-eid="details.time"')[0]!;
  const head = now.split('data-eid="details.ext"')[0]!;
  expect(head).toContain(">230.75<");
  expect(head).not.toContain("231.50");
  expect(head).toContain(">+2.50<");
  expect(now).toContain(">+1.10%<");
  const ext = markup.split('data-eid="details.ext"')[1]!.split("</div></div>")[0]!;
  expect(ext).toContain(">231.50<");
  expect(ext).toContain(">+0.75<");
  expect(ext).toContain(">+0.33%<");
  expect(ext).toContain("Overnight");
});

test("the details name whose their figures are once, the quote's provider first and how late it is; a stat of another's says so in its tip", () => {
  setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Data" }]);
  const [first] = fixture.rows as Record<string, unknown>[];
  const held = client({ node: { ...fixture, rows: [{ ...first, source: "one", refused: null, delayed: true, delay: { provider: "one", delay_s: 900 } }] } });
  const sources = [{ column: "name", provider: "two" }, { column: "cusip", provider: "unseen" }, { column: "market_cap", provider: "one" }, { column: "pe", provider: "two" }, { column: "float", provider: "taji" }];
  held.setQueryData(["read", `get/details?symbols=${encodeURIComponent("equity:AAPL")}`], { rows: [{ symbol: "AAPL", kind: "stock", name: "Apple Inc.", market_cap: "3000000000000", pe: "30", float: "1000000", sources }] });
  const markup = render(held);
  setProviders([]);
  const mark = markup.match(/(<\w+ [^>]*data-eid="details.source".*?)<\/div>/s)![1]!;
  expect(textOf(mark)).toBe("One Data, Two Data, and TajiD· Delayed 15m");
  expect(markup.match(/class="chip delayed"/g)).toHaveLength(1);
  const stat = (label: string) => markup.split(`>${label}</span>`)[1]!.split("</div>")[0]!;
  expect(stat("Market capitalization")).not.toContain("data-tip");
  expect(stat("Price to earnings Ratio (TTM)")).toContain('data-tip="Stated by Two Data"');
  expect(stat("Shares float")).toContain('data-tip="Worked out by Taji"');
});
