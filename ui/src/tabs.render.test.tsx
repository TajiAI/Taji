import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { readFileSync } from "node:fs";

registerDom("http://localhost/app/");

const { act, createElement, useState } = await import("react");
const { SettingsShell } = await import("@taji/kit/chart/Sheet");

const realFetch = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});

afterEach(() => document.body.replaceChildren());

const key = (name: string) => press(document.activeElement!, name);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];

function Rail() {
  const [tab, setTab] = useState<"a" | "b" | "c">("a");
  return createElement(SettingsShell<"a" | "b" | "c">, {
    open: true,
    onOpenChange: () => {},
    eid: "t",
    title: "Settings",
    rail: true,
    tab,
    onTab: setTab,
    onOk: () => {},
    tabs: [
      { id: "a", name: "Alpha", body: "one" },
      { id: "b", name: "Beta", body: "two" },
      { id: "c", name: "Gamma", body: "three" },
    ],
  });
}

test("a swap of the content under it is a tablist: the vertical rail moves and selects by the arrow keys, one Tab stop", async () => {
  await mountIn(createElement(Rail));
  const list = document.querySelector('[role="tablist"]')!;
  expect(list.getAttribute("aria-orientation")).toBe("vertical");
  const tabs = () => all('[role="tab"]');
  expect(tabs().map((one) => one.getAttribute("aria-selected"))).toEqual(["true", "false", "false"]);
  expect(tabs().filter((one) => one.tabIndex === 0).length).toBe(1);
  await act(async () => tabs()[0]!.focus());
  await key("ArrowDown");
  expect(document.activeElement).toBe(tabs()[1]!);
  expect(tabs().map((one) => one.getAttribute("aria-selected"))).toEqual(["false", "true", "false"]);
  expect(all('[role="tabpanel"]').find((one) => one.getAttribute("data-on") === "true")?.textContent).toBe("two");
  await key("ArrowUp");
  expect(document.activeElement).toBe(tabs()[0]!);
  expect(tabs()[0]!.getAttribute("aria-selected")).toBe("true");
});

test("the sheet's Tabs root takes no box of its own, so the heads, body and foot lay out as before", () => {
  expect(readFileSync(new URL("../../packages/kit/chart/sheet.css", import.meta.url), "utf8")).toContain(".sh-root{display:contents}");
});
