// Writes absorption.json: chapter 6's tape through `taji-orderflow`'s own `studies::Absorption` (its `absorb` example), the marks
// the scene serves. Run from `ui/`: `bun run mock/app/site/absorption.ts`; `tape` is the sha256 of the stdin text, the stale check.
import { createHash } from "node:crypto";
import { dayPrints } from "../site";
import { AT, climbed } from "../siteTrade";

const WORDS = { window_s: 5, min_volume: 700 };

/** The example's stdin: the words and chapter 6's prints to its clock, each price as decimal text. */
export const tape = (): string =>
  JSON.stringify({ ...WORDS, prints: dayPrints(climbed(), AT).map(({ ts_ms, price, size, side }) => ({ ts_ms, price: price.toFixed(2), size, side })) });

if (import.meta.main) {
  const text = tape();
  const run = Bun.spawnSync(["cargo", "run", "--quiet", "--locked", "--manifest-path", new URL("../../../../plugins/taji-orderflow/Cargo.toml", import.meta.url).pathname, "--example", "absorb"], {
    stdin: new TextEncoder().encode(text),
    stderr: "inherit",
  });
  if (run.exitCode !== 0) process.exit(run.exitCode ?? 1);
  const rows = (JSON.parse(run.stdout.toString()) as Record<string, unknown>[]).map((row) => ({ ...row, price: Number(row.price) }));
  const out = { tape: createHash("sha256").update(text).digest("hex"), ...WORDS, rows };
  await Bun.write(new URL("./absorption.json", import.meta.url), `${JSON.stringify(out, null, 2)}\n`);
}
