import { queryClient } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { removeAll, setRemovable } from "./removable";

test("the strip's Remove takes each drawing off the chart's list before its post is answered, and posts the indicators after", async () => {
  const chart = "desk/D/chart/1";
  queryClient.setQueryData(["read", `${chart}/objects`], [{ id: "a" }, { id: "b" }, { id: "locked" }]);
  const posts: { path: string; answer: () => void }[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input).startsWith("/verb/")
      ? new Promise<Response>((done) => posts.push({ path: String(input), answer: () => done(Response.json({ node: chart })) }))
      : Response.json({ error: "no_node" }, { status: 404 })) as typeof fetch;
  try {
    setRemovable({ chart, drawings: ["a", "b", "locked"], indicators: ["rsi"] });
    const removed = removeAll(true, true, new Set(["locked"]));
    const posted = () => until(() => posts.length > 0);
    await posted();
    expect(posts.map((one) => one.path)).toEqual([`/verb/${chart}/delete_object`]);
    expect(queryClient.getQueryData(["read", `${chart}/objects`])).toEqual([{ id: "b" }, { id: "locked" }]);
    for (let round = 0; round < 3; round += 1) {
      posts.shift()!.answer();
      if (round < 2) await posted();
    }
    await removed;
    expect(queryClient.getQueryData(["read", `${chart}/objects`])).toEqual([{ id: "locked" }]);
  } finally {
    globalThis.fetch = real;
    setRemovable(null);
    queryClient.clear();
  }
});
