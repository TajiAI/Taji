import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

registerDom("https://taji.tail-test.ts.net/app/#pair=hjkmnpqr");

test("Try again reloads the current URL with its #pair= hash intact", () => {
  const html = readFileSync(new URL("../../public/offline.html", import.meta.url), "utf8");
  document.documentElement.innerHTML = html.replace(/^<!doctype html>/i, "");
  for (const script of document.querySelectorAll("script")) {
    new Function(script.textContent ?? "")();
  }
  let reloads = 0;
  const realReload = location.reload;
  Object.defineProperty(location, "reload", { configurable: true, value: () => void reloads++ });
  try {
    const retry = document.querySelector("a")!;
    expect(retry.textContent).toBe("Try again");
    const event = new MouseEvent("click", { bubbles: true, cancelable: true });
    retry.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(reloads).toBe(1);
    expect(location.hash).toBe("#pair=hjkmnpqr");
  } finally {
    Object.defineProperty(location, "reload", { configurable: true, value: realReload });
  }
});

test("the page names the computer, not the phone, and says Taji may be closed or reconnecting", () => {
  const html = readFileSync(new URL("../../public/offline.html", import.meta.url), "utf8");
  const said = html.match(/<p>(.*)<\/p>/)![1];
  expect(said).toBe("The computer running Taji may be asleep or offline, or Taji is closed or reconnecting. Try again in a minute.");
  expect(said).not.toContain("device");
});
