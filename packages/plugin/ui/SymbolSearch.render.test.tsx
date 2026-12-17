import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { act } from "react";
import { registerDom } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";

if (!("document" in globalThis)) registerDom();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const { createRoot } = await import("react-dom/client");

type Part = { children?: ReactNode; [prop: string]: unknown };
const Pass = ({ children }: Part) => <>{children}</>;
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: {
    Root: Pass,
    Portal: Pass,
    Backdrop: () => null,
    Popup: ({ children }: Part) => <div>{children}</div>,
    Title: ({ children }: Part) => <h2>{children}</h2>,
    Close: ({ children }: Part) => <button>{children}</button>,
  },
}));
const { default: SymbolSearch } = await import("./SymbolSearch");

test("SymbolSearch input disables autoCapitalize and autoCorrect", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <SymbolSearch chart="desk/d1/chart/1" item="equity:AAPL" open={{ key: "", n: 1 }} onClose={() => {}} />
    </QueryClientProvider>,
  );
  const input = /<input[^>]*data-eid="search\.input"[^>]*>/.exec(markup)?.[0] ?? "";
  expect(input).toContain('autoCapitalize="none"');
  expect(input).toContain('autoCorrect="off"');
});

test("Compare's added symbols are a group named by its heading, the rows under it", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "desk/d1/chart/1/view"], { compare: ["equity:AAPL"] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <SymbolSearch chart="desk/d1/chart/1" item={null} open={{ key: "", n: 1 }} onClose={() => {}} compare />
      </QueryClientProvider>,
    ),
  );
  const group = host.querySelector('[role="rowgroup"]')!;
  const label = group.querySelector(".sr-group-head")!;
  expect(label.textContent).toBe("Added symbols");
  expect(group.getAttribute("aria-labelledby")).toBe(label.id);
  expect(group.querySelectorAll('[role="row"]')).toHaveLength(1);
  expect(host.querySelector("[data-head]")).toBeNull();
  await act(async () => root.unmount());
  host.remove();
});

test("a row's buttons lie in a grid cell, never in an option, whose content is presentational", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "desk/d1/chart/1/view"], { compare: ["equity:AAPL"] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <SymbolSearch chart="desk/d1/chart/1" item={null} open={{ key: "", n: 1 }} onClose={() => {}} compare />
      </QueryClientProvider>,
    ),
  );
  expect(host.querySelectorAll('[role="option"]')).toHaveLength(0);
  const remove = host.querySelector('[data-eid="search.uncompare"]')!;
  expect(remove.closest('[role="gridcell"]')!.parentElement!.getAttribute("role")).toBe("row");
  expect(remove.closest('[role="grid"]')).not.toBeNull();
  await act(async () => root.unmount());
  host.remove();
});

test("the group's heading is drawn by its own label, and the group is a subgrid of Compare's list", () => {
  const css = readFileSync(`${import.meta.dir}/../../../plugins/chart/ui/chart.css`, "utf8");
  expect(css).toContain(".sr-group-head{");
  expect(css).toMatch(/\.sr-group\{display:grid;grid-column:1\/-1;grid-template-columns:subgrid\}/);
  expect(css).not.toContain("data-head");
});
