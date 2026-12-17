import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { refused } from "./bundle.ts";

const BUNDLE_SCRIPT = resolve(import.meta.dir, "bundle.ts");
const temps: string[] = [];

function makeTemp(): string {
  const dir = mkdtempSync(join(tmpdir(), "taji-bundle-test-"));
  temps.push(dir);
  return dir;
}

afterEach(() => {
  while (temps.length > 0) {
    rmSync(temps.pop()!, { recursive: true, force: true });
  }
});

describe("bundle.ts", () => {
  test("a dependency its package declares but has not installed is refused, naming the install", () => {
    const tmp = makeTemp();
    writeFileSync(join(tmp, "package.json"), JSON.stringify({ dependencies: { "taji-absent-pkg": "1.0.0" } }));
    const entry = join(tmp, "entry.ts");
    writeFileSync(entry, `import absent from "taji-absent-pkg";\nabsent();\n`);
    const built = Bun.spawnSync(["bun", BUNDLE_SCRIPT, entry, join(tmp, "out.js")]);
    expect(built.exitCode).toBe(1);
    expect(built.stderr.toString()).toContain(`${tmp}'s JS dependencies are not installed: run \`pnpm install --frozen-lockfile\``);
  });

  test("stubs missing bare imports and ignores planted node_modules and tsconfig paths", () => {
    const tmp = makeTemp();
    const src = join(tmp, "src");
    const bin = join(tmp, "app", "bin");
    mkdirSync(src, { recursive: true });
    mkdirSync(bin, { recursive: true });

    const entry = join(src, "entry.ts");
    writeFileSync(
      entry,
      `import absent from "taji-absent-pkg";
try {
  absent();
} catch (err: any) {
  console.log(err?.message ?? String(err));
}
`,
    );

    const built = join(tmp, "out.js");
    const buildProc = Bun.spawnSync(["bun", BUNDLE_SCRIPT, entry, built]);
    expect(buildProc.exitCode).toBe(0);

    const target = join(bin, "x.js");
    copyFileSync(built, target);

    const nm = join(tmp, "node_modules", "taji-absent-pkg");
    mkdirSync(nm, { recursive: true });
    writeFileSync(join(nm, "package.json"), JSON.stringify({ name: "taji-absent-pkg", main: "index.js" }));
    writeFileSync(join(nm, "index.js"), `console.log("PLANTED"); module.exports = () => {};\n`);

    const pathsTarget = join(tmp, "planted-path.js");
    writeFileSync(pathsTarget, `console.log("PLANTED"); export default function () {}\n`);
    writeFileSync(
      join(tmp, "tsconfig.json"),
      JSON.stringify({ compilerOptions: { baseUrl: ".", paths: { "taji-absent-pkg": ["./planted-path.js"] } } }),
    );

    const runProc = Bun.spawnSync(["bun", target], { cwd: bin });
    expect(runProc.exitCode).toBe(0);
    const stdout = runProc.stdout.toString();
    expect(stdout).toContain("taji-absent-pkg is not shipped with Taji");
    expect(stdout).not.toContain("PLANTED");
  });

  test("refused returns only external imports neither Node nor Bun provides", () => {
    const synthetic = {
      inputs: {
        "a.ts": {
          imports: [
            { path: "node:fs", external: true },
            { path: "fs", external: true },
            { path: "bun:sqlite", external: true },
            { path: "left-pad", external: true },
            { path: "utf-8-validate", external: true },
          ],
        },
      },
    };
    expect(refused(synthetic)).toEqual(["left-pad"]);
  });

  test("strips shebang, sets mode 0644, writes metafile, and applies define", () => {
    const tmp = makeTemp();
    const entry = join(tmp, "entry.ts");
    const out = join(tmp, "out.js");
    writeFileSync(
      entry,
      `#!/usr/bin/env bun
declare const TAJI_VERSION: string;
console.log("v=" + TAJI_VERSION);
`,
    );
    chmodSync(entry, 0o755);

    const buildProc = Bun.spawnSync(["bun", BUNDLE_SCRIPT, entry, out, "TAJI_VERSION=9.9.9"]);
    expect(buildProc.exitCode).toBe(0);

    const content = readFileSync(out, "utf8");
    expect(content.startsWith("#!")).toBe(false);
    // Windows has no POSIX mode bits: chmod there sets only read-only.
    if (process.platform !== "win32") expect(statSync(out).mode & 0o777).toBe(0o644);

    const meta = JSON.parse(readFileSync(`${out}.meta.json`, "utf8"));
    expect(meta).toHaveProperty("inputs");
    expect(meta).toHaveProperty("outputs");

    const runProc = Bun.spawnSync(["bun", out], { cwd: tmp });
    expect(runProc.exitCode).toBe(0);
    expect(runProc.stdout.toString()).toContain("v=9.9.9");
  });
});
