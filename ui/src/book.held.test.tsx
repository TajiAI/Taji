// The book's grids hold a sort from a head click (ticks never reorder), and a ⋯ pick lands focus on the picked tab.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/");
// The panel's measured width decides which tabs the bar holds; a DOM measures none.
Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 600 });
globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Grid } = await import("../../plugins/book/ui/Trading");
const { default: Trading } = await import("../../plugins/book/ui/Trading");
const { setTab } = await import("../../plugins/book/ui/panel");

type Row = { sym: string; chg: number };
const cols = [
  { head: "Symbol", cell: (r: Row) => r.sym },
  { head: "Chg", cell: (r: Row) => r.chg, by: (r: Row) => r.chg, n: true },
];
const book = (rows: Row[], sort: { head: string; down: boolean } | null, hold = "positions") => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const stepped: ({ head: string; down: boolean } | null)[] = [];
  const draw = (next: Row[], by = sort, tab = hold) =>
    act(() => root.render(<Grid cols={cols} rows={next} sort={by} onSort={(s) => stepped.push(s)} hold={tab} rowKey={(r) => r.sym} />));
  draw(rows);
  const order = () => [...host.querySelectorAll("tbody tr")].map((tr) => tr.firstElementChild!.textContent);
  const head = () => host.querySelector<HTMLButtonElement>("th button.tp-sort")!;
  return { draw, order, head, stepped, host };
};
const A = { sym: "A", chg: 3 };
const B = { sym: "B", chg: 2 };
const C = { sym: "C", chg: 1 };
const down = { head: "Chg", down: true };

test("ticks that would re-rank positions change no place; the sorted head is stale", async () => {
  const { draw, order, head } = book([A, B, C], down);
  expect(order()).toEqual(["A", "B", "C"]);
  await draw([{ ...A, chg: 0 }, B, C]);
  expect(order()).toEqual(["A", "B", "C"]);
  expect(head().hasAttribute("data-stale")).toBe(true);
  expect(head().getAttribute("data-tip")).toBe("Held as sorted: click to re-sort");
  expect(head().closest("th")!.getAttribute("aria-sort")).toBe("descending");
});

test("a click on the stale sorted head re-sorts in the same direction; a fresh one steps the sort", async () => {
  const { draw, order, head, stepped } = book([A, B, C], down);
  await draw([{ ...A, chg: 0 }, B, C]);
  await act(() => head().click());
  expect(order()).toEqual(["B", "C", "A"]);
  expect(stepped).toEqual([]);
  expect(head().hasAttribute("data-stale")).toBe(false);
  await act(() => head().click());
  expect(stepped).toEqual([null]);
});

test("switching tab carries no hold, and a sort on another grid's column holds nothing", async () => {
  const { draw, order, head } = book([A, B, C], down);
  await draw([{ ...A, chg: 0 }, B, C]);
  expect(order()).toEqual(["A", "B", "C"]);
  await draw([{ ...A, chg: 0 }, B, C], down, "orders");
  expect(order()).toEqual(["B", "C", "A"]);
  expect(head().hasAttribute("data-stale")).toBe(false);
  await draw([A, B, C], { head: "Elsewhere", down: true }, "orders");
  expect(order()).toEqual(["A", "B", "C"]);
  await draw([C, B, A], { head: "Elsewhere", down: true }, "orders");
  expect(order()).toEqual(["C", "B", "A"]);
});

test("a ⋯ pick moves focus to the picked tab, now in the bar", async () => {
  setTab("d1/1", "positions");
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { stage: "paper" });
  client.setQueryData(["read", "link"], { vault: { state: "unlocked" }, accounts: [], venues: {} });
  const host = document.createElement("div");
  document.body.append(host);
  await act(() =>
    createRoot(host).render(
      <QueryClientProvider client={client}>
        <Trading chart={null} place="d1/1" />
      </QueryClientProvider>,
    ),
  );
  const more = host.querySelector<HTMLButtonElement>('[data-eid="trading.more"]')!;
  expect(more).not.toBeNull();
  await act(async () => more.click());
  const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((one) => one.textContent?.startsWith("Analytics"))!;
  await act(async () => item.click());
  // The pick closes the menu, whose close hands focus to the tab by then in the bar.
  await until(() => host.querySelector('[data-tab="analytics"]') !== null && document.querySelector('[role="menu"]') === null);
  const tab = host.querySelector<HTMLElement>('[data-tab="analytics"]')!;
  expect(tab.getAttribute("aria-selected")).toBe("true");
  expect(document.activeElement).toBe(tab);
});

test("a stale sorted head draws its arrow in --ink-2", async () => {
  const css = await Bun.file(new URL("../../plugins/book/ui/trading.css", import.meta.url)).text();
  expect(css).toContain(".tp-sort[data-stale] svg{color:var(--ink-2)}");
});
