// A pane's pick reaches the reads of the one product the pane is about: in the ask, and so in the key it is held under.
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactNode } from "react";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";
import { install, live, sent } from "./market.fake";

registerDom();
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("./store");
const { PaneSource, rereadChain, rereadRanked, useChain, useChainEach, useProduct, useProductEach, useRows } = await import("./data");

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
