import { afterEach, expect, test } from "bun:test";
import { mac } from "@taji/kit/shell/keymap";
import { pinHost } from "./eidrows";

const kept = { navigator: globalThis.navigator, random: Math.random, values: crypto.getRandomValues, uuid: crypto.randomUUID };
afterEach(() => {
  Object.defineProperty(globalThis, "navigator", { value: kept.navigator, configurable: true });
  Object.assign(Math, { random: kept.random });
  Object.assign(crypto, { getRandomValues: kept.values, randomUUID: kept.uuid });
});

test("a page on a Linux host reads as a Mac, so a scene's ⌘ chord is ⌘ there too", () => {
  Object.defineProperty(globalThis, "navigator", { value: { platform: "Linux x86_64", userAgentData: { platform: "Linux" } }, configurable: true });
  expect(mac()).toBe(false);
  pinHost();
  expect(mac()).toBe(true);
});
