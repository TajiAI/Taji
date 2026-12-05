import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import { keep, setting, type PaneProps } from "@taji/plugin";
import Options from "./Options";
import { MODE_KEY, UNDERLYING_KEY } from "./model";

registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
// A kept setting posts through `/verb`: answered here, nothing to keep it.
globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
const roots: ReturnType<typeof createRoot>[] = [];
afterEach(async () => {
  await act(async () => {
    for (const root of roots.splice(0)) root.unmount();
    keep(UNDERLYING_KEY, null);
  });
  document.body.innerHTML = "";
});

const CHART = "desk/d/chart/2";
const under = (host: HTMLElement) => host.querySelector('[data-eid="options.underlying"] .select-v')?.textContent;

const settle = () => new Promise((wake) => setTimeout(wake, 20));

async function shown(linked: boolean, view: object) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], view);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  const draw = (props: Partial<PaneProps>) =>
    act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Options {...({ chart: CHART, linked, ...props } as PaneProps)} />
        </QueryClientProvider>,
      ),
    );
  await draw({});
  // Past SymbolSearch's 150 ms pause, whose timer sets state.
  await act(async () => void (await new Promise((done) => setTimeout(done, 200))));
  return { host, client, draw };
}

test("unlinked, the underlying is the last picked, and the chart's symbol only the first open's", async () => {
  keep(UNDERLYING_KEY, "equity:AAPL");
  const { host } = await shown(false, { symbol: "equity:MSFT" });
  expect(under(host)).toBe("AAPL");
});

test("linked, the underlying is the group chart's on every change, an option's underlying first, and nothing is kept", async () => {
  keep(UNDERLYING_KEY, "equity:AAPL");
  const { host, client, draw } = await shown(true, { symbol: "equity:MSFT" });
  expect(under(host)).toBe("MSFT");
  await act(async () => (client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:NVDA" }), settle()));
  expect(under(host)).toBe("NVDA");
  await act(async () => (client.setQueryData(["read", `${CHART}/view`], { symbol: "option:SPY261120C00600000", instrument: { underlying: "equity:SPY" } }), settle()));
  expect(under(host)).toBe("SPY");
  await draw({ chart: null });
  expect(setting<string | null>(UNDERLYING_KEY, null)).toBe("equity:AAPL");
});

test("a Volatility chunk that fails to load draws a Try again in the pane, and Try again loads it afresh", async () => {
  const { mock } = await import("bun:test");
  let loads = 0;
  const reachable = () => {
    loads++;
    return { default: () => <p data-eid="options.volatility.loaded">loaded</p> };
  };
  mock.module("./Volatility", () => {
    loads++;
    throw new Error("Failed to fetch dynamically imported module");
  });
  const quiet = console.error;
  console.error = () => {};
  try {
    keep(MODE_KEY, "volatility");
    keep(UNDERLYING_KEY, "equity:AAPL");
    const { host } = await shown(false, { symbol: "equity:AAPL" });
    const retry = () => host.querySelector<HTMLElement>('[data-eid="options.retry"]');
    expect(retry()).not.toBeNull();
    expect(host.querySelector('[data-eid="options.mode.chain"]')).not.toBeNull();
    mock.module("./Volatility", reachable);
    await act(async () => (retry()!.click(), settle()));
    expect(retry()).toBeNull();
    expect(host.querySelector('[data-eid="options.volatility.loaded"]')).not.toBeNull();
    expect(loads).toBe(2);
  } finally {
    console.error = quiet;
    keep(MODE_KEY, null);
  }
});
