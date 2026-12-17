import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import type { ReactNode } from "react";
import { registerDom } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";
import { DIGIT } from "@taji/kit/chart/interval";
import { asked, askSearch, closeSearch, setLive } from "./toolbar";

if (!("document" in globalThis)) registerDom();
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
type Part = { open?: boolean; children?: ReactNode; className?: string; [prop: string]: unknown };
const Pass = ({ children }: Part) => createElement("div", null, children);
await mockModule("@base-ui/react/dialog", () => ({
  Dialog: {
    Root: ({ open, children }: Part) => (open ? createElement("div", null, children) : null),
    Portal: Pass,
    Popup: ({ children, className, render: _, initialFocus: __, ...rest }: Part) => createElement("div", { className, ...rest }, children),
    Title: ({ children, className }: Part) => createElement("h2", { className }, children),
  },
}));
const { default: Timeframe } = await import("./Timeframe");

test("a letter typed with no chart live is dropped, never held to open the search when one is", () => {
  closeSearch();
  setLive(false);
  askSearch("a");
  expect(asked()).toBeNull();
  setLive(true);
  expect(asked()).toBeNull();
});

test("with a chart live each ask is new, and carries its letter", () => {
  closeSearch();
  setLive(true);
  askSearch("a");
  askSearch("");
  expect(asked()).toEqual({ key: "", n: 2 });
});

test("Timeframe and the text note submit on Enter only outside IME composition", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const button = document.body.appendChild(document.createElement("button"));
  const root = createRoot(host);
  act(() => root.render(createElement(Timeframe, { eid: "w.1.interval", chart: "desk/d/chart/1", timeframe: "5", trigger: { current: button }, onRefusal: () => {} })));
  act(() => void button.dispatchEvent(new CustomEvent(DIGIT, { detail: "5" })));
  expect(document.querySelector('[data-eid="w.1.interval.box"]')).not.toBeNull();

  act(() => void button.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true })));
  expect(document.querySelector('[data-eid="w.1.interval.box"]')).not.toBeNull();

  const input = document.querySelector<HTMLInputElement>('[data-eid="w.1.interval.typed"]')!;
  act(() => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true })));
  expect(document.querySelector('[data-eid="w.1.interval.box"]')).not.toBeNull();

  act(() => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  expect(document.querySelector('[data-eid="w.1.interval.box"]')).toBeNull();

  act(() => root.unmount());
  button.remove();
  host.remove();

  const pane = readFileSync(new URL("./Pane.tsx", import.meta.url), "utf8");
  expect(pane).toContain("endNote(enter(event))");
  expect(pane).not.toContain('endNote(event.key === "Enter")');
});
