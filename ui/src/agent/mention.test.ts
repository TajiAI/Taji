import { expect, test } from "bun:test";
import { dataAnswer, live, sent } from "@taji/plugin/test";
import { mentionables } from "./composer";
import { mentionText } from "./Chat";

test("a watchlist symbol's mention resolves on the kernel's details read", async () => {
  const [item] = mentionables("d1", undefined, { rows: [{ symbol: "equity:BRK.B", class: "equity" }] });
  const path = (item!.metadata as { path: string }).path;
  const said = mentionText(path);
  await new Promise((wake) => setTimeout(wake, 0));
  const get = sent.find((one) => one.type === "get")!;
  expect([get.product, get.query]).toEqual(["details", "symbols=equity%3ABRK.B"]);
  // The kernel answers details as Arrow: one flat row, decimals exact text.
  const answer = dataAnswer("get/details", { rows: [{ symbol: "BRK.B", knowable_utc: 1_791_469_800, name: "Berkshire Hathaway Inc.", market_cap: "1050000000000.5" }] }, new URLSearchParams())!;
  live().frame({ type: "rows", id: get.id, cursor: null }, new Uint8Array(await answer.arrayBuffer()));
  expect(JSON.parse(await said)).toMatchObject({ symbol: "BRK.B", knowable_utc: 1_791_469_800, name: "Berkshire Hathaway Inc.", market_cap: "1050000000000.5", pe: null });
});
