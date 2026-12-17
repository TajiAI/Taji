import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { type AccountRow, Refused } from "@taji/plugin";
import { chooseBook } from "@taji/plugin/window";
import { TODAY_TIP } from "@taji/kit/book/rows";
import Ladder from "./Ladder";

const CHART = "desk/d/chart/1";
const AAPL = { symbol: "equity:AAPL", timeframe: "1D", instrument: { class: "equity", price_format: "decimal", trades_as: { Equity: { symbol: "AAPL" } }, facts: { ticks: [{ from: "0", increment: "0.01" }], qty_step: "1", min_qty: "1" } } };

/** A read that answered once and whose reread then failed: the answer held beside the error. */
class Held {
  constructor(
    readonly data: unknown,
    readonly error: Error,
  ) {}
}

/** A layout that answered with no chart pane: the desk's focused chart is none. */
const UNCHARTED = { layout: { kind: "empty" }, chart_pane_id: null, sync: { symbol: false, interval: false, crosshair: false }, panes: [] };

/** The ladder over a kernel whose view has answered `view`, refused it (an Error), or not yet (undefined: the read pending); `layout` the desk's layout read the same way. */
function shown(view?: unknown, chart: string | null = CHART, layout?: unknown) {
  // A server render runs no effect, so an unseeded key is never fetched and stays pending; a refusal is not retried on mount.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  if (view instanceof Held) client.getQueryCache().build(client, { queryKey: ["read", `${CHART}/view`] }).setState({ status: "error", data: view.data, dataUpdatedAt: 1, error: view.error, errorUpdatedAt: 2 });
  else if (view instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", `${CHART}/view`] }).setState({ status: "error", error: view, errorUpdatedAt: 1 });
  else if (view !== undefined) client.setQueryData(["read", `${CHART}/view`], view);
  if (layout instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", "desk/d/layout"] }).setState({ status: "error", error: layout, errorUpdatedAt: 1 });
  else if (layout !== undefined) client.setQueryData(["read", "desk/d/layout"], layout);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Ladder deskId="d" chart={chart} place="d/1" />
    </QueryClientProvider>,
  );
}

test("while the view is read the ladder draws its empty book, never No chart", () => {
  const markup = shown();
  expect(markup).toMatch(/<div class="dom" data-eid="ladder" data-pending="true">/);
  expect(markup).toContain('<div class="dm-rows" data-eid="ladder.rows"></div>');
  expect(markup).not.toContain("No chart");
});

test("while the desk's layout is read there is no chart yet, so the ladder draws its frame, never No chart; a refused layout says its words", () => {
  const pending = shown(undefined, null);
  expect(pending).toMatch(/<div class="dom" data-eid="ladder" data-pending="true">/);
  expect(pending).not.toContain("No chart");
  const refused = shown(undefined, null, new Refused("desk/d/layout", 500, { error: "io", reason: "layout unreadable" }));
  expect(refused).toContain("500 · io: layout unreadable");
  expect(refused).not.toContain("data-pending");
  expect(refused).not.toContain("No chart");
});

test("a refused view says the kernel's words, not a frame forever", () => {
  const markup = shown(new Refused(`${CHART}/view`, 404, { error: "no_pane", reason: "pane 1 is gone" }));
  expect(markup).toContain("404 · no_pane: pane 1 is gone");
  expect(markup).not.toContain("data-pending");
  expect(markup).not.toContain("No chart");
});

test("No chart only with no chart pane or a view that answered no symbol", () => {
  expect(shown(undefined, null, UNCHARTED)).toContain("No chart");
  const empty = shown({ ...AAPL, symbol: null });
  expect(empty).toContain("No chart");
  expect(empty).not.toContain("data-pending");
});

test("the ladder's Day P&L label carries the Today tip, reachable by keyboard", () => {
  expect(shown(AAPL)).toContain(`<dt tabindex="0" data-tip="${TODAY_TIP.replaceAll("'", "&#x27;")}">Day P&amp;L</dt>`);
});

test("an answered view draws the whole ladder: the head, its acts, the foot's zoom", () => {
  const markup = shown(AAPL);
  for (const eid of ["ladder.symbol", "ladder.position", "ladder.cancel_all", "ladder.flatten", "ladder.qty", "ladder.zoom_out", "ladder.zoom_in"]) expect(markup).toContain(`data-eid="${eid}"`);
  expect(markup).toContain("No position");
  expect(markup).toContain("Buy Mkt");
  expect(markup).not.toContain("data-pending");
  expect(markup).not.toContain("No chart");
});

test("a failed reread over a held view keeps the ladder, never its refusal", () => {
  const markup = shown(new Held(AAPL, new Refused(`${CHART}/view`, 503, { error: "busy" })));
  expect(markup).toContain("Buy Mkt");
  expect(markup).not.toContain("503");
});

const [IBKR, SCHWAB] = ["ibkr_live_999000010", "schwab_live_999000011"];
const row = (id: string, brokerage: string, alias: string, tail: string, classes: string[]) => ({ id, brokerage, alias, tail, live: true, bound: true, state: "bound", classes }) as AccountRow;

/** The ladder on AAPL over two live rows, Schwab trading `schwab` classes, the chip's pick `pick`. */
function routed(schwab: string[], pick: string | null): string {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  client.setQueryData(["read", "ui"], { stage: "live" });
  client.setQueryData(["read", "link"], { accounts: [row(IBKR, "ibkr", "IBKR live ····999000010", "999000010", ["equity"]), row(SCHWAB, "schwab", "Schwab live ····999000011", "999000011", schwab)] });
  try {
    chooseBook(pick, "live");
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/1" />
      </QueryClientProvider>,
    );
    return markup.split('data-eid="ladder.to"')[1]?.split("</div>")[0] ?? "";
  } finally {
    chooseBook(null, "live");
  }
}

test("the DOM names the account its orders go to: the chip's pick, else the row that trades the class", () => {
  const picked = routed(["equity"], SCHWAB);
  expect(picked).toContain('data-brokerage="schwab"');
  expect(picked).toContain("····999000011");
  expect(picked).toContain('<span class="acct-stage live">Live</span>');
  // Schwab picked but trading no equity: the DOM's orders go to IBKR, and it says so.
  const fallen = routed(["option"], SCHWAB);
  expect(fallen).toContain('data-brokerage="ibkr"');
  expect(fallen).toContain("····999000010");
  // Intelligent routing is the ticket's: the DOM places at one row and names it.
  const all = routed(["equity"], "all");
  expect(all).toContain('data-brokerage="ibkr"');
  expect(all).not.toContain("Intelligent routing");
});
