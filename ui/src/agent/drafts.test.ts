import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");

const posted: { key: string; value: unknown; keepalive: boolean }[] = [];
const fake = (async (url: string, init?: RequestInit) => {
  if (String(url).endsWith("/verb/ui/settings/set")) posted.push({ ...JSON.parse(String(init!.body)), keepalive: init?.keepalive === true });
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

const { keep } = await import("@taji/plugin");
const { draftOf, flushDrafts, keepDraft, onDrafts } = await import("./drafts");

const chip = { uri: "taji://desk/a/pane/1", name: "AAPL chart", path: "desk/a/pane/1" };
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

afterEach(() => {
  flushDrafts();
  keep("taji.agent.draft.a", null);
  posted.length = 0;
});

test("a desk with no draft, and no desk, read one constant empty draft; a typed one keeps its reference", () => {
  expect(draftOf("a")).toEqual({ text: "", chips: [] });
  expect(draftOf("a")).toBe(draftOf(null));
  keepDraft("a", { text: "Where is support?" });
  expect(draftOf("a")).toBe(draftOf("a"));
  expect(draftOf("a")).toEqual({ text: "Where is support?", chips: [] });
});

test("a draft is kept 300 ms after its last change, an empty one as null", async () => {
  keepDraft("a", { text: "Where" });
  await wait(200);
  keepDraft("a", { chips: [chip] });
  await wait(200);
  expect(posted).toEqual([]);
  await wait(150);
  expect(posted).toEqual([{ key: "taji.agent.draft.a", value: { text: "Where", chips: [chip] }, keepalive: false }]);
  expect(draftOf("a")).toEqual({ text: "Where", chips: [chip] });

  keepDraft("a", { text: "", chips: [] });
  flushDrafts();
  expect(posted.at(-1)).toEqual({ key: "taji.agent.draft.a", value: null, keepalive: false });
  expect(draftOf("a")).toBe(draftOf(null));
});

test("pagehide posts the waiting drafts so they outlive the page", async () => {
  keepDraft("a", { text: "Leaving" });
  dispatchEvent(new Event("pagehide"));
  await wait(0);
  expect(posted).toEqual([{ key: "taji.agent.draft.a", value: { text: "Leaving", chips: [] }, keepalive: true }]);
  await wait(350);
  expect(posted).toHaveLength(1);
});

test("onDrafts wakes on this page's change and on another page's keep", () => {
  let woken = 0;
  const off = onDrafts(() => woken++);
  keepDraft("a", { text: "Mine" });
  expect(woken).toBe(1);
  keep("taji.agent.draft.a", { text: "Theirs", chips: [] });
  expect(woken).toBe(2);
  off();
  keepDraft("a", { text: "Again" });
  expect(woken).toBe(2);
});
