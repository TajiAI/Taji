import { expect, test } from "bun:test";
import { footerFollow, footerPressDropped } from "@/components/assistant-ui/elements/thread.aui";

test("a grown footer is followed only from the bottom, and a shrunk one never", () => {
  // 1000 of content in a 400 viewport, the footer grown by 110 (scroll height already holds it).
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 600, clientHeight: 400 }, 110)).toBe(110);
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 599.5, clientHeight: 400 }, 110)).toBe(110);
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 200, clientHeight: 400 }, 110)).toBe(0);
  expect(footerFollow({ scrollHeight: 890, scrollTop: 490, clientHeight: 400 }, -110)).toBe(0);
});

test("a press on the footer gives back only a scroll to the bottom it cost: at the bottom before, not after", () => {
  expect(footerPressDropped(true, false)).toBe(true);
  expect(footerPressDropped(true, true)).toBe(false);
  // A reader scrolled up stays where they are.
  expect(footerPressDropped(false, false)).toBe(false);
  expect(footerPressDropped(false, true)).toBe(false);
});

test("a viewport that lost height is followed only from the bottom, alone or with a grown footer", () => {
  // 837 of content, the viewport put from 730 back to 318 (the phone's sheet from full to half).
  expect(footerFollow({ scrollHeight: 837, scrollTop: 107, clientHeight: 318 }, 0, 412)).toBe(412);
  expect(footerFollow({ scrollHeight: 837, scrollTop: 40, clientHeight: 318 }, 0, 412)).toBe(0);
  // Both at once: the footer grew by 110 as the viewport lost 100.
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 500, clientHeight: 400 }, 110, 100)).toBe(210);
  // A viewport that gained height is the browser's to clamp.
  expect(footerFollow({ scrollHeight: 837, scrollTop: 107, clientHeight: 730 }, 0, -412)).toBe(0);
});
