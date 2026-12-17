import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Grid } = await import("./Trading");

type Row = { name: string; qty: number };
const cols = [
  { head: "Name", cell: (row: Row) => row.name, by: (row: Row) => row.name },
  { head: "Qty", cell: (row: Row) => row.qty, by: (row: Row) => row.qty, n: true },
];

function Panel({ rows }: { rows: Row[] }) {
  const [sort, setSort] = useState<{ head: string; down: boolean } | null>(null);
  return <Grid cols={cols} rows={rows} sort={sort} onSort={setSort} hold="positions" rowKey={(row) => row.name} />;
}

const host = document.body.appendChild(document.createElement("div"));
const root = createRoot(host);
const render = (rows: Row[]) => act(async () => root.render(<Panel rows={rows} />));
const head = (name: string) => [...host.querySelectorAll<HTMLButtonElement>(".tp-sort")].find((button) => button.textContent === name)!;
const said = () => host.querySelector<HTMLElement>(".said-unseen")!;
const click = (name: string) => act(async () => head(name).click());

test("a head click says the sort through the grid's own region, the cycle's end says it is cleared, and new figures say nothing", async () => {
  await render([{ name: "AAA", qty: 3 }, { name: "BBB", qty: 1 }]);
  expect(said().textContent).toBe("");
  await click("Qty");
  expect(said().textContent).toBe("Sorted by Qty, ascending");
  const line = said().firstChild;
  await render([{ name: "AAA", qty: 0 }, { name: "BBB", qty: 5 }]);
  expect(said().firstChild).toBe(line);
  expect(host.querySelector(".tp-sort[data-stale]")).not.toBeNull();
  await click("Qty");
  expect(said().textContent).toBe("Sorted by Qty, ascending");
  expect(said().firstChild).not.toBe(line);
  await click("Qty");
  expect(said().textContent).toBe("Sorted by Qty, descending");
  await click("Qty");
  expect(said().textContent).toBe("Unsorted");
});

test("a sort line is not carried to another tab and back: the grid is one per tab", async () => {
  const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
  const { install } = await import("@taji/plugin/test");
  const { setTab } = await import("./panel");
  const { default: Trading } = await import("./Trading");
  install();
  globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
  setTab("d1/1", "positions");
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link"], { vault: { state: "unlocked" }, accounts: [], venues: {} });
  const panel = document.body.appendChild(document.createElement("div"));
  const book = createRoot(panel);
  await act(async () => book.render(<QueryClientProvider client={client}><Trading chart={null} place="d1/1" /></QueryClientProvider>));
  const line = () => panel.querySelector<HTMLElement>(".said-unseen")?.textContent ?? "";
  await act(async () => panel.querySelector<HTMLButtonElement>(".tp-sort")!.click());
  expect(line()).toMatch(/^Sorted by /);
  await act(async () => setTab("d1/1", "balance"));
  await act(async () => setTab("d1/1", "positions"));
  expect(line()).toBe("");
  await act(async () => book.unmount());
});
