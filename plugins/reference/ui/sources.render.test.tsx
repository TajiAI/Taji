import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { surfacePath, type SurfaceAnswer } from "@taji/kit/options/surface";
import { providersOf } from "@taji/kit/filings/rows";
import { setProviders } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/test/text";
import Financials from "./Financials";
import { FinTable } from "./parts";
import { InsidersPage } from "./filings/Insiders";
import NewsCard from "./news/NewsCard";
import NewsPage from "./news/NewsPage";
import Options from "./Options";
import { latestNews } from "@taji/kit/news/rows";

beforeAll(() => setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Data" }]));
afterAll(() => setProviders([]));

const ITEM = "equity:AAPL";
const ASKED = `symbols=${encodeURIComponent(ITEM)}`;

function shown(page: ReactNode, answers: Record<string, unknown>) {
  const client = new QueryClient();
  for (const [path, answer] of Object.entries(answers)) client.setQueryData(["read", path], answer);
  return renderToStaticMarkup(<QueryClientProvider client={client}>{page}</QueryClientProvider>);
}
/** The words of the element marked `eid`, null where none is drawn; a mark ends its line. */
const words = (html: string, eid: string) => {
  const inside = html.match(new RegExp(`(<\\w+ [^>]*data-eid="${eid.replaceAll(".", "\\.")}".*?)</div>`, "s"))?.[1];
  return inside === undefined ? null : textOf(inside);
};

const surface = (more: Partial<SurfaceAnswer>): SurfaceAnswer => ({
  underlying: "AAPL", provider: "one", feed: null, spot: "100", atm: [], volume: [],
  smiles: [{ expiry: "2026-10-16", root: "AAPL", dte: 30, points: [["95", "0.2"], ["100", "0.21"]] }],
  tenors: [{ tenor: "1M", days: 30, iv: "0.2", from: ["2026-10-16"] }],
  ...more,
});

test("Details' Options says a delayed chain is late and whose it is, once; a live one whose it is alone", () => {
  const options = (more: Partial<SurfaceAnswer>) => shown(<Options item={ITEM} />, { [surfacePath(ITEM)]: surface(more) });
  const late = options({ feed: "delayed" });
  expect(words(late, "details.options.source")).toBe("One DataD· Delayed");
  expect(late.match(/data-eid="details.options.source"/g)).toHaveLength(1);
  expect(words(options({ feed: "delayed", tenors: [] }), "details.options.source")).toBe("One DataD· Delayed");
  expect(words(options({}), "details.options.source")).toBe("One Data");
  expect(options({ feed: "indicative" })).toContain("details.options.indicative");
});

test("a ratio the kernel worked out says Taji did, one a provider states says From it, and the page's foot names both", () => {
  const cells = (provider: string) =>
    shown(<FinTable table={{ periods: [], last: "Current", lines: [{ name: "P/E", values: [30], unit: "ratio", providers: [provider] }] }} eid="t" label="Statistics" />, {});
  expect(cells("taji")).toContain('data-tip="Worked out by Taji"');
  expect(cells("one")).toContain('data-tip="From One Data"');
  const ratio = (line: string, provider: string) => ({ symbol: "AAPL", knowable_utc: 1, kind: "ratios", period: "snapshot", line, value: "3", unit: "ratio", provider });
  const page = shown(<Financials item={ITEM} tab="Statistics" />, { [`get/fundamentals?${ASKED}&kind=ratios`]: { rows: [ratio("pe", "one"), ratio("pb", "taji")] } });
  expect(words(page, "financials.source")).toBe("One Data and Taji");
});

test("the Executives tab's foot names its own read's provider", () => {
  const page = shown(<Financials item={ITEM} tab="Executives" />, { [`get/executive_comp?${ASKED}`]: { rows: [], provider: "two", lapsed: null, lost: 0 } });
  expect(words(page, "financials.source")).toBe("Two Data");
});

test("news names its data provider once at its foot and each story's publisher on its row; the Details card names it by tip", () => {
  const at = Date.now() / 1000 - 3600;
  const row = (id: string, provider: string) => ({ id, symbols: ["AAPL"], knowable_utc: at, published_utc: at, headline: `Story ${id}`, source: "The Daily", provider });
  const answer = { [`get/news?${latestNews("AAPL", 200)}`]: { rows: [row("1", "one"), row("2", "one")], provider: "one", lapsed: null, lost: 0 } };
  const page = shown(<NewsPage symbol="AAPL" />, answer);
  expect(words(page, "news.source")).toBe("One Data");
  expect(page.match(/class="nw-provider">The Daily</g)).toHaveLength(2);
  expect(shown(<NewsCard symbol="AAPL" />, answer)).toContain('data-tip="From One Data"');
});

test("an SEC page's foot names who served it, and is not drawn before an answer", () => {
  const read = `get/insider_trades?${ASKED}&kinds=buy,sell`;
  expect(words(shown(<InsidersPage symbol="AAPL" />, { [read]: { rows: [], provider: "two", lapsed: null, lost: 0 } }), "insiders.page.source")).toBe("Two Data");
  expect(shown(<InsidersPage symbol="AAPL" />, {})).not.toContain("ref-foot");
});

test("an answer's providers are its rows' own, else the answer's word, else each of its items'", () => {
  expect(providersOf({ rows: [{ provider: "one" }, { provider: "two" }, { provider: "one" }], provider: "three" })).toEqual(["one", "two"]);
  expect(providersOf({ rows: [{ provider: null }], provider: "one" })).toEqual(["one"]);
  expect(providersOf({ rows: [], provider: '{"equity:AAPL":["one","two"]}' })).toEqual(["one", "two"]);
  expect(providersOf({ rows: [], provider: null })).toEqual([]);
  expect(providersOf(undefined)).toEqual([]);
});
