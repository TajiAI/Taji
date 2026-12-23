import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Refused } from "@taji/plugin";
import Notes from "./Notes";

const NOTES = ["read", "desk/d/notes"];
const WATCHES = ["read", "desk/d/watches"];

/** A read that answered once and whose reread then failed: the answer held beside the error. */
class Held {
  constructor(
    readonly data: unknown,
    readonly error: Error,
  ) {}
}

/** A read answered (a value), refused (an Error) or not yet (undefined: pending). */
function seed(client: QueryClient, key: unknown[], answer: unknown) {
  if (answer instanceof Held) client.getQueryCache().build(client, { queryKey: key }).setState({ status: "error", data: answer.data, dataUpdatedAt: 1, error: answer.error, errorUpdatedAt: 2 });
  else if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: key }).setState({ status: "error", error: answer, errorUpdatedAt: 1 });
  else if (answer !== undefined) client.setQueryData(key, answer);
}

/** The Notes panel over a kernel whose notes and watches stand as given. */
function shown(notes?: unknown, watches?: unknown) {
  // A server render runs no effect, so an unseeded key is never fetched and stays pending; a refusal is not retried on mount.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  seed(client, NOTES, notes);
  seed(client, WATCHES, watches);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Notes deskId="d" chart={null} />
    </QueryClientProvider>,
  );
}

/** The pending frame: the panel's whole box under its head, wordless, as the empty and refused states fill it. */
const FRAME = '<div class="notes-frame" data-eid="notes" data-pending="true"></div>';
const WATCH = { id: "w1", symbol: "equity:AAPL", when: "above", price: 186, upper: null, trigger: "once", expires_utc: null, message: "", name: null, state: "active", added_utc: 1790697600, fires: [], fired: null, spot: 185.22, source: "alpaca", refused: null };

test("while the notes are read the panel is its frame with no days, filling its box, never No notes yet", () => {
  expect(shown()).toBe(FRAME);
  // Notes answered empty but the watches still read: not yet empty.
  expect(shown([])).toBe(FRAME);
  // Notes answered beside watches still read: the days draw, no pending frame.
  expect(shown([{ at_utc: 1790697600, author: "claude-code", text: "Opening range set" }])).not.toContain("data-pending");
});

test("watches answered while the notes are still read draw over the frame: each part on its own read", () => {
  const markup = shown(undefined, [WATCH]);
  expect(markup).toContain('data-pending="true"');
  expect(markup).toContain('data-eid="notes.watches"');
  expect(markup).not.toContain("No notes yet");
});

test("a refused notes read says the kernel's words, not a frame forever", () => {
  const markup = shown(new Refused("desk/d/notes", 404, { error: "no_desk", reason: "desk d is gone" }), []);
  expect(markup).toContain("Desk d is gone");
  expect(markup).not.toContain("No notes yet");
});

test("No notes yet once the notes and the watches answered empty", () => {
  expect(shown([], [])).toContain("No notes yet");
  expect(shown([], [])).not.toContain("notes/add");
});

test("answered notes draw their days", () => {
  const markup = shown([{ at_utc: 1790697600, author: "claude-code", text: "Opening range set" }], []);
  expect(markup).toContain("Opening range set");
  expect(markup).toContain("notes-day");
  expect(markup).not.toContain("No notes yet");
});

test("a failed reread over held notes keeps them, never its refusal", () => {
  const markup = shown(new Held([{ at_utc: 1790697600, author: "claude-code", text: "Opening range set" }], new Refused("desk/d/notes", 503, { error: "busy", reason: "the store is busy" })), []);
  expect(markup).toContain("Opening range set");
  expect(markup).not.toContain("The store is busy");
});

test("no notes and a refused watches read says the refusal, never No notes yet", () => {
  const markup = shown([], new Refused("desk/d/watches", 404, { error: "no_desk", reason: "desk d is gone" }));
  expect(markup).toContain("Desk d is gone");
  expect(markup).not.toContain("No notes yet");
});
