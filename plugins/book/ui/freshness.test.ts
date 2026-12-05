import { expect, test } from "bun:test";
import { freshness, worst } from "./freshness";

const ZONE = "America/New_York";
// 2026-10-05 14:00:00 UTC is 10:00 AM in New York.
const NOW = Date.parse("2026-10-05T14:00:00Z");
const none = { as_of: null, paused_until: null, refresh_failed: null };

test("a failed refresh wins over a pause and an as-of", () => {
  const a = {
    as_of: "2026-10-05T13:59:30Z",
    paused_until: "2026-10-05T14:05:00Z",
    refresh_failed: { at: "2026-10-05T13:45:00Z", why: "venue down" },
  };
  expect(freshness(a, NOW, ZONE)).toEqual({ text: "Not refreshed since 9:45 AM · venue down", tone: "warn" });
});

test("a pause still ahead is a warning; one passed is not", () => {
  const paused = { ...none, as_of: "2026-10-05T13:59:30Z", paused_until: "2026-10-05T14:05:00Z" };
  expect(freshness(paused, NOW, ZONE)).toEqual({ text: "Venue paused until 10:05 AM", tone: "warn" });
  expect(freshness({ ...paused, paused_until: "2026-10-05T13:58:00Z" }, NOW, ZONE)).toEqual({ text: "As of 9:59 AM", tone: "quiet" });
});

test("an as-of older than 120 s is a warning", () => {
  expect(freshness({ ...none, as_of: "2026-10-05T13:57:59Z" }, NOW, ZONE)).toEqual({ text: "As of 9:57 AM", tone: "warn" });
});

test("a fresh as-of is quiet", () => {
  expect(freshness({ ...none, as_of: "2026-10-05T13:58:00Z" }, NOW, ZONE)).toEqual({ text: "As of 9:58 AM", tone: "quiet" });
});

test("nothing read yet says nothing", () => {
  expect(freshness(none, NOW, ZONE)).toBeNull();
});

test("All shows the worst: a warn beats a quiet", () => {
  const quiet = { text: "As of 9:58 AM", tone: "quiet" } as const;
  const warn = { text: "Venue paused until 10:05 AM", tone: "warn" } as const;
  expect(worst([quiet, null, warn])).toEqual(warn);
  expect(worst([null, quiet])).toEqual(quiet);
  expect(worst([null])).toBeNull();
});
