import { queryClient } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { withPending } from "@taji/plugin/test";
import { layoutsAct } from "./LayoutTabs";
import type { LayoutRow } from "@taji/kit/shell/layout";

const row = (id: number, active = false, name = `L${id}`): LayoutRow => ({ id, name, active, symbol: "equity:SPY", timeframe: "D", panes: [] });

test("layoutsAct changes the rows in the cache before the kernel answers, and a refusal restores them", async () => {
  const rows = () => queryClient.getQueryData(["read", "desk/d/layouts"]) as LayoutRow[];
  const cases = [
    { name: "pick" as const, body: { id: 2 }, now: [row(1), row(2, true)] },
    { name: "rename" as const, body: { id: 1, name: "Swing" }, now: [row(1, true, "Swing"), row(2)] },
    { name: "remove" as const, body: { id: 2 }, now: [row(1, true)] },
  ];
  await withPending(async (answer) => {
    for (const { name, body, now } of cases) {
      for (const status of [200, 409]) {
        queryClient.setQueryData(["read", "desk/d/layouts"], [row(1, true), row(2)]);
        const post = layoutsAct("d", name, body);
        expect(rows()).toEqual(now);
        await answer(status);
        await post;
        expect(rows()).toEqual(status === 200 ? now : [row(1, true), row(2)]);
      }
    }
  });
});
