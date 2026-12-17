import { expect, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const WINDOW = join(import.meta.dirname, "..");

/** `build.sh` run in a copy of the window's tree (its sources linked), so `window/dist` is never written: the main bundle's wire version. */
function built(version: string | undefined): string {
  const root = mkdtempSync(join(tmpdir(), "window-build-"));
  try {
    const dir = join(root, "window");
    mkdirSync(dir);
    mkdirSync(join(root, "target"));
    copyFileSync(join(WINDOW, "build.sh"), join(dir, "build.sh"));
    for (const linked of ["src", "native", "node_modules"]) {
      symlinkSync(join(WINDOW, linked), join(dir, linked), "junction");
    }
    const env: Record<string, string | undefined> = { ...process.env, TAJI_VERSION: version };
    const ran = Bun.spawnSync(["bash", join(dir, "build.sh")], { env, stdout: "pipe", stderr: "pipe" });
    expect(`${ran.exitCode} ${ran.stderr.toString()}`).toStartWith("0 ");
    const bundle = readFileSync(join(dir, "dist/main.js"), "utf8");
    return bundle.split("\n").find((line) => line.startsWith("var VERSION =")) ?? "";
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("a packager's TAJI_VERSION is the main process's wire version, and a build without one keeps its own", () => {
  expect(built("97.98.99")).toBe('var VERSION = "97.98.99";');
  for (const unset of [undefined, ""]) {
    expect(built(unset)).toBe('var VERSION = typeof TAJI_VERSION === "string" ? TAJI_VERSION : package_default.version;');
  }
});

test("the window's build script is build.sh", () => {
  const pkg = JSON.parse(readFileSync(join(WINDOW, "package.json"), "utf8")) as { scripts: { build: string } };
  expect(pkg.scripts.build).toBe("bash build.sh");
});
