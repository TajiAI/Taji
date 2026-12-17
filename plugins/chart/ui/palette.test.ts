import { afterEach, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ACCENT_KEY, keep } from "@taji/plugin";
import { followLook } from "@taji/plugin/test";
import { usePalette } from "./palette";

const globals = globalThis as Record<string, unknown>;
const was = { document: globals.document, getComputedStyle: globals.getComputedStyle, fetch: globals.fetch };

afterEach(() => {
  keep(ACCENT_KEY, null);
  Object.assign(globals, was);
});

function Probe() {
  return createElement("span", null, usePalette().accent);
}

test("usePalette reads the tokens of the accent stamped, and again after a switch", () => {
  const dataset: Record<string, string> = {};
  const accents: Record<string, string> = { gold: "#e0b252", sky: "#5ab0f0" };
  Object.assign(globals, {
    document: { documentElement: { dataset } },
    getComputedStyle: () => ({ getPropertyValue: (name: string) => (name === "--accent" ? accents[dataset.accent!] : "") }),
    fetch: async () => new Response("{}", { status: 200 }),
  });
  followLook();
  expect(renderToStaticMarkup(createElement(Probe))).toBe("<span>#e0b252</span>");
  keep(ACCENT_KEY, "sky");
  expect(renderToStaticMarkup(createElement(Probe))).toBe("<span>#5ab0f0</span>");
});
