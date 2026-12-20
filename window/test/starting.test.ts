import { expect, test } from "bun:test";
import { startingHtml, stepOf } from "../src/starting";

const at = (iso: string) => Date.parse(iso);
const LOG = `[2026-12-18T01:18:20Z INFO  taji::boot] starting the trading core
[2026-12-18T01:18:20Z INFO  taji::exit_trace] taji pid=11 exiting: ui/quit
[2026-12-18T01:18:29Z INFO  taji::kernel] taji 0.4.0 windows/x86_64 booted pid=12 (RUST_LOG=<unset>)
[2026-12-18T01:18:29Z INFO  taji::boot] laying Taji's files
[2026-12-18T01:18:31Z INFO  taji::boot] starting plugins 1 of 12
[2026-12-18T01:18:33Z INFO  taji::kernel] plugin yahoo: admitted, appcontainer
[2026-12-18T01:18:33Z INFO  taji::boot] starting plugins 2 of 12
[2026-12-18T01:18:34Z INFO  taji_trading::root] boot stage hub in 0 ms
`;

test("the step is the newest boot line since the wait began; another target's line is no step", () => {
  expect(stepOf(LOG, at("2026-12-18T01:18:25Z"))).toBe("starting plugins 2 of 12");
  expect(stepOf(LOG.split("\n").slice(0, 5).join("\n"), at("2026-12-18T01:18:25Z"))).toBe("starting plugins 1 of 12");
});

test("a step logged before the wait began is a run before this one: none", () => {
  expect(stepOf(LOG.split("\n").slice(0, 3).join("\n"), at("2026-12-18T01:18:25Z"))).toBeUndefined();
  expect(stepOf(LOG, at("2026-12-18T01:18:40Z"))).toBeUndefined();
  expect(stepOf("", 0)).toBeUndefined();
});

test("a step in the wait's own second counts: the log stamps whole seconds", () => {
  expect(stepOf(LOG, at("2026-12-18T01:18:33.900Z"))).toBe("starting plugins 2 of 12");
});

test("the page says the step as a sentence, and where the log is once late", () => {
  expect(startingHtml(undefined, false, "/s/taji.log")).toContain(">Starting Taji…<");
  expect(startingHtml("starting plugins 2 of 12", false, "/s/taji.log")).toContain(">Starting plugins 2 of 12…<");
  expect(startingHtml("laying Taji's files", false, "/s/taji.log")).not.toContain("taking longer");
  const late = startingHtml("laying Taji's files", true, "C:\\Users\\n<a>\\taji.log");
  expect(late).toContain("This is taking longer than usual. Taji's log is C:\\Users\\n&lt;a>\\taji.log");
});
