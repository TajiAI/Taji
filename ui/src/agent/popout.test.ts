import { expect, test } from "bun:test";
import { columnOf, onAskedOut, windowActs, type AgentWindow } from "./popout";

test("a kept window opens as one in Taji's app and floating in a browser tab", () => {
  expect(columnOf("window", true)).toBe("window");
  expect(columnOf("window", false)).toBe("float");
});

test("a kept float floats, and anything else is hidden", () => {
  expect(columnOf("float", false)).toBe("float");
  for (const kept of ["", null, undefined, "side", "open", "full", 1]) expect(columnOf(kept, true)).toBe("");
});

function fake() {
  const calls: string[] = [];
  const bridge: AgentWindow = {
    open: async () => void calls.push("open"),
    close: async (dock) => void calls.push(`close ${dock}`),
    on: () => () => {},
    out: () => () => {},
    docks: async () => {},
    canDock: () => () => {},
    ask: async () => {},
    asked: () => () => {},
  };
  const acts = windowActs(
    bridge,
    (at) => calls.push(`keep "${at}"`),
  );
  return { calls, acts };
}

test("Dock closes the window docking the Agent back, and stops nothing", () => {
  const { calls, acts } = fake();
  acts.onAt();
  expect(calls).toEqual(["close true"]);
});

test("Close keeps the conversation hidden, then closes the window without docking", async () => {
  const { calls, acts } = fake();
  await acts.onClose();
  expect(calls).toEqual(['keep ""', "close false"]);
});

test("the sheet's ask calls the pop-out until the listener is dropped, and a browser tab has none", () => {
  let ask: (() => void) | undefined;
  const bridge: AgentWindow = { open: async () => {}, close: async () => {}, on: () => () => {}, out: (back) => ((ask = back), () => (ask = undefined)), docks: async () => {}, canDock: () => () => {}, ask: async () => {}, asked: () => () => {} };
  let popped = 0;
  const off = onAskedOut(bridge, () => popped++);
  ask?.();
  expect(popped).toBe(1);
  off();
  expect(ask).toBeUndefined();
  expect(() => onAskedOut(undefined, () => popped++)()).not.toThrow();
  expect(popped).toBe(1);
});
