import { expect, test } from "bun:test";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { mockModule } from "@taji/kit/test/mockModule";

type Part = { children?: ReactNode; [prop: string]: unknown };
const Pass = ({ children }: Part) => <>{children}</>;
await mockModule("@base-ui/react/popover", () => ({
  Popover: {
    Root: Pass,
    Trigger: ({ children, "aria-label": label }: Part) => <button aria-label={label as string}>{children}</button>,
    Portal: Pass,
    Positioner: Pass,
    Popup: ({ children }: Part) => <div>{children}</div>,
  },
}));
const { default: UnitLabel } = await import("./UnitLabel");

test("UnitLabel currency search input has an aria-label", () => {
  const markup = renderToStaticMarkup(<UnitLabel unit="USD" shown />);
  const input = /<input[^>]*data-eid="pane\.unit\.find"[^>]*>/.exec(markup)?.[0] ?? "";
  expect(input).toMatch(/aria-label="[^"]+"/);
});

test("UnitLabel's name starts with its visible unit", () => {
  expect(renderToStaticMarkup(<UnitLabel unit="USD" shown />)).toContain('aria-label="USD, Currency"');
});
