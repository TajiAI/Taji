import { expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Switch } = await import("./Switch");

async function mount(node: React.ReactNode) {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(node));
  return { host, root };
}

test("a refused switch stays focusable and carries its reason on the control, so a keyboard user reaches it", async () => {
  const flips: boolean[] = [];
  const { host, root } = await mount(<Switch on={false} label="Link it" eid="sw" disabled="Needs a key" onValueChange={(next) => flips.push(next)} />);
  const control = host.querySelector<HTMLElement>('[role="switch"]')!;
  expect(control.hasAttribute("disabled")).toBe(false);
  expect(control.getAttribute("aria-disabled")).toBe("true");
  expect(control.getAttribute("data-tip")).toBe("Needs a key");
  control.focus();
  expect(document.activeElement).toBe(control);
  await act(async () => control.click());
  expect(flips).toEqual([]);
  expect(control.getAttribute("aria-checked")).toBe("false");
  await act(async () => root.unmount());
});

test("a switch with no reason is plain: not aria-disabled, no tip, and it flips", async () => {
  const flips: boolean[] = [];
  const { host, root } = await mount(<Switch on={false} label="Link it" eid="sw" onValueChange={(next) => flips.push(next)} />);
  const control = host.querySelector<HTMLElement>('[role="switch"]')!;
  expect(control.hasAttribute("aria-disabled")).toBe(false);
  expect(control.hasAttribute("data-tip")).toBe(false);
  await act(async () => control.click());
  expect(flips).toEqual([true]);
  await act(async () => root.unmount());
});
