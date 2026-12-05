// A stand-in `taji` for a test: a Bun script the bridge can spawn directly, which Windows only does for a
// PE file. There the script is `<path>.ts` beside a hard link of one compiled runner that imports it.
import { chmodSync, existsSync, linkSync, mkdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const WIN = process.platform === "win32";

/** The runner, compiled on first use and kept under the temp dir (a hard link needs the stub's own volume). */
function runner(): string {
  const dir = join(tmpdir(), "taji-stub-runner");
  const exe = join(dir, WIN ? "runner.exe" : "runner");
  if (existsSync(exe)) return exe;
  mkdirSync(dir, { recursive: true });
  const entry = join(dir, "runner.ts");
  writeFileSync(entry, 'import { pathToFileURL } from "node:url";\nawait import(pathToFileURL(`${process.execPath}.ts`).href);\n');
  const building = join(dir, `runner-${process.pid}${WIN ? ".exe" : ""}`);
  const built = Bun.spawnSync([process.execPath, "build", "--compile", entry, "--outfile", building]);
  if (built.exitCode !== 0) throw new Error(`stub runner did not compile: ${built.stderr.toString()}`);
  // Suites may build it at once: the last rename wins, and is the same file.
  renameSync(building, exe);
  return exe;
}

/** `source` as `dir/name` (`name.exe` on Windows), a hard link of the runner that imports `<exe>.ts`. */
export function compiled(dir: string, name: string, source: string): string {
  const exe = join(dir, WIN ? `${name}.exe` : name);
  writeFileSync(`${exe}.ts`, source);
  if (!existsSync(exe)) linkSync(runner(), exe);
  return exe;
}

/** `source` as an executable the bridge can spawn: `TAJI_BIN` takes the path. */
export function stub(dir: string, name: string, source: string): string {
  if (WIN) return compiled(dir, name, source);
  const file = join(dir, name);
  writeFileSync(file, `#!/usr/bin/env bun\n${source}`);
  chmodSync(file, 0o755);
  return file;
}

/** Removes a stub dir; on Windows a stub still running holds its exe, so the removal is retried while it ends. */
export function unstub(dir: string): void {
  rmSync(dir, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

/** `PATH` with `dir` first, spelled as this OS's environment spells it (`Path` on Windows). */
export function pathWith(dir: string): Record<string, string> {
  const key = Object.keys(process.env).find((name) => name.toLowerCase() === "path") ?? "PATH";
  return { [key]: `${dir}${delimiter}${process.env[key] ?? ""}` };
}
