import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom, until } from "@taji/kit/test/dom";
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
  await until(() => host.querySelector('[data-eid^="options."]') !== null);
  return { host, client, draw };
}

test("unlinked, the underlying is the last picked, whatever the chart shows", async () => {
  keep(UNDERLYING_KEY, "equity:AAPL");
  const { host } = await shown(false, { symbol: "equity:MSFT" });
  expect(under(host)).toBe("AAPL");
});

test("unlinked with none picked, the underlying is the chart's on every change, and none is kept as picked", async () => {
  keep(UNDERLYING_KEY, null);
  const { host, client } = await shown(false, { symbol: "equity:SPY" });
  expect(under(host)).toBe("SPY");
  expect(setting<string | null>(UNDERLYING_KEY, null)).toBeNull();
  await act(async () => client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:AAPL" }));
  await until(() => under(host) !== "SPY");
  expect(under(host)).toBe("AAPL");
});

test("linked, the underlying is the group chart's on every change, an option's underlying first, and nothing is kept", async () => {
  keep(UNDERLYING_KEY, "equity:AAPL");
  const { host, client, draw } = await shown(true, { symbol: "equity:MSFT" });
  expect(under(host)).toBe("MSFT");
  await act(async () => client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:NVDA" }));
  await until(() => under(host) === "NVDA");
  expect(under(host)).toBe("NVDA");
  await act(async () => client.setQueryData(["read", `${CHART}/view`], { symbol: "option:SPY261120C00600000", instrument: { underlying: "equity:SPY" } }));
  await until(() => under(host) === "SPY");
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
    await until(() => retry() !== null);
    expect(host.querySelector('[data-eid="options.mode.chain"]')).not.toBeNull();
    mock.module("./Volatility", reachable);
    await act(async () => retry()!.click());
    await until(() => host.querySelector('[data-eid="options.volatility.loaded"]') !== null);
    expect(retry()).toBeNull();
    expect(loads).toBe(2);
  } finally {
    console.error = quiet;
    keep(MODE_KEY, null);
  }
});
