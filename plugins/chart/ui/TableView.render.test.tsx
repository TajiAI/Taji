import { expect, test } from "bun:test";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";

// A server render asks every store for its server snapshot; the window's stores have one value, the client's.
await mockModule<typeof import("react")>("react", (react) => ({
  useSyncExternalStore: <T,>(subscribe: (wake: () => void) => () => void, snapshot: () => T, server?: () => T) => react.useSyncExternalStore(subscribe, snapshot, server ?? snapshot),
}));
type Part = { children?: ReactNode; [prop: string]: unknown };
const Pass = ({ children }: Part) => <>{children}</>;
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: { Root: Pass, Portal: Pass, Trigger: ({ children }: Part) => <button>{children}</button>, Popup: Pass, Title: Pass, Description: Pass, Close: Pass },
}));
const { setFocused } = await import("./focus");
const { default: TableView } = await import("./TableView");

const rows = [100, 101, 102].map((c, i) => ({ t: 1_700_000_000 + i * 86_400, o: c, h: c, l: c, c, v: 1000 }));
setFocused({ rows, groups: [], price: (v: number) => v.toFixed(2), symbol: "SPY", exchange: "AMEX", description: null, timeframe: "1D", daily: true, zone: "UTC" } as never);

test("the bars are a keyboard grid: a named Tab stop whose lit cell is its active descendant", () => {
  const markup = renderToStaticMarkup(<TableView />);
  const grid = /<table[^>]*>/.exec(markup)?.[0] ?? "";
  expect(grid).toContain('role="grid"');
  expect(grid).toContain('tabindex="0"');
  expect(grid).toContain('aria-label="Bars"');
  const lit = /aria-activedescendant="([^"]+)"/.exec(grid)?.[1] ?? "";
  expect(lit).not.toBe("");
  expect(markup).toMatch(new RegExp(`<td[^>]*id="${lit}"[^>]*data-lit`));
});
