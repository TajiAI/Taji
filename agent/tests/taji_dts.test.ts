import { expect, test } from "bun:test";

test("the function-form data argument is typed as the resolved params the runtime passes", () => {
  const tsc = Bun.spawnSync(["bunx", "tsc", "-p", "tests/dts"], { cwd: `${import.meta.dir}/..` });
  expect(tsc.stdout.toString()).toBe("");
  expect(tsc.exitCode).toBe(0);
});
