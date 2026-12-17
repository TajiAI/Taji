import { expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Button } = await import("./button");
const { Input } = await import("./field");

/** Counts the reads of the root's computed style, where the radius tokens live. */
function countRootStyleReads() {
  const read = globalThis.getComputedStyle;
  const seen = { n: 0 };
  globalThis.getComputedStyle = ((el: Element, ...rest: [string?]) => {
    if (el === document.documentElement) seen.n++;
    return read(el, ...rest);
  }) as typeof getComputedStyle;
  return { seen, restore: () => void (globalThis.getComputedStyle = read) };
}

test("Button and Input read their radius token once, not on every render", async () => {
  document.documentElement.style.setProperty("--r-button", "11px");
  document.documentElement.style.setProperty("--r-glass-field", "8px");
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const draw = (n: number) => act(async () => root.render(createElement("div", null, createElement(Button, null, `b${n}`), createElement(Input, { "aria-label": `i${n}` }))));
  await draw(0);
  const probe = countRootStyleReads();
  try {
    for (let n = 1; n <= 5; n++) await draw(n);
    expect(probe.seen.n).toBe(0);
  } finally {
    probe.restore();
  }
  await act(async () => root.unmount());
});
