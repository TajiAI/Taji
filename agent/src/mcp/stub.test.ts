import { afterAll, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { compiled, stub, unstub } from "./stub";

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

