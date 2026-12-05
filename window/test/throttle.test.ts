import { expect, test } from "bun:test";
import { unthrottledWhileAudible } from "../src/throttle";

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
  unthrottledWhileAudible(behind.contents);
  behind.audible(true);
  expect(behind.contents.throttled).toBe(false);
});

test("the window behind is throttled again once the reply ends", () => {
  const behind = page();
  unthrottledWhileAudible(behind.contents);
  behind.audible(true);
  behind.audible(false);
  expect(behind.contents.throttled).toBe(true);
});

test("a window with no turn live stays throttled", () => {
  const behind = page();
  unthrottledWhileAudible(behind.contents);
  expect(behind.contents.throttled).toBe(true);
});
