// `pnpm lint`: Biome's hook and import-cycle rules, each a warning per file held to `lint-baseline.json`, so a count
// only falls. A file over its count is a new violation; under it, lower the baseline in the same change (`--write`).
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const BASELINE = new URL("./lint-baseline.json", import.meta.url);
const run = spawnSync("pnpm", ["exec", "biome", "lint", "--reporter=json", "--max-diagnostics=100000"], { encoding: "utf8", maxBuffer: 1 << 28 });
if (!run.stdout) {
  process.stderr.write(run.stderr);
  process.exit(1);
}
const found = {};
for (const { category, severity, location } of JSON.parse(run.stdout).diagnostics) {
  const key = `${category.replace("lint/", "")} ${location.path}`;
  if (severity === "error") {
    process.stderr.write(`${key} is an error\n`);
    process.exitCode = 1;
  } else found[key] = (found[key] ?? 0) + 1;
}
if (process.argv.includes("--write")) {
  writeFileSync(BASELINE, `${JSON.stringify(Object.fromEntries(Object.entries(found).sort()), null, 2)}\n`);
  process.exit(process.exitCode ?? 0);
}
const held = JSON.parse(readFileSync(BASELINE, "utf8"));
for (const key of new Set([...Object.keys(found), ...Object.keys(held)])) {
  const [now, was] = [found[key] ?? 0, held[key] ?? 0];
  if (now === was) continue;
  process.stderr.write(`${key}: ${now}, baseline ${was}${now < was ? " (lower the baseline: pnpm lint --write)" : ""}\n`);
  process.exitCode = 1;
}
