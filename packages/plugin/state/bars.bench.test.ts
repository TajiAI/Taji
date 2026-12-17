// `bars.bench.ts` in Bun (JSC), skipped unless `TAJI_BENCH=1`: `TAJI_BENCH=1 bun test --parallel state/bars.bench.test.ts`
// prints its ms p50/p95. The window runs V8: `bun run state/bars.bench.chrome.ts` is the same bench in Chrome.
import { expect, test } from "bun:test";
import { benchBars } from "./bars.bench";

test.skipIf(process.env.TAJI_BENCH !== "1")("a 4,096-row history frame and a 30,000-row load through onRows", async () => {
  const result = await benchBars();
  console.log(JSON.stringify(result));
  expect(result.held).toBeGreaterThan(0);
});
