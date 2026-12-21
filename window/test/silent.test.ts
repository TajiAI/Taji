import { expect, test } from "bun:test";
import { Interrupted, NotListening } from "../../agent/src/mcp/wire";
import { bootedPid, watchAnswers } from "../src/silent";

/** The asks `answers` got through before `silent` ran, which ends the watch; `answers` ends it too. */
async function asked(answers: ("ok" | "none" | "refused")[]) {
  let at = 0;
  let offered = 0;
  const ask = async () => {
    const one = answers[at++];
    if (one === "none") throw new Interrupted("no answer");
    if (one === "refused") throw new NotListening("refused");
  };
  const silent = async () => {
    offered = at;
    throw new Error("offered");
  };
  await Promise.race([watchAnswers(ask, silent, 1).catch(() => {}), (async () => { while (at < answers.length) await Bun.sleep(1); })()]);
  return offered;
}

test("three asks unanswered in a row offer the Restart; an answer between, or a refused connect, starts the count again", async () => {
  expect(await asked(["none", "none", "none", "ok"])).toBe(3);
  expect(await asked(["none", "none", "ok", "none", "none", "ok"])).toBe(0);
  expect(await asked(["none", "none", "refused", "none", "none", "none", "ok"])).toBe(6);
});

test("the kernel's process is the newest boot line's", () => {
  const line = (pid: number) => `[x INFO  taji::kernel] taji 0.4.0 macos/aarch64 booted pid=${pid} (RUST_LOG=<unset>)\n`;
  expect(bootedPid(line(11) + "[x INFO  taji::exit_trace] taji pid=11 exiting: ui/quit\n" + line(12))).toBe(12);
  expect(bootedPid("nothing")).toBeUndefined();
});
