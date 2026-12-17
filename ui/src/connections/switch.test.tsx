import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import { QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { type LinkNode, setting } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import Switch from "@taji/kit/ui/Switch";
import { dataOn } from "./model";
import { switchData } from "./Provider";

// A kernel behind `fetch` whose `ui/settings/set` answers only when the test says.
let posts: { body: unknown; answer: () => void }[] = [];
const real = globalThis.fetch;
beforeAll(
  () =>
    void (globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) !== "/verb/ui/settings/set") return Response.json({});
      return new Promise<Response>((done) => posts.push({ body: JSON.parse(String(init?.body)), answer: () => done(Response.json({})) }));
    }) as typeof fetch),
);
afterAll(() => void (globalThis.fetch = real));

const linkOf = (data: object) => ({ data, accounts: [], venues: {}, vault: { state: "unlocked" } }) as unknown as LinkNode;
beforeEach(() => {
  posts = [];
  queryClient.clear();
  queryClient.setQueryData(["read", "link"], linkOf({ databento: { enabled: true, tier: "plan", expired: false } }));
});
const link = () => queryClient.getQueryData<LinkNode>(["read", "link"]);
/** Answers each post as it arrives, until every call in `calls` has settled. */
const answerAll = async (...calls: Promise<unknown>[]) => {
  let settled = false;
  void Promise.allSettled(calls).then(() => (settled = true));
  while (!settled) {
    posts.forEach((one) => one.answer());
    await new Promise((turn) => setTimeout(turn, 0));
  }
};

/** The switch as the page draws it, off the cached `link`. */
const shown = (key: string) =>
  renderToStaticMarkup(
    <QueryClientProvider client={queryClient}>
      <Switch on={dataOn(link(), key)} label={`Use ${key}`} eid={`prov.${key}.link`} onValueChange={() => {}} />
    </QueryClientProvider>,
  );

test("the switch posts data.<provider> with the value it switches to, one post each, in order", async () => {
  await answerAll(switchData("yahoo", false, true), switchData("alpaca", true, true));
  expect(posts.map((one) => one.body)).toEqual([
    { key: "data.yahoo", value: false },
    { key: "data.alpaca", value: true },
  ]);
});

test("a switch shows off at once, before the kernel answers, and the settings map holds it", async () => {
  expect(shown("databento")).toContain('aria-checked="true"');
  const done = switchData("databento", false, true);
  expect(dataOn(link(), "databento")).toBe(false);
  expect(shown("databento")).toContain('aria-checked="false"');
  expect(setting("data.databento", true)).toBe(false);
  expect(link()?.data.databento).toEqual({ enabled: false, tier: "plan", expired: false });
  await answerAll(done);
  expect((await done).status).toBe(200);
  expect(dataOn(link(), "databento")).toBe(false);
});

test("an unlinked provider with no entry leaves link as framed: the kernel writes enabled false only for a linked one", async () => {
  const before = link();
  const massive = switchData("massive", false, false);
  expect(link()).toBe(before);
  const yahoo = switchData("yahoo", false, true);
  expect(dataOn(link(), "yahoo")).toBe(false);
  await answerAll(massive, yahoo);
});

test("a provider's data is on unless the link says enabled false", () => {
  expect(dataOn(undefined, "yahoo")).toBe(true);
  expect(dataOn(linkOf({ databento: null }), "yahoo")).toBe(true);
  expect(dataOn(linkOf({ yahoo: { enabled: true } }), "yahoo")).toBe(true);
  expect(dataOn(linkOf({ yahoo: { enabled: false } }), "yahoo")).toBe(false);
});
