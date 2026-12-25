import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, test } from "bun:test";

registerDom("http://localhost/app/");

const posted: { key: string; value: unknown; keepalive: boolean }[] = [];
const fake = (async (url: string, init?: RequestInit) => {
  if (String(url).endsWith("/verb/ui/settings/set")) posted.push({ ...JSON.parse(String(init!.body)), keepalive: init?.keepalive === true });
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

const { keep } = await import("@taji/plugin");
const { draftOf, flushDrafts, keepDraft, leaveBack, onDrafts, takeBack } = await import("./drafts");

const chip = { uri: "taji://desk/a/pane/1", name: "AAPL chart", path: "desk/a/pane/1" };
beforeEach(() => jest.useFakeTimers());

afterEach(() => {
  jest.useRealTimers();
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

test("a draft is kept 300 ms after its last change, an empty one as null", () => {
  keepDraft("a", { text: "Where" });
  jest.advanceTimersByTime(200);
  keepDraft("a", { chips: [chip] });
  jest.advanceTimersByTime(200);
  expect(posted).toEqual([]);
  jest.advanceTimersByTime(150);
  expect(posted).toEqual([{ key: "taji.agent.draft.a", value: { text: "Where", chips: [chip] }, keepalive: false }]);
  expect(draftOf("a")).toEqual({ text: "Where", chips: [chip] });

  keepDraft("a", { text: "", chips: [] });
  flushDrafts();
  expect(posted.at(-1)).toEqual({ key: "taji.agent.draft.a", value: null, keepalive: false });
  expect(draftOf("a")).toBe(draftOf(null));
});

test("pagehide posts the waiting drafts so they outlive the page", () => {
  keepDraft("a", { text: "Leaving" });
  dispatchEvent(new Event("pagehide"));
  expect(posted).toEqual([{ key: "taji.agent.draft.a", value: { text: "Leaving", chips: [] }, keepalive: true }]);
  jest.advanceTimersByTime(350);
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

test("what is left for a desk goes after its draft's words, the rest taken once and whole, two of them together", () => {
  const [one, two] = [new File(["1"], "one.png"), new File(["2"], "two.png")];
  keepDraft("a", { text: "Mine" });
  leaveBack("a", { text: "Where is support?", quote: { text: "185", messageId: "m1" }, files: [one], line: "Refused" });
  leaveBack("a", { text: "And QQQ?", files: [two] });
  expect(draftOf("a").text).toBe("Mine\nWhere is support?\nAnd QQQ?");
  expect(takeBack("b")).toBeUndefined();
  expect(takeBack("a")).toEqual({ quote: { text: "185", messageId: "m1" }, files: [one, two], line: "Refused" });
  expect(takeBack("a")).toBeUndefined();
});
