import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";
import type { CatalogRow } from "./Catalog";

const row = (name: string, title: string): CatalogRow => ({ id: name, kind: "indicator", title, about: "", origin: "taji", schema: null, indicator: { name, short: title, category: "Momentum", defaults: {} } });
const ROWS = [row("RSI", "Relative strength index"), row("EMA", "Exponential moving average")];

// A server render draws no portal and reads no kernel: the dialog's parts stand in as plain elements, and the catalog and stars are served.
type Part = { children?: ReactNode; className?: string; [prop: string]: unknown };
const Pass = ({ children }: Part) => <>{children}</>;
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: {
    Root: Pass,
    Trigger: Pass,
    Portal: Pass,
    Popup: ({ children, className, render: _, ...rest }: Part) => (
      <div className={className} {...rest}>
        {children}
      </div>
    ),
  },
}));
await mockModule(Bun.resolveSync("@taji/plugin", import.meta.dir), () => ({
  useNode: () => ({ data: { rows: ROWS }, error: null, pending: false }),
  setting: () => ["RSI"],
}));
await mockModule(Bun.resolveSync("@taji/kit/chart/Sheet", import.meta.dir), () => ({ Head: () => null }));
await mockModule(Bun.resolveSync("@taji/kit/ui/Float", import.meta.dir), () => ({ default: Pass }));
const { default: Catalog, enterAct } = await import("./Catalog");

const markup = renderToStaticMarkup(<Catalog chart="desk/d1/chart" trigger={<button />} />);
const options = [...markup.matchAll(/<div[^>]*role="gridcell"[^>]*>.*?<\/div>/g)].map((one) => one[0]);

test("a row's cell holds no button: its star is hidden from the tree and a starred one is described as a favorite", () => {
  expect(options).toHaveLength(2);
  for (const one of options) expect(one).not.toContain('role="button"');
  const [ema, rsi] = options as [string, string];
  expect(rsi).toContain('aria-description="Favorite"');
  const star = /<span[^>]*class="ix-star"[^>]*>/.exec(rsi)![0];
  expect(star).toContain("aria-hidden");
  expect(star).toContain("data-on");
  expect(star).not.toContain("role=");
  expect(rsi).toContain('data-tip-keys="⇧ ↵"');
  expect(ema).not.toContain("aria-description");
  expect(/<span[^>]*class="ix-star"[^>]*>/.exec(ema)![0]).not.toContain("data-on");
});

test("the dialog carries a visually hidden live line for the star", () => {
  expect(markup).toMatch(/<span[^>]*role="status"[^>]*class="said-live said-unseen"/);
});

test("Shift+Enter stars the lit row and Enter picks it; a composing Enter does neither", () => {
  expect(enterAct({ key: "Enter", shiftKey: true })).toBe("star");
  expect(enterAct({ key: "Enter" })).toBe("pick");
  expect(enterAct({ key: "Enter", shiftKey: true, isComposing: true })).toBeNull();
  expect(enterAct({ key: "a", shiftKey: true })).toBeNull();
});

test("the sheet draws a lit star from data-on, not aria-pressed", () => {
  const css = readFileSync(new URL("../../../packages/kit/chart/sheet.css", import.meta.url), "utf8");
  expect(css).toContain(".ix-star[data-on]");
  expect(css).not.toMatch(/\.ix-star\[aria-pressed/);
});
