import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { durOf } from "./motion";

test("a duration token is read once, and again once the reduced-motion preference turns", () => {
  let reads = 0;
  let value = "160ms";
  let turned = () => {};
  const held = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle, matchMedia: globalThis.matchMedia };
  Object.assign(globalThis, {
    document: { documentElement: {} },
    getComputedStyle: () => ({ getPropertyValue: () => (reads++, value) }),
    matchMedia: () => ({ addEventListener: (_: string, on: () => void) => void (turned = on) }),
  });
  expect(durOf("--dur-2")).toBe(0.16);
  expect(durOf("--dur-2")).toBe(0.16);
  expect(reads).toBe(1);
  value = "0.01ms";
  turned();
  expect(durOf("--dur-2")).toBe(0.00001);
  expect(reads).toBe(2);
  Object.assign(globalThis, held);
});

test("the connecting and typing tempos read as 1.4 and 1.2 seconds", () => {
  const css = readFileSync(join(import.meta.dir, "../tokens.css"), "utf8");
  const held = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle, matchMedia: globalThis.matchMedia };
  Object.assign(globalThis, {
    document: { documentElement: {} },
    getComputedStyle: () => ({ getPropertyValue: (name: string) => css.match(new RegExp(`${name}:\\s*([^;\\s]+)`))?.[1] }),
    matchMedia: () => ({ addEventListener: () => {} }),
  });
  expect(durOf("--dur-connecting")).toBe(1.4);
  expect(durOf("--dur-typing")).toBe(1.2);
  Object.assign(globalThis, held);
});

test("a duration the build minified to seconds reads as those seconds: `.42s` is the drawer's 420ms", () => {
  const held = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle, matchMedia: globalThis.matchMedia };
  const tokens: Record<string, string> = { "--dur-drawer": ".42s", "--dur-tick": " 1s", "--dur-1": "90ms" };
  Object.assign(globalThis, {
    document: { documentElement: {} },
    getComputedStyle: () => ({ getPropertyValue: (name: string) => tokens[name] }),
    matchMedia: () => ({ addEventListener: () => {} }),
  });
  expect([durOf("--dur-drawer"), durOf("--dur-tick"), durOf("--dur-1")]).toEqual([0.42, 1, 0.09]);
  Object.assign(globalThis, held);
});
