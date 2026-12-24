// `Words` over faked reads: a figure stands where the words name it, prints as a stat's does, and one with no value says so in its place.
import { afterAll, beforeEach, expect, setSystemTime, test } from "bun:test";
import { useState } from "react";
import { setProviders } from "@taji/kit/link/forms";
import { answered, mountIn, registerDom, until } from "@taji/kit/test/dom";
import type { RowsBody } from "../../index";

registerDom();
const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { dayQuotesArrow, install, live, PaneShown, queryClient, sent } = await import("../../test");
const { Card, Live } = await import("./parts");
const { Words } = await import("./Words");

/** Mon, Sep 21 2026, 1:00 PM in New York. */
const NOW = 1_790_010_000;
const real = globalThis.fetch;
beforeEach(() => {
  install();
  setSystemTime(NOW * 1000);
  setProviders([{ id: "yahoo", name: "Yahoo Finance" }]);
  sent.length = 0;
  queryClient.clear();
  queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  globalThis.fetch = (async () => Response.json({ error: "not_found" }, { status: 404 })) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
  setSystemTime();
  setProviders([]);
});

const serve = (product: string, words: Record<string, string>, rows: Record<string, unknown>[], more: Partial<RowsBody> = {}) =>
  queryClient.setQueryData(["read", `get/${product}?${new URLSearchParams(words)}`], { rows, provider: "yahoo", lapsed: null, lost: 0, ...more });
const draw = (node: React.ReactNode) =>
  mountIn(
    <QueryClientProvider client={queryClient}>
      <PaneShown value>{node}</PaneShown>
    </QueryClientProvider>,
  );
/** The stream's next quote of `symbol`. */
async function quote(symbol: string, last: string, change_pct: string) {
  const stream = () => sent.findLast((one) => one.type === "stream" && one.symbols!.includes(`equity:${symbol}`));
  await until(() => stream() !== undefined);
  const day = { symbol, last, change_pct, as_of: NOW, prev_close: null, change: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null, bid_size: null, ask_size: null };
  await act(async () => live().frame({ type: "rows", id: stream()!.id, history: false }, dayQuotesArrow([day as never])));
}
const sentence = (host: HTMLElement) => host.querySelector("p")!;
const tips = (host: HTMLElement) => [...sentence(host).querySelectorAll("[data-tip]")].map((one) => [one.textContent, one.getAttribute("data-tip")]);

const QUOTE = (column: string) => ({ product: "quotes", words: { symbols: "equity:NVDA" }, column });
const HIGH = (symbols = "equity:NVDA") => ({ product: "details", words: { symbols }, column: "high_52w" });
const LAST = { value: QUOTE("last"), format: "price" } as const;

test("a figure prints where the words name it, twice where they do so twice, waits as an ellipsis and moves without being announced", async () => {
  const host = await draw(<Words text="NVDA last traded at {last}. The day's change is {chg}; again, {last}." figures={{ last: LAST, chg: { value: QUOTE("change_pct"), format: "percent" } }} />);
  expect(sentence(host).textContent).toBe("NVDA last traded at …. The day's change is …; again, ….");
  expect(sentence(host).getAttribute("aria-busy")).toBe("true");
  await quote("NVDA", "181.25", "1.5");
  expect(sentence(host).textContent).toBe("NVDA last traded at 181.25. The day's change is +1.50%; again, 181.25.");
  expect(sentence(host).hasAttribute("aria-busy")).toBe(false);
  expect(sent.filter((one) => one.type === "stream")).toHaveLength(1);
  await quote("NVDA", "180.75", "1.2");
  expect([...host.querySelectorAll(".tick")].map((one) => one.getAttribute("data-tick"))).toEqual(["down", "down", "down"]);
  expect(host.querySelector("[aria-live],[role=status],[role=alert]")).toBeNull();
  expect(host.querySelectorAll('[data-eid="view.by"]')).toHaveLength(1);
  expect(sentence(host).querySelector("[tabindex]")).toBeNull();
});

test("braces round no figure of its own are words, and a figure the words never use is taken", async () => {
  serve("details", { symbols: "equity:NVDA" }, [{ symbol: "equity:NVDA", high_52w: "212.19", provider: "yahoo" }]);
  const host = await draw(<Words text="{high} of {nothing}, {constructor} and {" figures={{ high: { value: HIGH() }, unused: { value: HIGH() } }} />);
  expect(sentence(host).textContent).toBe("212.19 of {nothing}, {constructor} and {");
});

test("words with no figure are a paragraph with no line under it", async () => {
  const host = await draw(<Words text="Sized for a loss of 1%." />);
  expect(host.textContent).toBe("Sized for a loss of 1%.");
});

test("a figure refused, or a column served empty, says so in brackets with the kernel's reason as its tip, and the sentence stands", async () => {
  serve("quotes", { symbols: "equity:NVDA", provider: "yahoo" }, [{ symbol: "equity:NVDA", bid: null, last: "181.25", provider: "yahoo" }]);
  const from = (column: string) => ({ value: { product: "quotes", words: { symbols: "equity:NVDA", provider: "yahoo" }, column } });
  const host = await draw(<Words text="Its high is {high}, its bid {bid}, its last {last}." figures={{ high: { value: HIGH() }, bid: from("bid"), last: from("last") }} />);
  const asked = () => sent.find((one) => one.type === "get" && one.product === "details");
  await until(() => asked() !== undefined);
  await act(async () => live().frame({ type: "error", id: asked()!.id, status: 422, error: { error: "not_served", reason: "no linked provider serves details" } }));
  await answered(queryClient);
  expect(sentence(host).textContent).toBe("Its high is [no high 52w], its bid [no bid], its last 181.25.");
  expect(tips(host)).toEqual([["[no high 52w]", "No linked provider serves details"]]);
  expect(host.querySelector(".unserved")).toBeNull();
});

test("a sum's figure tells its formula, a symbol's detail has no plus, and a row's own figure reads the row", async () => {
  const calc = "size = floor(1000 / quotes[symbols=equity:NVDA].last)";
  serve("details", { symbols: "equity:NVDA", calc }, [{ symbol: "equity:NVDA", size: 5, change_52w: "0.4", provider: "yahoo" }], { fields: { size: { calc: "floor(1000 / 181.25)" } } });
  const own = (column: string) => ({ product: "details", words: { symbols: "equity:NVDA", calc }, column });
  const host = await draw(<Words text="{size} shares, {year} on the year, {gap} today" figures={{ size: { value: own("size"), format: "int" }, year: { value: own("change_52w"), format: "percent" }, gap: { value: { row: { gap: 2 }, column: "gap" }, format: "percent" } }} />);
  expect(sentence(host).textContent).toBe("5 shares, 0.40% on the year, +2.00% today");
  expect(tips(host)).toEqual([["5", "floor(1000 / 181.25)"]]);
});

test("in a card its foot says once whose the figures are, and one only last known is marked in the sentence", async () => {
  serve("details", { symbols: "equity:NVDA" }, [{ symbol: "equity:NVDA", high_52w: "212.19", provider: "yahoo" }], { lapsed: "the feed closed" });
  const host = await draw(
    <Card title="High">
      <Words text="Its high is {high}." figures={{ high: { value: HIGH() } }} />
    </Card>,
  );
  expect([...host.querySelectorAll('[data-eid="view.by"]')].map((line) => line.textContent)).toEqual(["Yahoo Finance"]);
  expect(sentence(host).querySelector('[data-eid="view.off"]')!.getAttribute("data-tip")).toBe("the feed closed");
});

test("words that change leave no figure of the old ones in the sentence, whichever word it was", async () => {
  serve("mine.avg", { symbols: "equity:NVDA", days: "50" }, [{ symbol: "equity:NVDA", avg: "150" }]);
  let ask = (_: Record<string, string>) => {};
  function Asked() {
    const [words, set] = useState<Record<string, string>>({ symbols: "equity:NVDA", days: "50" });
    ask = set;
    return <Words text={`The ${words.days}-day average is {avg}.`} figures={{ avg: { value: { product: "mine.avg", words, column: "avg" }, format: "price" } }} />;
  }
  const host = await draw(<Asked />);
  expect(sentence(host).textContent).toBe("The 50-day average is 150.00.");
  for (const words of [{ symbols: "equity:NVDA", days: "200" }, { symbols: "equity:AMD", days: "50" }]) {
    await act(async () => ask(words));
    expect(sentence(host).textContent).toBe(`The ${words.days}-day average is ….`);
    expect(sentence(host).getAttribute("aria-busy")).toBe("true");
  }
});

test("another symbol's price is no move of the last one's, in a sentence and on its own", async () => {
  const last = (symbols: string) => ({ product: "quotes", words: { symbols }, column: "last" });
  let to = (_: string) => {};
  function Asked() {
    const [symbols, set] = useState("equity:NVDA");
    to = set;
    return (
      <>
        <Words text="At {last}" figures={{ last: { value: last(symbols), format: "price" } }} />
        <Live value={last(symbols)} format="price" />
      </>
    );
  }
  const host = await draw(<><Asked /><Words text="AMD {last}" figures={{ last: { value: last("equity:AMD") } }} /></>);
  await quote("AMD", "161.80", "1");
  await quote("NVDA", "187.40", "1");
  await act(async () => to("equity:AMD"));
  expect([...host.querySelectorAll(".tick")].slice(0, 2).map((one) => [one.textContent, one.getAttribute("data-tick")])).toEqual([["161.80", null], ["161.80", null]]);
});
