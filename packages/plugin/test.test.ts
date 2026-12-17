// `@taji/plugin/test`'s framed mode refuses what a frame refuses; outside it the same verb is sent.
import { afterEach, expect, test } from "bun:test";
import { verb } from "./index";
import { framed } from "./test";

const real = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = real;
});

const grant = { name: "Screener", verbs: ["screener/scan"], claims: ["screener"], reads: [], offer: { id: "screener", panes: ["screener"], items: [] }, trades: false };

test("a draft's place is refused scope in framed mode and sent in window mode", async () => {
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => {
    posts.push(String(url).replace("/verb/", ""));
    return Response.json({}, { status: 202 });
  }) as typeof fetch;
  await framed({ plugin: "screener", chart: "desk/d/chart/1", grant }, async () => {
    for (const path of ["trading/a/draft/place", "echo/say"]) {
      const answer = await verb(path, {});
      expect([path, answer.status, (answer.body as { error: string }).error]).toEqual([path, 403, "scope"]);
    }
    expect((await verb("desk/d/chart/1/set_symbol", {})).status).toBe(202);
    expect((await verb("screener/scan", {})).status).toBe(202);
  });
  expect(posts).toEqual(["desk/d/chart/1/set_symbol", "screener/scan"]);
  expect((await verb("trading/a/draft/place", {})).status).toBe(202);
  expect(posts).toEqual(["desk/d/chart/1/set_symbol", "screener/scan", "trading/a/draft/place"]);
});
