import { expect, test } from "bun:test";
import { queryClient } from "../state/store";
import { withPending } from "../test";
import { switchDesk } from "./acts";

test("switchDesk moves the active desk in the cache before the kernel answers, and a refusal restores it", async () => {
  await withPending(async (answer) => {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "desks"], [
        { id: "a", name: "A", active: true, notes: 0 },
        { id: "b", name: "B", active: false, notes: 0 },
      ]);
      const post = switchDesk("b");
      const active = () => (queryClient.getQueryData(["read", "desks"]) as { id: string; active: boolean }[]).find((row) => row.active)?.id;
      expect(active()).toBe("b");
      await answer(status);
      await post;
      expect(active()).toBe(status === 200 ? "b" : "a");
    }
  });
});
