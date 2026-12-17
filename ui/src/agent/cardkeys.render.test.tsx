// The card's answer keys: shown on the buttons they press, and found by the answer a button gives, not its words.
import { registerDom } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import type { KeyboardEvent } from "react";

registerDom("http://localhost/app/");

const real = await import("@assistant-ui/react");
mock.module("@assistant-ui/react", () => ({
  ...real,
  useAuiState: (pick: (s: unknown) => unknown) => pick({ thread: { capabilities: { answerToolCall: true }, voice: undefined } }),
}));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { ToolFallbackApproval } = await import("@/components/assistant-ui/elements/tool-fallback.aui");
const { keyed, panelKeys } = await import("./composer");
const { mac, setLayout } = await import("@taji/kit/shell/keymap");

const key = (init: Partial<Parameters<typeof keyed>[0]>) => ({ metaKey: false, altKey: false, shiftKey: false, ctrlKey: false, code: "KeyY", key: "y", repeat: false, target: null, ...init });
const QWERTZ = new Map([
  ["KeyY", "z"],
  ["KeyZ", "y"],
]);

test("the card keys take Command on a Mac and Control off one, never the other, never Shift or a repeat", () => {
  expect(keyed(key({ metaKey: true }), true)).toBe("allow_once");
  expect(keyed(key({ ctrlKey: true }), true)).toBeNull();
  expect(keyed(key({ ctrlKey: true }), false)).toBe("allow_once");
  expect(keyed(key({ metaKey: true }), false)).toBeNull();
  expect(keyed(key({ ctrlKey: true, altKey: true }), false)).toBe("allow_always");
  expect(keyed(key({ ctrlKey: true, altKey: true, code: "KeyZ", key: "z" }), false)).toBe("reject_once");
  expect(keyed(key({ metaKey: true, ctrlKey: true }), true)).toBeNull();
  expect(keyed(key({ ctrlKey: true, shiftKey: true }), false)).toBeNull();
  expect(keyed(key({ ctrlKey: true, repeat: true }), false)).toBeNull();
});

test("on QWERTZ the key labelled Y allows and the one labelled Z, KeyY's place, is no Allow", () => {
  for (const onMac of [true, false]) {
    const cmd = onMac ? { metaKey: true } : { ctrlKey: true };
    expect(keyed(key({ ...cmd, code: "KeyY", key: "z" }), onMac)).toBeNull();
    expect(keyed(key({ ...cmd, code: "KeyZ", key: "y" }), onMac)).toBe("allow_once");
  }
});

test("an Option chord the key does not spell reads the layout map, and without one is declined", () => {
  setLayout(QWERTZ);
  expect(keyed(key({ metaKey: true, altKey: true, code: "KeyY", key: "Ω" }), true)).toBe("reject_once");
  expect(keyed(key({ metaKey: true, altKey: true, code: "KeyZ", key: "¥" }), true)).toBe("allow_always");
  setLayout(null);
  expect(keyed(key({ metaKey: true, altKey: true, code: "KeyY", key: "Ω" }), true)).toBeNull();
});

test("off a Mac, Ctrl+Y in a text field is its redo, not Allow; on a Mac ⌘Y there still allows", () => {
  const field = document.createElement("textarea");
  expect(keyed(key({ ctrlKey: true, target: field }), false)).toBeNull();
  expect(keyed(key({ ctrlKey: true, altKey: true, target: field }), false)).toBe("allow_always");
  expect(keyed(key({ metaKey: true, target: field }), true)).toBe("allow_once");
});

async function draw(approval: object) {
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const answered: unknown[] = [];
  await act(async () =>
    root.render(<ToolFallbackApproval approval={approval as never} status={{ type: "requires-action", reason: "interrupt" }} respondToApproval={async (answer) => void answered.push(answer)} />),
  );
  return { mount, answered, done: () => act(async () => (root.unmount(), mount.remove())) };
}
const press = (mount: HTMLElement, init: Partial<Parameters<typeof keyed>[0]>, target: Element = mount) => {
  const event = { nativeEvent: key({ target, ...init }), currentTarget: mount, target, preventDefault() {} } as unknown as KeyboardEvent<HTMLElement>;
  return act(async () => void panelKeys({} as never)(event));
};
const cmd = mac() ? { metaKey: true } : { ctrlKey: true };

test("a card with no declared options: Allow and Deny show their keys, and ⌘⌥Z presses Deny", async () => {
  const card = await draw({ id: "a", prompt: "Run it?" });
  const buttons = [...card.mount.querySelectorAll("button")];
  expect(buttons.map((one) => [one.textContent, one.dataset.answer, one.dataset.tip, one.dataset.tipKeys])).toEqual([
    ["Deny", "reject_once", "Deny", "⌘ ⌥ Z"],
    ["Allow", "allow_once", "Allow", "⌘ Y"],
  ]);
  await press(card.mount, { ...cmd, altKey: true, code: "KeyZ", key: "z" });
  expect(card.answered).toEqual([{ approved: false }]);
  await card.done();
});

test("a card's declared options: each key presses the button of its kind, reject_always has none", async () => {
  const options = [
    { id: "o", kind: "allow-once", label: "Allow" },
    { id: "al", kind: "allow-always", label: "Always allow" },
    { id: "r", kind: "reject-once", label: "Reject" },
    { id: "ra", kind: "reject-always", label: "Always reject" },
  ];
  const card = await draw({ id: "b", prompt: "Run it?", options });
  const keys = [...card.mount.querySelectorAll("button")].map((one) => [one.dataset.answer, one.dataset.tip, one.dataset.tipKeys ?? null]);
  expect(keys).toEqual([
    ["reject_once", "Reject", "⌘ ⌥ Z"],
    ["reject_always", "Always reject", null],
    ["allow_once", "Allow", "⌘ Y"],
    ["allow_always", "Always allow", "⌘ ⌥ Y"],
  ]);
  await press(card.mount, { ...cmd, altKey: true });
  expect(card.answered).toEqual([{ optionId: "al" }]);
  await card.done();
});

test("off a Mac, Ctrl+Y from the composer's textarea presses no card button", async () => {
  const card = await draw({ id: "c", prompt: "Run it?" });
  const field = card.mount.appendChild(document.createElement("textarea"));
  Object.defineProperty(navigator, "platform", { value: "Win32", configurable: true });
  try {
    await press(card.mount, { ctrlKey: true }, field);
  } finally {
    delete (navigator as { platform?: string }).platform;
  }
  expect(card.answered).toEqual([]);
  await card.done();
});

test("with two cards waiting a key answers only the focused one, and from outside both answers none", async () => {
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const answered: [string, unknown][] = [];
  const card = (id: string) => (
    <ToolFallbackApproval
      approval={{ id, prompt: "Run it?" } as never}
      status={{ type: "requires-action", reason: "interrupt" }}
      respondToApproval={async (answer) => void answered.push([id, answer])}
    />
  );
  await act(async () =>
    root.render(
      <>
        {card("first")}
        {card("second")}
      </>,
    ),
  );
  await press(mount, cmd);
  expect(answered).toEqual([]);
  const second = mount.querySelectorAll('[data-slot="tool-fallback-approval"]')[1]!;
  await press(mount, cmd, second);
  expect(answered).toEqual([["second", { approved: true }]]);
  await act(async () => (root.unmount(), mount.remove()));
});
