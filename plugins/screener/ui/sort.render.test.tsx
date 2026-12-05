import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import { QUERY, READ } from "./query";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Screener } = await import("./Screener");

const mover = (symbol: string, last: string) => ({ rank: 1, symbol, item: `equity:${symbol}`, name: null, last, change: "1", change_pct: "1", volume: null });

test("a head click says the sort with the head's whole visible name, and new figures say nothing", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10"), mover("BBB", "20")] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Screener chart={null} />
      </QueryClientProvider>,
    ),
  );
  const said = () => host.querySelector<HTMLElement>(".said-unseen")!;
  const head = (words: string) => [...host.querySelectorAll<HTMLButtonElement>(".scr-th")].find((button) => button.textContent?.startsWith(words))!;
  expect(said().textContent).toBe("");
  await act(async () => head("Symbol").click());
  expect(said().textContent).toBe("Sorted by Symbol, descending");
  await act(async () => head("Symbol").click());
  expect(said().textContent).toBe("Sorted by Symbol, ascending");
  await act(async () => head("Perf %").click());
  expect(said().textContent).toBe("Sorted by Perf % 3M, descending");
  const line = said().firstChild;
  await act(async () => client.setQueryData(["read", READ], { rows: [mover("AAA", "30"), mover("BBB", "5")] }));
  expect(said().firstChild).toBe(line);
  await act(async () => root.unmount());
  host.remove();
});

test("a wide pane's column sets are pressed buttons in a named group: a click presses its set and clears the others", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10")] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Screener chart={null} />
      </QueryClientProvider>,
    ),
  );
  expect(host.querySelector('[role="tablist"], [role="tab"]')).toBeNull();
  const group = host.querySelector('[role="group"][aria-label="Column sets"]')!;
  const buttons = () => [...group.querySelectorAll<HTMLElement>(".scr-tab")];
  const pressed = () => buttons().map((one) => one.getAttribute("aria-pressed"));
  expect(pressed()[0]).toBe("true");
  expect(pressed().slice(1).every((one) => one === "false")).toBe(true);
  await act(async () => buttons()[2]!.click());
  expect(pressed().map((one, i) => (one === "true" ? i : -1)).filter((i) => i >= 0)).toEqual([2]);
  await act(async () => buttons()[0]!.click());
  expect(pressed().map((one, i) => (one === "true" ? i : -1)).filter((i) => i >= 0)).toEqual([0]);
  await act(async () => root.unmount());
  host.remove();
});

test("a head click asks the kernel for its sort as a read word; a head the kernel serves no figure for asks the served order", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", READ], { rows: [mover("AAA", "10"), mover("BBB", "20")] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Screener chart={null} />
      </QueryClientProvider>,
    ),
  );
  const asked = () => client.getQueryCache().findAll({ queryKey: ["read"], type: "active" }).map((query) => query.queryKey[1]);
  const head = (words: string) => [...host.querySelectorAll<HTMLButtonElement>(".scr-th")].find((button) => button.textContent?.startsWith(words))!;
  expect(asked()).toEqual([READ]);
  await act(async () => head("Chg %").click());
  expect(asked()).toEqual([`get/screener?${QUERY}&sort_by=change_pct.desc`]);
  await act(async () => head("Symbol").click());
  expect(asked()).toEqual([`get/screener?${QUERY}&sort_by=symbol.desc`]);
  await act(async () => head("Perf %").click());
  expect(asked()).toEqual([READ]);
  await act(async () => root.unmount());
  host.remove();
});
