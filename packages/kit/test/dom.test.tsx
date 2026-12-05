import { expect, test } from "bun:test";
import { mountIn, press, registerDom } from "./dom";

registerDom();
const { createElement, useState } = await import("react");

function Counter() {
  const [n, setN] = useState(0);
  return createElement("button", { onClick: () => setN(n + 1), onKeyDown: (event: { key: string }) => event.key === "ArrowUp" && setN(n + 10) }, `n=${n}`);
}

test("mountIn draws the node into a div on the body", async () => {
  const host = await mountIn(createElement(Counter));
  expect(host.parentElement).toBe(document.body);
  expect(host.textContent).toBe("n=0");
});

test("the root of the test before is gone", () => {
  expect(document.body.textContent).toBe("");
});

test("press clicks inside act, so the update has landed when it returns", async () => {
  const host = await mountIn(createElement(Counter));
  await press(host.querySelector("button")!);
  expect(host.textContent).toBe("n=1");
});

test("press with a key sends it as a keydown", async () => {
  const host = await mountIn(createElement(Counter));
  await press(host.querySelector("button")!, "ArrowUp");
  expect(host.textContent).toBe("n=10");
});
