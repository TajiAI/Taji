import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import type { Config } from "./Options";

registerDom();
const { renderToStaticMarkup } = await import("react-dom/server");
const { createElement } = await import("react");
const { keepPick, keptConfig, ModelPicker } = await import("./Options");

test("the model picker is named Model, then the words it shows (WCAG 2.5.3), and each of its picks is kept", () => {
  const config: Config = [
    { id: "model", name: "Model", category: "model", type: "select", currentValue: "opus", options: [{ value: "opus", name: "Opus" }] },
    { id: "effort", name: "Effort", category: "thought_level", type: "select", currentValue: "high", options: [{ value: "high", name: "High" }] },
    { id: "fast", name: "Fast mode", category: "speed", type: "boolean", currentValue: true },
  ];
  document.body.innerHTML = renderToStaticMarkup(createElement(ModelPicker, { config, onSet: () => {} }));
  const trigger = document.querySelector('[data-eid="agent.model"]')!;
  const name = trigger.getAttribute("aria-labelledby")!.split(" ").map((id) => document.getElementById(id)!.textContent);
  expect(name).toEqual(["Model", trigger.querySelector(".select-v")!.textContent]);
  expect(name[1]).toBe("Opus High ↯");
  for (const option of config) keepPick("claude", option, option.currentValue);
  expect(keptConfig("claude")).toEqual({ model: "opus", effort: "high", fast: true });
});

test("Codex's Speed is marked while it is faster than Standard, and kept for the next chat", () => {
  const speed = (currentValue: string): Config[number] => ({ id: "fast-mode", name: "Speed", category: "speed", type: "select", currentValue, options: ["off", "fast", "ultrafast"].map((value) => ({ value, name: value })) });
  const model: Config[number] = { id: "model", name: "Model", category: "model", type: "select", currentValue: "luna", options: [{ value: "luna", name: "6 Luna" }] };
  const shown = (at: string) => {
    document.body.innerHTML = renderToStaticMarkup(createElement(ModelPicker, { config: [model, speed(at)], onSet: () => {} }));
    return document.querySelector(".select-v")!.textContent;
  };
  expect(["off", "fast", "ultrafast"].map(shown)).toEqual(["6 Luna", "6 Luna ↯", "6 Luna ↯"]);
  keepPick("codex", speed("off"), "fast");
  expect(keptConfig("codex")).toEqual({ "fast-mode": "fast" });
});
