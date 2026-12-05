import { expect, test } from "bun:test";
import { withPending } from "./pending.fake";
import { queryClient } from "./store";
import { displayTzPost, setDisplayTz, wallUtc } from "./zone";

test("the clock's pick posts ui/display_tz", () => {
  expect(displayTzPost("Asia/Tokyo")).toEqual({ path: "ui/display_tz", body: { display_tz: "Asia/Tokyo" } });
});

test("setDisplayTz shows the zone before the kernel answers, and a refusal restores it", async () => {
  const zone = () => (queryClient.getQueryData(["read", "ui"]) as { display_tz: string }).display_tz;
  await withPending(async (answer) => {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "ui"], { display_tz: "UTC" });
      const post = setDisplayTz("Asia/Tokyo");
      expect(zone()).toBe("Asia/Tokyo");
      await answer(status);
      await post;
      expect(zone()).toBe(status === 200 ? "Asia/Tokyo" : "UTC");
    }
  });
});

test("wallUtc resolves a DST day's wall time, a skipped time after the gap and a repeated one first", () => {
  const ny = "America/New_York";
  const utc = (...p: [number, number, number, number, number]) => Date.UTC(...p) / 1000;
  expect(wallUtc(ny, 2026, 3, 8, 4, 0)).toBe(utc(2026, 2, 8, 8, 0));
  expect(wallUtc(ny, 2026, 3, 8, 2, 30)).toBe(utc(2026, 2, 8, 7, 30));
  expect(wallUtc(ny, 2026, 11, 1, 3, 0)).toBe(utc(2026, 10, 1, 8, 0));
  expect(wallUtc(ny, 2026, 11, 1, 1, 30)).toBe(utc(2026, 10, 1, 5, 30));
});
