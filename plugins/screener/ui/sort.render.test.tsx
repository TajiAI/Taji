import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import { QUERY, readOf } from "./query";

const READ = readOf(`${QUERY}&sort_by=change_pct.desc`);

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { keepPane } = await import("@taji/plugin");
const { default: Screener } = await import("./Screener");

const mover = (symbol: string, last: string) => ({ rank: 1, symbol, item: `equity:${symbol}`, name: null, last, change: "1", change_pct: "1", volume: null });

test("a head click says the sort with the head's name, and new figures say nothing", async () => {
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
  await act(async () => head("Vol").click());
  expect(said().textContent).toBe("Sorted by Vol, descending");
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

test("a head click asks the kernel for its sort as a read word", async () => {
  install();
  keepPane("taji.screener", "", null);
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
  expect(asked()).toEqual([`get/screener?${QUERY}&sort_by=change_pct.asc`]);
  await act(async () => head("Symbol").click());
  expect(asked()).toEqual([`get/screener?${QUERY}&sort_by=symbol.desc`]);
  await act(async () => root.unmount());
  host.remove();
});

test("a new screen's columns are figures the read serves, its arrow on the column the kernel sorts by; a kept sort the read does not serve goes back to it, and such a head sorts nothing", async () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const sorted = `get/screener?${QUERY}&sort_by=change_pct.desc`;
  client.setQueryData(["read", sorted], { rows: [{ ...mover("AAA", "10"), volume: "900" }] });
  const drawn = async (kept: unknown) => {
    keepPane("taji.screener", "d1/7", kept);
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    await act(async () => root.render(<QueryClientProvider client={client}><Screener chart={null} place="d1/7" /></QueryClientProvider>));
    const heads = [...host.querySelectorAll("th")];
    const one = {
      heads: heads.map((th) => th.textContent),
      held: heads.filter((th) => th.querySelector("button")!.disabled).length,
      arrows: heads.filter((th) => th.querySelector("svg") && th.hasAttribute("aria-sort")).map((th) => th.textContent),
      cells: [...host.querySelectorAll("tbody td")].map((td) => td.textContent),
      asked: client.getQueryCache().findAll({ queryKey: ["read"], type: "active" }).map((query) => query.queryKey[1]),
    };
    await act(async () => root.unmount());
    host.remove();
    return one;
  };
  const fresh = await drawn(null);
  expect(fresh).toMatchObject({ heads: ["Symbol1", "Price", "Chg %", "Vol"], held: 0, arrows: ["Chg %"], asked: [sorted] });
  expect(fresh.cells).not.toContain("—");
  const old = await drawn({ set: "Performance", sort: { field: "perf3m", dir: "desc" }, filters: [], settings: { name: false, logo: true, type: false, currency: true } });
  expect(old).toMatchObject({ held: 11, arrows: ["Chg %"], asked: [sorted] });
});
