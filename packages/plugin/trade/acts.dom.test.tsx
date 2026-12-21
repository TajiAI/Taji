// A refused act is said on the host's note unless whoever sent it hears the answer.
import { beforeEach, expect, test } from "bun:test";
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { turn } from "@taji/kit/test/until";

registerDom();
let status = 409;
globalThis.fetch = (async () => Response.json({ error: "held", reason: "The alert is gone" }, { status })) as unknown as typeof fetch;
const { act } = await import("react");
const { sayNote, sayRefused, useUndoNote } = await import("../ui/undo");
const { bindShell } = await import("../ui/shell");
// As `Shell` binds it.
bindShell({ say: (note) => sayRefused({ error: note }) });
const { send } = await import("./acts");

const Note = () => {
  const note = useUndoNote();
  return note?.refused ?? note?.text;
};
let host: HTMLElement;
beforeEach(async () => {
  status = 409;
  sayNote("before");
  host = await mountIn(<Note />);
});
/** `run`, then past the answer and what it wakes. */
const answered = (run: () => void) =>
  act(async () => {
    run();
    for (let i = 0; i < 4; i++) await turn();
  });
const patched = { path: "desk/d/watches/edit", body: {}, patches: [] };

test("a refused act nobody listens to is said: patched, bare, or an order's", async () => {
  for (const post of [patched, { path: "desk/d/x", body: {} }, { path: "trading/a/orders/1/cancel", body: {}, account: "a" }]) {
    await act(async () => sayNote("before"));
    await answered(() => void send(post));
    expect(host.textContent).toBe("held: The alert is gone");
  }
});

test("a caller that hears the answer says its own words: awaited, chained or held first, the note stands", async () => {
  expect((await send(patched)).status).toBe(409);
  await send(patched).then((answer) => expect(answer.status).toBe(409));
  await answered(() => void Promise.all([send(patched)]));
  expect(host.textContent).toBe("before");
});

test("an act the kernel took says nothing", async () => {
  status = 200;
  await answered(() => void send(patched));
  expect(host.textContent).toBe("before");
});
