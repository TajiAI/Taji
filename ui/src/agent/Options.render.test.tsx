import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import type { Config } from "./Options";

registerDom();
const { renderToStaticMarkup } = await import("react-dom/server");
const { createElement } = await import("react");
const { ModelPicker } = await import("./Options");

test("the model picker is named Model, then the words it shows (WCAG 2.5.3)", () => {
  const config: Config = [
    { id: "model", name: "Model", category: "model", type: "select", currentValue: "opus", options: [{ value: "opus", name: "Opus" }] },
    { id: "effort", name: "Effort", category: "thought_level", type: "select", currentValue: "high", options: [{ value: "high", name: "High" }] },
  ];
  document.body.innerHTML = renderToStaticMarkup(createElement(ModelPicker, { config, onSet: () => {} }));
  const trigger = document.querySelector('[data-eid="agent.model"]')!;
  const name = trigger.getAttribute("aria-labelledby")!.split(" ").map((id) => document.getElementById(id)!.textContent);
  expect(name).toEqual(["Model", trigger.querySelector(".select-v")!.textContent]);
  expect(name[1]).toBe("Opus High");
});
