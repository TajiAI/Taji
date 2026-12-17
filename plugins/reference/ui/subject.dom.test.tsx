import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom, until } from "@taji/kit/test/dom";

globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { FinancialsPane, showFinancials } = await import("./Financials");
const { FilingsPane } = await import("./filings/FilingsPage");
const { showFilings } = await import("./filings/shell");

const CHART = "desk/1/chart/1";
const props = { deskId: "1", chart: CHART, place: "1/2", paneId: 2, active: true, maximized: false, onMaximize: null, linked: false };

function seededClient(symbol: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], { symbol });
  return client;
}

afterEach(() => {
  showFinancials(null);
  showFilings(null);
  document.body.innerHTML = "";
});

test("top-bar Financials on AAPL claims the subject into pane state and clears the store, so close -> chart to NVDA -> open from dock shows NVDA", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const client = seededClient("equity:AAPL");
  const pane = () => (
    <QueryClientProvider client={client}>
      <FinancialsPane {...props} />
    </QueryClientProvider>
  );

  showFinancials("equity:AAPL");
  await act(async () => root.render(pane()));
  expect(host.querySelector('[data-eid="financials.page"]')?.getAttribute("aria-label")).toBe("AAPL financials");

  // Close the pane, move the chart to NVDA, and reopen from the dock (store is clear).
  await act(async () => root.unmount());
  client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:NVDA" });
  const reopened = createRoot(host);
  await act(async () => reopened.render(pane()));
  expect(host.querySelector('[data-eid="financials.page"]')?.getAttribute("aria-label")).toBe("NVDA financials");

  await act(async () => reopened.unmount());
});

test("in Filings clicking Funds is released both by closing-and-reopening and by changing the chart symbol", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  let root = createRoot(host);
  const client = seededClient("equity:AAPL");
  const pane = () => (
    <QueryClientProvider client={client}>
      <FilingsPane {...props} />
    </QueryClientProvider>
  );

  // Open on AAPL, then navigate to Funds via showFilings.
  await act(async () => root.render(pane()));
  expect(host.querySelector('[data-eid="filings.page"]')?.getAttribute("aria-label")).toBe("AAPL filings");

  await act(async () => {
    showFilings({ page: "funds" });
  });
  expect(host.querySelector('[data-eid="funds.page"]')).not.toBeNull();

  // Path 1: close and reopen from dock -> falls back to the chart's AAPL, not Funds.
  await act(async () => root.unmount());
  root = createRoot(host);
  await act(async () => root.render(pane()));
  expect(host.querySelector('[data-eid="filings.page"]')?.getAttribute("aria-label")).toBe("AAPL filings");

  // Path 2: navigate to Funds while open, then change chart symbol -> resets to the new chart symbol.
  await act(async () => {
    showFilings({ page: "funds" });
  });
  expect(host.querySelector('[data-eid="funds.page"]')).not.toBeNull();

  await act(async () => client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:NVDA" }));
  // The query's observers hear the write on a timer set before this one; the act's exit then renders what it changed, effects included.
  await until(() => true);
  expect(host.querySelector('[data-eid="filings.page"]')?.getAttribute("aria-label")).toBe("NVDA filings");

  await act(async () => root.unmount());
});
