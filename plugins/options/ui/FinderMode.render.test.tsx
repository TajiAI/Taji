import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import FinderMode, { type Candidate, type Found } from "./FinderMode";
import { ASK, finderPath } from "./FinderInputs";

if (!("document" in globalThis)) registerDom();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const { createRoot } = await import("react-dom/client");

const ITEM = "equity:SPY";
const candidate = (formula: string[]) =>
  ({
    type: "bull_call_spread", name: "Bull call spread", expiry: "2026-11-20", days: 3, legs: [], formula, max_profit: "500", max_loss: "100", reward_risk: "5", breakevens: ["601"],
    theo: "1.2", bid: "1.1", ask: "1.3", spread_pct: "5", expected_payoff: "12", win_rate: null, max_loss_90: "90", max_loss_99: "99", vertices: [], moneyness: "otm",
  }) as unknown as Candidate;
const FOUND = { underlying: ITEM, provider: "alpaca", feed: "opra", spot: "600", from: "2026-11-17", to: "2026-11-24", range: [590, 610], candidates: [candidate(["600C", "−605C"]), candidate(["601C", "−606C"])], evaluated: 2, capped: false, cap: 100 } as Found;

function shown(found?: Found) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  if (found) client.setQueryData(["read", finderPath(ITEM, ASK)], found);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <FinderMode underlying={ITEM} onUnderlying={() => {}} onEdited={() => {}} />
    </QueryClientProvider>,
  );
}

test("the results are a table: a named column head per column over rows of one cell per column", () => {
  const html = shown(FOUND);
  expect(html).toMatch(/<div[^>]*(?=[^>]*role="table")(?=[^>]*aria-label="Strategies")/);
  const heads = html.match(/role="columnheader"/g)?.length ?? 0;
  expect(heads).toBe(13);
  const rows = html.split('role="row"').slice(1);
  expect(rows).toHaveLength(3);
  expect(rows[0]!.match(/role="cell"/g)).toBeNull();
  for (const row of rows.slice(1)) expect(row.match(/role="cell"/g)).toHaveLength(heads);
});

test("a result row is a plain row; its first cell's button says whether the details are open and which row they are", () => {
  const html = shown(FOUND);
  const row = /<div[^>]*data-eid="options.finder.row"[^>]*>/.exec(html)?.[0] ?? "";
  expect(row).toContain('role="row"');
  expect(row).not.toContain("aria-expanded");
  expect(row).not.toContain("tabindex");
  const button = /<div[^>]*data-eid="options.finder.cell.expiry"[^>]*><button([^>]*)>/.exec(html)?.[1] ?? "";
  expect(button).toContain('type="button"');
  expect(button).toContain('aria-expanded="false"');
  const controls = /aria-controls="([^"]+)"/.exec(button)?.[1];
  expect(controls).toBeTruthy();
  // Each row names its own details.
  expect(new Set([...html.matchAll(/aria-controls="([^"]+)"/g)].map((one) => one[1])).size).toBe(2);
});

test("opened, the details row is the one the button controls, and one press toggles once", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", finderPath(ITEM, ASK)], FOUND);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <FinderMode underlying={ITEM} onUnderlying={() => {}} onEdited={() => {}} />
      </QueryClientProvider>,
    ),
  );
  const button = () => host.querySelector<HTMLButtonElement>('[data-eid="options.finder.cell.expiry"] button')!;
  expect(host.querySelector('[data-eid="options.finder.details"]')).toBeNull();
  await act(async () => button().click());
  expect(button().getAttribute("aria-expanded")).toBe("true");
  expect(host.querySelector(`[id="${button().getAttribute("aria-controls")}"]`)?.querySelector('[data-eid="options.finder.details"]')).not.toBeNull();
  await act(async () => button().click());
  expect(button().getAttribute("aria-expanded")).toBe("false");
  expect(host.querySelector('[data-eid="options.finder.details"]')).toBeNull();
  await act(async () => root.unmount());
  host.remove();
});

test("while the read is out the head and a loading row show, the loading row of the same cells", () => {
  const rows = shown().split('role="row"').slice(1);
  expect(rows).toHaveLength(2);
  expect(rows[1]).toContain('aria-busy="true"');
  expect(rows[1]!.match(/role="cell"/g)).toHaveLength(13);
});

test("the head's cells draw as the buttons did: the wrapper is no box and the first cell keeps its 20px", () => {
  const css = readFileSync(`${import.meta.dir}/finder.css`, "utf8");
  expect(css).toContain(".fx-hcol{display:contents}");
  expect(css).not.toContain(".fx-hcell:first-child");
  expect(css).not.toContain(".fx-hcell[aria-sort]");
});

test("the details span the table's width by its container, not a measured width", () => {
  const css = readFileSync(`${import.meta.dir}/finder.css`, "utf8");
  expect(css).toMatch(/\.fx-table\{container-type:inline-size;/);
  expect(css).toMatch(/\.fx-details\{[^}]*width:100cqi;/);
  expect(css).not.toContain("--view-w");
  expect(shown(FOUND)).not.toContain("--view-w");
});

test("a head click says the sort, the cycle's end says it is cleared, and new figures say nothing", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", finderPath(ITEM, ASK)], FOUND);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <FinderMode underlying={ITEM} onUnderlying={() => {}} onEdited={() => {}} />
      </QueryClientProvider>,
    ),
  );
  const said = () => host.querySelector<HTMLElement>(".said-unseen")!;
  const days = () => host.querySelector<HTMLButtonElement>('[data-eid="options.finder.head.days"]')!;
  expect(said().textContent).toBe("");
  await act(async () => days().click());
  expect(said().textContent).toBe("Sorted by Days, ascending");
  const line = said().firstChild;
  await act(async () => client.setQueryData(["read", finderPath(ITEM, ASK)], { ...FOUND, spot: "601" }));
  expect(said().firstChild).toBe(line);
  await act(async () => days().click());
  expect(said().textContent).toBe("Sorted by Days, descending");
  await act(async () => days().click());
  expect(said().textContent).toBe("Unsorted");
  await act(async () => root.unmount());
  host.remove();
});

test("the Theo price column says whose theo it is: the vendor's where it states one, else Taji's model", () => {
  const tip = "The legs' theoretical prices summed: each the vendor's where it states one, else Taji's model at the leg's IV";
  expect(shown(FOUND)).toContain(`data-tip="${tip.replaceAll("'", "&#x27;")}"`);
});

test("the finder names the provider its live results are off; delayed, that they are late too", () => {
  const source = (found: Found) => /data-eid="options\.source"[^>]*>(.*?)<\/span>/.exec(shown(found))?.[1];
  expect(source(FOUND)).toBe("alpaca");
  expect(shown({ ...FOUND, feed: "delayed" })).toContain('data-tip="Delayed data from alpaca"');
});
