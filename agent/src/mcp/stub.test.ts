import { afterAll, expect, test } from "bun:test";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { compiled, publish, stub, unstub } from "./stub";

const dir = mkdtempSync(join(tmpdir(), "taji-stub-"));
afterAll(() => unstub(dir));

// Windows runs only a PE file, so there every stub is the compiled runner: held to its answers on every OS.
for (const [how, make] of [["a script", stub], ["the compiled runner", compiled]] as const) {
  test(`${how} is spawned directly, with its argv, stderr and exit code`, () => {
    const bin = make(dir, how === "a script" ? "script" : "runner", 'console.error("said", process.argv.slice(2).join(" "));\nprocess.exit(3);\n');
    const ran = spawnSync(bin, ["ui", "--form", "x"]);
    expect(ran.stderr.toString().trim()).toBe("said ui --form x");
    expect(ran.status).toBe(3);
    // A test rewrites its `taji` between bridges.
    make(dir, how === "a script" ? "script" : "runner", "process.exit(0);\n");
    expect(spawnSync(bin).status).toBe(0);
  });
}

// `bun test --parallel` suites build the runner at once; Windows refuses replacing one a stub is running.
test("a runner another suite published first is kept, and this build dropped", () => {
  const exe = join(dir, "published");
  writeFileSync(exe, "first");
  writeFileSync(`${exe}-2`, "second");
  publish(`${exe}-2`, exe);
  expect(readFileSync(exe, "utf8")).toBe("first");
  expect(existsSync(`${exe}-2`)).toBe(false);
});

// Windows refuses a removal while a file in the dir is held (by a stub still running, or a scanner); macOS's
// immutable flag stands in for it, lifted half a second later.
test.if(process.platform === "darwin")("a stub dir refused for a moment is removed once the hold lifts", () => {
  const held = mkdtempSync(join(tmpdir(), "taji-stub-held-"));
  const file = join(held, "window.log");
  writeFileSync(file, "");
  spawnSync("chflags", ["uchg", file]);
  spawn("sh", ["-c", `sleep 0.5; chflags nouchg '${file}'`], { stdio: "ignore" }).unref();
  unstub(held);
  expect(existsSync(held)).toBe(false);
});
