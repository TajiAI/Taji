import { afterAll, beforeAll, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { FuseV1Options, getCurrentFuseWire } from "@electron/fuses";
import { fuses, options } from "../packager";

const ROOT = join(import.meta.dirname, "../..");
const info: Record<string, unknown> = options.extendInfo;
const { checksums } = options.download;

test("every fuse Electron's wire holds is set, and a fuse added by a bump fails the build", () => {
  expect(fuses.strictlyRequireAllFuses).toBe(true);
  for (const name of Object.keys(FuseV1Options).filter((k) => Number.isNaN(Number(k)))) {
    expect(fuses[FuseV1Options[name as keyof typeof FuseV1Options]]).toBeBoolean();
  }
  expect(fuses[FuseV1Options.EnableCookieEncryption]).toBe(true);
});

test("packaging flips each fuse of the binary it copied", async () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-fuses-"));
  try {
    mkdirSync(join(dir, "resources/app"), { recursive: true });
    for (const [platform, binary] of [
      ["linux", "electron"],
      ["win32", "electron.exe"],
    ] as const) {
      // The wire as Electron's binary holds it: @electron/fuses' sentinel, version 1, nine fuses, each at the opposite of Taji's.
      const wire = Array.from({ length: 9 }, (_, fuse) => (fuses[fuse as FuseV1Options] ? "0" : "1")).join("");
      writeFileSync(join(dir, binary), `\0dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX\u0001\u0009${wire}\0`);
      await options.afterCopy[0]({ buildPath: join(dir, "resources/app"), platform, arch: "x64", electronVersion: "0" });
      const { version: _, ...flipped } = await getCurrentFuseWire(join(dir, binary));
      expect(Object.values(flipped).map((state) => String.fromCharCode(state as number))).toEqual([...wire].map((was) => (was === "0" ? "1" : "0")));
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the app's usage strings are Taji's own, never Electron's generic ones", () => {
  expect(info.NSMicrophoneUsageDescription).toMatch(/^Taji /);
  for (const key of ["NSAudioCaptureUsageDescription", "NSBluetoothAlwaysUsageDescription", "NSBluetoothPeripheralUsageDescription", "NSCameraUsageDescription"]) {
    expect(info[key]).toMatch(/^Taji /);
  }
});

test("Electron downloads verify against the lockfile-pinned electron/checksums.json", () => {
  const pkg = JSON.parse(readFileSync(join(ROOT, "window/package.json"), "utf8")) as {
    devDependencies: { electron: string };
  };
  const ver = pkg.devDependencies.electron;
  expect(checksums[`electron-v${ver}-win32-x64.zip`]).toMatch(/^[0-9a-f]{64}$/);
  expect(checksums[`electron-v${ver}-darwin-arm64.zip`]).toMatch(/^[0-9a-f]{64}$/);
});

test("release build inputs are pinned across mise, stage.sh, package.sh, platforms.yml and app.md", () => {
  const mise = readFileSync(join(ROOT, ".mise.toml"), "utf8");
  expect(mise).toMatch(/^node = "\d+\.\d+\.\d+"/m);
  expect(mise).toMatch(/^go = "\d+\.\d+\.\d+"/m);
  expect(existsSync(join(ROOT, "mise.lock"))).toBe(true);

  const stage = readFileSync(join(ROOT, "engine/crates/taji/scripts/stage.sh"), "utf8");
  const cargoBuilds = stage.split("\n").filter((l) => /cargo (xwin |zig)?build\b/.test(l) && !l.trimStart().startsWith("#"));
  expect(cargoBuilds.length).toBeGreaterThanOrEqual(3);
  for (const line of cargoBuilds) {
    expect(line).toContain("--locked");
  }
  expect(stage).toContain("XWIN_SDK_VERSION");
  expect(stage).toContain("XWIN_CRT_VERSION");
  // The shipped bin/bun is mise's pin, each OS's download held to its npm integrity.
  const bun = mise.match(/^bun = "(\d+\.\d+\.\d+)"/m)?.[1];
  expect(stage).toContain(`BUN_VERSION="${bun}"`);
  expect(stage.match(/BUN_SHA512="sha512-[A-Za-z0-9+/=]{80,}"/g)?.length).toBe(3);

  const pkgScript = readFileSync(join(ROOT, "engine/crates/taji/scripts/package.sh"), "utf8");
  expect(pkgScript).toContain("SOURCE_DATE_EPOCH");

  const platforms = readFileSync(join(ROOT, ".github/workflows/platforms.yml"), "utf8");
  expect(platforms).toContain("install_args: --locked");
  expect(platforms).toContain("XWIN_SDK_VERSION:");
  expect(platforms).toContain("XWIN_CRT_VERSION:");

  const appDoc = readFileSync(join(ROOT, "docs/guide/app.md"), "utf8");
  expect(appDoc).toMatch(/attested.+reproducible/i);
});

const SCRIPTS = join(ROOT, "engine/crates/taji/scripts");
const stage = readFileSync(join(SCRIPTS, "stage.sh"), "utf8");
/** The words of the `for <name> in …; do` list that starts with `first`, its line continuations joined. */
const loop = (name: string, first: string): string[] =>
  stage
    .match(new RegExp(`for ${name} in (${first.replace(/[$"]/g, "\\$&")}[^;]*); do`))?.[1]
    .replace(/\\\n/g, " ")
    .split(/\s+/)
    .filter(Boolean) ?? [];
const PROGRAMS = [
  "taji-mcp:agent/src/mcp/stdio.ts",
  "taji-link:agent/src/mcp/link.ts",
  "taji-register:agent/src/register.ts",
  "taji-process:packages/taji-ts/boot.ts",
];

// Each program bundled as stage.sh bundles it, into OUT; the inputs its metafile names, by program.
const OUT = mkdtempSync(join(tmpdir(), "taji-packaging-"));
const inputs = new Map<string, string[]>();
beforeAll(async () => {
  for (const pair of PROGRAMS) {
    const [name, entry] = pair.split(":");
    const js = join(OUT, `${name}.js`);
    const child = Bun.spawn([process.execPath, join(SCRIPTS, "bundle.ts"), entry, js, "TAJI_VERSION=0"], { cwd: ROOT, stderr: "pipe" });
    expect(await child.exited, await new Response(child.stderr).text()).toBe(0);
    inputs.set(name, Object.keys(JSON.parse(readFileSync(`${js}.meta.json`, "utf8")).inputs));
  }
}, 120_000);
afterAll(() => rmSync(OUT, { recursive: true, force: true }));

test("bin/ holds the kernel, bun, the sidecars and five Bun programs, taji-process with its declarations beside it", () => {
  expect(loop("pair", "taji-mcp:")).toEqual(PROGRAMS);
  expect(loop("f", '"taji$EXE"')).toEqual([
    '"taji$EXE"',
    '"bun$EXE"',
    '"taji-tailscale$EXE"',
    '"taji-robinhood-window$EXE"',
    ...PROGRAMS.map((p) => `${p.split(":")[0]}.js`),
    "taji-process.d.ts",
  ]);
  expect(stage).toContain('cp packages/taji-ts/process.d.ts "$DIR/bin/taji-process.d.ts"');
  // The declarations stand alone: they name no other file a plugin's checker would have to reach.
  expect(readFileSync(join(ROOT, "packages/taji-ts/process.d.ts"), "utf8")).not.toMatch(/^\s*(import|export .* from)\b|\/\/\/ <reference/m);
});

test("bin/taji-rustc/ is the pinned toolchain's compiler and linker for the package's host, and the build's std-less sysroot and rlibs", () => {
  // From the toolchain rust-toolchain.toml pins, for the host the package runs on, whichever host stages it.
  expect(stage).toContain(`sed -n 's/^channel = "\\(.*\\)"/\\1/p' rust-toolchain.toml)-$HOST`);
  expect(stage).toContain('rustup toolchain install "$RUST" --profile minimal --force-non-host');
  expect(stage).toContain('mac) HOST=aarch64-apple-darwin RUSTC_FILES="bin/rustc lib/librustc_driver-*.dylib lib/libLLVM.dylib"');
  expect(stage).toContain('linux) HOST=x86_64-unknown-linux-gnu RUSTC_FILES="bin/rustc lib/librustc_driver-*.so lib/libLLVM.so.*"');
  expect(stage).toContain('windows) HOST=x86_64-pc-windows-msvc RUSTC_FILES="bin/rustc.exe bin/*.dll"');
  expect(loop("f", "$RUSTC_FILES")).toEqual(["$RUSTC_FILES", '"lib/rustlib/$HOST/bin/rust-lld$EXE"']);
  // From the kernel's build: taji-script's build.rs lays the sysroot with these crates alone, so no libstd ships.
  expect(loop("d", "lib/rustlib/wasm32-unknown-unknown")).toEqual(["lib/rustlib/wasm32-unknown-unknown", "taji"]);
  expect(stage).toContain('cp -R "$OUTDIR/taji-rustc/$d" "$DIR/bin/taji-rustc/$d"');
  const build = readFileSync(join(ROOT, "engine/crates/taji-script/build.rs"), "utf8");
  const crates = build.match(/const SYSROOT_CRATES: \[&str; \d+\] = \[([^\]]*)\]/)?.[1].match(/"[^"]+"/g);
  expect(crates).toEqual(['"core"', '"alloc"', '"compiler_builtins"', '"rustc_std_workspace_core"']);
});

test("the package carries the checkers in their own environments, and its Python environment holds none", () => {
  expect(inputs.get("taji-process")?.sort()).toEqual(["packages/taji-ts/boot.ts", "packages/taji-ts/index.ts"]);
  for (const [name, files] of inputs) {
    expect({ name, checkers: files.filter((f) => /node_modules\/(\.bun\/|\.pnpm\/)?(typescript|@typescript|@biomejs)[@+/]/.test(f)) }).toEqual({ name, checkers: [] });
  }
  // python.sh lays the first-party environment from its lock, and the checkers' apart, under the name the kernel computes.
  const python = readFileSync(join(SCRIPTS, "python.sh"), "utf8").replace(/\\\n/g, " ");
  expect(python).toContain('LOCK="$ROOT/substrate/taji-python/requirements.lock"');
  expect(python).toContain('CHECKERS="$ROOT/substrate/taji-python/checkers.lock"');
  const installs = python.split("\n").filter((l) => /\buv pip install\b/.test(l));
  expect(installs.filter((l) => l.includes('-r "$LOCK"')).length).toBe(2);
  expect(installs.filter((l) => l.includes('-r "$CHECKERS"') && l.includes('envs/$(sha256 "$CHECKERS")')).length).toBe(1);
  // stage.sh lays the TypeScript checkers' lock under bun/envs/, named the same way.
  const stage = readFileSync(join(SCRIPTS, "stage.sh"), "utf8");
  expect(stage).toContain("CHECKERS=engine/crates/taji-host/checkers/bun.lock");
  expect(stage).toContain('bun/envs/$(sha256 < "$CHECKERS")/node_modules');
  const locked = readFileSync(join(ROOT, "substrate/taji-python/requirements.lock"), "utf8").match(/^[A-Za-z0-9][\w.-]*(?===)/gm) ?? [];
  expect(locked.length).toBeGreaterThan(0);
  expect(locked.filter((n) => /^(ruff|ty)$/i.test(n))).toEqual([]);
});

test("the bundled taji-process.js runs a written plugin, serving it @taji/process, as boot.ts does", async () => {
  const plugin = mkdtempSync(join(tmpdir(), "taji-packaging-plugin-"));
  try {
    writeFileSync(join(plugin, "taji-plugin.toml"), 'id = "acme"\nversion = "0.1.0"\n\n[process]\nrun = ["main.ts"]\n\n[process.bun]\n');
    writeFileSync(join(plugin, "main.ts"), 'import { plugin } from "@taji/process";\nconst p = plugin();\np.read("acme.levels", (ask) => [{ ts_utc: ask.from }]);\np.run();\n');
    const child = Bun.spawn([process.execPath, join(OUT, "taji-process.js"), join(plugin, "main.ts")], { cwd: plugin, env: { TAJI_PLUGIN: "acme" }, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
    const ask = { source: "acme", product: "acme.levels", class: "index", asked: "$TOY", from: 1704067200, to: 1706832000, limit: null, words: {} };
    child.stdin.write(`${JSON.stringify({ hello: "taji-plugin/1", taji: "0.3.0" })}\n${JSON.stringify({ id: 7, read: ask })}\n`);
    child.stdin.end();
    const [out, log] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
    expect(await child.exited, log).toBe(0);
    expect(out.split("\n").filter(Boolean).map((line) => JSON.parse(line))).toEqual([
      { hello: "taji-plugin/1", id: "acme", version: "0.1.0" },
      { id: 7, ok: { rows: [{ ts_utc: 1704067200 }] } },
    ]);
  } finally {
    rmSync(plugin, { recursive: true, force: true });
  }
});
