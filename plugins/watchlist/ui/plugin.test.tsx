import { expect, test } from "bun:test";
import plugin from "./plugin";

test("the watchlist plugin contributes its panes and one command", () => {
  expect(plugin.panes?.map((one) => one.kind)).toEqual(["watchlist", "details", "notes"]);
  expect(Object.keys(plugin.commands ?? {})).toEqual(["watchlist.openNotes@1"]);
});
