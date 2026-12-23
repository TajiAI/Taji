// A refused act is said once: on the host's note, or by a caller that says it words its own.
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

test("a refused act is said, its answer awaited, chained or dropped: patched, bare, or an order's", async () => {
  for (const post of [patched, { path: "desk/d/x", body: {} }, { path: "trading/a/orders/1/cancel", body: {}, account: "a" }])
    for (const run of [() => void send(post), async () => void (await send(post)), () => void send(post).then(() => {}), () => void Promise.all([send(post)])]) {
      await act(async () => sayNote("before"));
      await answered(run);
      expect(host.textContent).toBe("held: The alert is gone");
    }
});

test("a caller that words the refusal itself says so: it has the answer and the note stands", async () => {
  await answered(async () => expect((await send(patched, { worded: true })).status).toBe(409));
  expect(host.textContent).toBe("before");
});

test("an act the kernel took says nothing", async () => {
  // An order act's is a 202.
  for (status of [200, 202]) {
    await answered(() => void send(patched));
    expect(host.textContent).toBe("before");
  }
});
