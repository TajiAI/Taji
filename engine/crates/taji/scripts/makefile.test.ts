import { afterEach, expect, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const REPO = resolve(import.meta.dir, "../../../..");
let tree = "";

afterEach(() => rmSync(tree, { recursive: true, force: true }));

/** What `command` prints in `tree`; fails on any exit but 0. */
function run(...command: string[]): string {
  const ran = Bun.spawnSync(command, { cwd: tree, stdout: "pipe", stderr: "pipe" });
  expect({ command, code: ran.exitCode, stderr: ran.stderr.toString() }).toMatchObject({ code: 0 });
  return ran.stdout.toString();
}

/** A directory holding this Makefile alone. */
function checkout() {
  tree = mkdtempSync(join(tmpdir(), "taji-makefile-"));
  copyFileSync(join(REPO, "Makefile"), join(tree, "Makefile"));
}

test("a second `FRESH=1 make dev` quits the kernel on target/fresh before it deletes its state", () => {
  checkout();
  const lines = run("make", "-n", "dev", "FRESH=1", "OUT=out").split(/\r?\n/);
  const quit = lines.findIndex((line) => line.endsWith("out/taji quit"));
  expect(lines[quit]).toMatch(/^\[ ! -e target\/fresh\/state\/wire-token \] \|\| TAJI_STATE_DIR=\S+\/target\/fresh\/state .*TAJI_WIRE=7790 /);
  expect(lines.indexOf("rm -rf target/fresh")).toBeGreaterThan(quit);
});

test("`make test-changed` counts a file git does not track yet, and no ignored one", () => {
  checkout();
  mkdirSync(join(tree, ".github/scripts"), { recursive: true });
  writeFileSync(join(tree, ".github/scripts/changes.py"), 'import sys\nprint("ts=" + str(sys.stdin.read().split() == ["new.ts"]).lower())\n');
  writeFileSync(join(tree, ".gitignore"), "ignored.ts\n");
  run("git", "init", "-q");
  run("git", "add", ".");
  run("git", "-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "base");
  writeFileSync(join(tree, "ignored.ts"), "");
  // `-n` runs a recipe that names $(MAKE), and that make prints what it would run.
  expect(run("make", "-n", "test-changed", "BASE=HEAD")).not.toContain("pnpm test");
  writeFileSync(join(tree, "new.ts"), "");
  expect(run("make", "-n", "test-changed", "BASE=HEAD")).toContain("pnpm test");
});
