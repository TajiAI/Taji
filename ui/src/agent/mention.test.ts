import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { dataAnswer, live, sent } from "@taji/plugin/test";
import { mentionables, selectionMention } from "./composer";
import { mentionText } from "./Chat";

test("a watchlist symbol's mention resolves on the kernel's details read", async () => {
  const [item] = mentionables("d1", undefined, { rows: [{ symbol: "equity:BRK.B", class: "equity" }] });
  const path = (item!.metadata as { path: string }).path;
  const said = mentionText(path);
  await until(() => sent.some((one) => one.type === "get"));
  const get = sent.find((one) => one.type === "get")!;
  expect([get.product, get.query]).toEqual(["details", "symbols=equity%3ABRK.B"]);
  // The kernel answers details as Arrow: one flat row, decimals exact text.
  const answer = dataAnswer("get/details", { rows: [{ symbol: "BRK.B", knowable_utc: 1_791_469_800, name: "Berkshire Hathaway Inc.", market_cap: "1050000000000.5" }] }, new URLSearchParams())!;
  live().frame({ type: "rows", id: get.id, cursor: null }, new Uint8Array(await answer.arrayBuffer()));
  expect(JSON.parse(await said)).toMatchObject({ symbol: "BRK.B", knowable_utc: 1_791_469_800, name: "Berkshire Hathaway Inc.", market_cap: "1050000000000.5", pe: null });
});

test("a drawing's selection chip is named by its tool, not its kind", () => {
  const ray = { id: "o1", kind: "drawing", body: { primitive: { kind: "drawing", payload: { tool: "horizontal_ray", points: [{ price: 412.3 }] } } } };
  expect(selectionMention("d", 1, [ray]).name).toBe("Selected horizontal ray");
  expect(selectionMention("d", 1, [{ ...ray, body: { primitive: { kind: "drawing", payload: { tool: "date_range" } } } }]).name).toBe("Selected date range");
  expect(selectionMention("d", 1, [{ id: "o2", kind: "drawing", body: null }]).name).toBe("Selected drawing");
});
