import { expect, test } from "bun:test";
import { throttled } from "../src/throttle";

/** A page's contents: Chromium's audio state said by hand, its throttling as last set (on, as a hidden window's starts). */
function page() {
  let heard: (e: { audible: boolean }) => void = () => {};
  const contents = {
    throttled: true,
    on: (_event: "audio-state-changed", listener: typeof heard) => void (heard = listener),
    setBackgroundThrottling(allowed: boolean) {
      contents.throttled = allowed;
    },
  };
  return { contents, audible: (audible: boolean) => heard({ audible }) };
}

test("a spoken reply plays with the window behind: throttling is off while it sounds", () => {
  const behind = page();
  throttled(behind.contents);
  behind.audible(true);
  expect(behind.contents.throttled).toBe(false);
});

test("the window behind is throttled again once the reply ends", () => {
  const behind = page();
  throttled(behind.contents);
  behind.audible(true);
  behind.audible(false);
  expect(behind.contents.throttled).toBe(true);
});

test("a window with no turn live stays throttled", () => {
  const behind = page();
  throttled(behind.contents);
  expect(behind.contents.throttled).toBe(true);
});

test("a hidden window is awake while a capture is taken of it, then throttled again", () => {
  const behind = page();
  const awake = throttled(behind.contents);
  awake(true);
  expect(behind.contents.throttled).toBe(false);
  awake(false);
  expect(behind.contents.throttled).toBe(true);
});

test("a capture's end leaves a reply that still sounds unthrottled", () => {
  const behind = page();
  const awake = throttled(behind.contents);
  behind.audible(true);
  awake(true);
  awake(false);
  expect(behind.contents.throttled).toBe(false);
});
