// A pane's pick reaches the reads of the one product the pane is about: in the ask, and so in the key it is held under.
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactNode } from "react";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { install, live, sent } from "./market.fake";

registerDom();
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("./store");
const { Refused } = await import("./wire");
const { PaneSource, rereadChain, rereadRanked, useChain, useChainEach, usePin, useProduct, useProductEach, useRows } = await import("./data");
const { useTicks, useTicksEach } = await import("./ticks");

beforeEach(() => {
  install();
  sent.length = 0;
});
afterEach(() => queryClient.clear());

/** Each `get` asked so far, as its path. */
const asked = () => sent.filter((one) => one.type === "get").map((one) => decodeURIComponent(`${one.product}?${one.query}`));
const held = () => queryClient.getQueryCache().getAll().map((query) => decodeURIComponent(query.queryKey.join(" ")));
const pane = (paneId: number, product: string, provider: string | null) => ({ deskId: "d", paneId, product, provider });

function Chain() {
  useChain("equity:SPY", { dte_to: 7 });
  useChainEach("equity:SPY", [{ expiry: "2026-10-16" }, { expiry: "2026-10-23", provider: "own" }]);
  useRows("news", "symbols=equity:SPY");
  return null;
}
const Panes = ({ children }: { children: ReactNode }) => <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;

test("two chain panes pinned to two providers read twice under two keys, a query's own provider kept and another product's read shared", async () => {
  await mountIn(
    <Panes>
      <PaneSource value={pane(1, "chains", "one")}>
        <Chain />
      </PaneSource>
      <PaneSource value={pane(2, "chains", "two")}>
        <Chain />
      </PaneSource>
    </Panes>,
  );
  await until(() => sent.length >= 6);
  const paths = ["one", "two"].flatMap((provider) => [`chains?symbols=equity:SPY&dte_to=7&provider=${provider}`, `chains?symbols=equity:SPY&expiry=2026-10-16&provider=${provider}`]);
  paths.push("chains?symbols=equity:SPY&expiry=2026-10-23&provider=own", "news?symbols=equity:SPY");
  expect(asked().sort()).toEqual([...paths].sort());
  expect(held().map((key) => key.slice(key.indexOf("get/") + 4)).sort()).toEqual([...paths].sort());
});

test("a pinned product read names the pin after its words, one that names a provider keeps it, and none is added on Auto or outside a pane", async () => {
  const Filings = ({ symbol }: { symbol: string }) => {
    useProduct("filings", `symbols=equity:${symbol}`);
    useProductEach([{ product: "filings", query: `symbols=equity:${symbol}&provider=own` }, { product: "details", query: `symbols=equity:${symbol}` }]);
    return null;
  };
  await mountIn(
    <Panes>
      <PaneSource value={pane(1, "filings", "one")}>
        <Filings symbol="A" />
      </PaneSource>
      <PaneSource value={pane(2, "filings", null)}>
        <Filings symbol="B" />
      </PaneSource>
      <Filings symbol="C" />
    </Panes>,
  );
  await until(() => sent.length >= 9);
  const own = ["A", "B", "C"].flatMap((symbol) => [`details?symbols=equity:${symbol}`, `filings?symbols=equity:${symbol}&provider=own`]);
  expect(asked().sort()).toEqual([...own, "filings?symbols=equity:A&provider=one", "filings?symbols=equity:B", "filings?symbols=equity:C"].sort());
});

test("in a pane any product of which takes the pin, a read worked out of other reads and a plugin's own product take none", async () => {
  const Reads = () => {
    useProductEach([
      { product: "calc", query: "calc=a%20%3D%201" },
      { product: "news", query: "symbols=equity:A" },
      { product: "my.rows", query: "" },
    ]);
    return null;
  };
  await mountIn(
    <Panes>
      <PaneSource value={pane(1, "any", "one")}>
        <Reads />
      </PaneSource>
    </Panes>,
  );
  await until(() => sent.length >= 3);
  expect(asked().map((path) => path.replace(/\?$/, "")).sort()).toEqual(["calc?calc=a = 1", "my.rows", "news?symbols=equity:A&provider=one"]);
});

test("a route's path takes the pane's pin for the product it is off: none stays none, its own provider is kept, and Auto's path is untouched", async () => {
  const paths = [null, "options/surface?symbols=equity%3ASPY&strikes=all", "options/surface?symbols=equity%3ASPY&provider=own", "options/surface?provider=own", "options/surface"];
  const seen: Record<string, (string | null)[]> = {};
  const Route = ({ of, product }: { of: string; product: string }) => {
    seen[of] = paths.map(usePin(product));
    return null;
  };
  await mountIn(
    <>
      <PaneSource value={pane(1, "chains", "one")}>
        <Route of="pinned" product="chains" />
        <Route of="another product" product="news" />
      </PaneSource>
      <PaneSource value={pane(2, "chains", null)}>
        <Route of="auto" product="chains" />
      </PaneSource>
      <Route of="no pane" product="chains" />
    </>,
  );
  expect(seen).toEqual({ pinned: [null, `${paths[1]}&provider=one`, paths[2]!, paths[3]!, "options/surface?provider=one"], "another product": paths, auto: paths, "no pane": paths });
});

/** Every ask not yet answered, answered with nothing. */
const answer = () =>
  until(() => {
    for (const { id } of sent.splice(0)) live().frame({ type: "json", id, body: { rows: [] } });
    return queryClient.isFetching() === 0;
  });

test("a chain refresh asks the pinned reads again, and a ranking moved asks the unpinned ones alone", async () => {
  await mountIn(
    <Panes>
      <PaneSource value={pane(1, "chains", "one")}>
        <Chain />
      </PaneSource>
      <Chain />
    </Panes>,
  );
  await until(() => sent.length > 0);
  await answer();
  void rereadChain("equity:SPY");
  await until(() => sent.length >= 5);
  expect(asked().filter((path) => path.endsWith("&provider=one"))).toHaveLength(2);
  expect(asked()).toHaveLength(5);
  await answer();
  void rereadRanked("chains");
  await until(() => sent.length >= 2);
  expect(asked().sort()).toEqual(["chains?symbols=equity:SPY&dte_to=7", "chains?symbols=equity:SPY&expiry=2026-10-16"]);
});

test("a pinned read's refusal is told to its pane, an unpinned one's is not, and it is taken back with the pin", async () => {
  const told: (string | null)[] = [];
  const tell = ({ refusal }: { refusal: Error | null }) => void told.push(refusal && refusal.constructor.name);
  const Read = () => (useProduct("filings", "symbols=equity:A"), useProduct("details", "symbols=equity:A"), null);
  const { act, useState } = await import("react");
  let pin: (provider: string | null) => void = () => {};
  const Pane = () => {
    const [provider, set] = useState<string | null>("one");
    pin = set;
    return (
      <PaneSource value={{ ...pane(1, "filings", provider), tell }}>
        <Read />
      </PaneSource>
    );
  };
  await mountIn(
    <Panes>
      <Pane />
    </Panes>,
  );
  const refuse = () => {
    for (const { id } of sent.splice(0)) live().frame({ type: "error", id, status: 422, error: { error: "not_linked", reason: "one is not linked" } });
    return queryClient.isFetching() === 0;
  };
  await until(() => sent.length >= 2);
  await until(refuse);
  expect(told).toEqual(["Refused"]);
  await act(async () => pin(null));
  await until(() => sent.length >= 1);
  await until(refuse);
  expect(told).toEqual(["Refused", null]);
});

const streams = () => sent.filter((one) => one.type === "stream").map((one) => [one.product, one.ticks ?? one.expiry ?? null, one.provider ?? null]);

test("two panes of one item pinned to two providers stream twice, words that name a provider keep it, and another product's stream is shared with no provider", async () => {
  const Book = () => {
    useTicksEach("depth", "equity:SPY", [{ ticks: 1 }, { ticks: 5, provider: "own" }]);
    useTicks("trades", "equity:SPY");
    return null;
  };
  await mountIn(
    <Panes>
      <PaneSource value={pane(1, "depth", "one")}>
        <Book />
      </PaneSource>
      <PaneSource value={pane(2, "depth", "two")}>
        <Book />
      </PaneSource>
      <PaneSource value={pane(3, "depth", null)}>
        <Book />
      </PaneSource>
    </Panes>,
  );
  await until(() => streams().length >= 5);
  expect(streams()).toEqual([["depth", 1, "one"], ["depth", 5, "own"], ["trades", null, null], ["depth", 1, "two"], ["depth", 1, null]]);
});

test("a pinned stream's refusal is told to its pane and taken back with the pin; a chain's is not, since its read tells its own", async () => {
  const told: unknown[] = [];
  const tell = ({ refusal }: { refusal: Error | null }) => void told.push(refusal && (refusal as InstanceType<typeof Refused>).body);
  const { act, useState } = await import("react");
  let pin: (provider: string | null) => void = () => {};
  const Read = () => (useTicks("depth", "equity:TOLD"), null);
  const Live = () => (useTicks("chains", "equity:TOLD", { expiry: "2026-10-16" }), null);
  const Pane = () => {
    const [provider, set] = useState<string | null>("one");
    pin = set;
    return (
      <>
        <PaneSource value={{ ...pane(1, "depth", provider), tell }}>
          <Read />
        </PaneSource>
        <PaneSource value={{ ...pane(2, "chains", "one"), tell }}>
          <Live />
        </PaneSource>
      </>
    );
  };
  await mountIn(
    <Panes>
      <Pane />
    </Panes>,
  );
  await until(() => streams().length >= 2);
  expect(streams()).toEqual([["depth", null, "one"], ["chains", "2026-10-16", "one"]]);
  const refuse = (product: string) => live().frame({ type: "error", id: sent.findLast((one) => one.type === "stream" && one.product === product)!.id, status: 501, error: { error: "not_served", reason: `one: serves no ${product}` } });
  await act(async () => (refuse("chains"), refuse("depth")));
  await until(() => told.length > 0);
  expect(told).toEqual([{ error: "not_served", reason: "one: serves no depth" }]);
  await act(async () => pin(null));
  await until(() => streams().length >= 3);
  expect(told.slice(1)).toEqual([null]);
});
