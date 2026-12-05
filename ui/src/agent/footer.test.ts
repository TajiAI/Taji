import { expect, test } from "bun:test";
import { footerFollow } from "@/components/assistant-ui/elements/thread.aui";

test("a grown footer is followed only from the bottom, and a shrunk one never", () => {
  // 1000 of content in a 400 viewport, the footer grown by 110 (scroll height already holds it).
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 600, clientHeight: 400 }, 110)).toBe(110);
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 599.5, clientHeight: 400 }, 110)).toBe(110);
  expect(footerFollow({ scrollHeight: 1110, scrollTop: 200, clientHeight: 400 }, 110)).toBe(0);
  expect(footerFollow({ scrollHeight: 890, scrollTop: 490, clientHeight: 400 }, -110)).toBe(0);
});
