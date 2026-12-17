import { expect, test } from "bun:test";
import { mountIn, press, quiet, registerDom, until } from "./dom";

registerDom();
const { createElement, useEffect, useState } = await import("react");

function Counter() {
  const [n, setN] = useState(0);
  return createElement("button", { onClick: () => setN(n + 1), onKeyDown: (event: { key: string }) => event.key === "ArrowUp" && setN(n + 10) }, `n=${n}`);
}

test("a second registration in one global names the command that isolates each file", () => {
  expect(() => registerDom()).toThrow("bun test --isolate");
});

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

function Later() {
  const [late, setLate] = useState(false);
  useEffect(() => void setTimeout(() => setLate(true), 0), []);
  return createElement("i", null, late ? "late" : "early");
}

test("until lets React render between turns: a wait on DOM a timer draws ends", async () => {
  const host = await mountIn(createElement(Later));
  await until(() => host.textContent === "late");
  expect(host.textContent).toBe("late");
});

test("quiet ends once the state has held for the turns, and not before it stops moving", async () => {
  let n = 0;
  const climbing = quiet(() => String(Math.min(n++, 5)));
  await climbing;
  expect(n).toBe(9);
});
