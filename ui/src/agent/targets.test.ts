// On the phone's sheet the conversation's touch targets keep 44 px and 8 px between neighbours.
import { expect, test } from "bun:test";

const css = await Bun.file(new URL("./agent.css", import.meta.url)).text();
const sheet = await Bun.file(new URL("../../../packages/kit/ui/sheet.css", import.meta.url)).text();
const thread = await Bun.file(new URL("../components/assistant-ui/elements/thread.aui.tsx", import.meta.url)).text();

test("the sheet's approval and plan buttons are 44 px tall", () => {
  const rule = css.split("\n").find((line) => line.startsWith(".ksheet .agent") && line.includes("tool-fallback-approval-acts") && line.includes(".cp-plan-acts")) ?? "";
  expect(rule).toMatch(/min-height:44px/);
});

test("the button-titled phone sheet head keeps 8 px below the 44 px grabber and 8 px above the body", () => {
  const rule = sheet.split("\n").find((line) => line.startsWith('.ks-head:has(.ks-title :is(button,[role="button"]))')) ?? "";
  const height = Number(/height:(\d+)px/.exec(rule)?.[1]);
  const padBottom = Number(/padding:\d+px \d+px (\d+)px \d+px/.exec(rule)?.[1]);
  expect(padBottom).toBeGreaterThanOrEqual(8);
  expect(height - padBottom - 44 - 44).toBeGreaterThanOrEqual(8);
});

test("the sheet's scroll-to-bottom button clears the composer by at least 8 px", () => {
  const rule = css.split("\n").find((line) => line.includes(".ksheet") && line.includes("aui-thread-scroll-to-bottom")) ?? "";
  const top = Number(/top:-(\d+)px/.exec(rule)?.[1]);
  expect(top - 44).toBeGreaterThanOrEqual(8);
});

test("thread messages do not defer layout with content-visibility:auto (strands WebKit initial scroll mid-thread)", () => {
  expect(thread).not.toContain("tw:[content-visibility:auto]");
});
