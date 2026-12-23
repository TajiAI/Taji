// A stand-in `taji` for a test: a Bun script the bridge can spawn directly, which Windows only does for a
// PE file. There the script is `<path>.ts` beside a hard link of one compiled runner that imports it.
// And the proof a fake kernel owes a nonce.
import { createHmac } from "node:crypto";
import { chmodSync, existsSync, linkSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const WIN = process.platform === "win32";

/** The runner, compiled on first use and kept under the temp dir (a hard link needs the stub's own volume). */
function runner(): string {
  const dir = join(tmpdir(), "taji-stub-runner");
  const exe = join(dir, WIN ? "runner.exe" : "runner");
  if (existsSync(exe)) return exe;
  mkdirSync(dir, { recursive: true });
  // This build's own: a suite building at once would truncate a shared entry under it.
  const own = mkdtempSync(join(dir, "build-"));
  try {
    const entry = join(own, "runner.ts");
    writeFileSync(entry, 'import { pathToFileURL } from "node:url";\nawait import(pathToFileURL(`${process.execPath}.ts`).href);\n');
    const building = join(own, WIN ? "runner.exe" : "runner");
    const built = Bun.spawnSync([process.execPath, "build", "--compile", entry, "--outfile", building]);
    if (built.exitCode !== 0) throw new Error(`stub runner did not compile: ${built.stderr.toString()}`);
    publish(building, exe);
  } finally {
    unstub(own);
  }
  return exe;
}

/** `building` as `exe` unless a suite building at once published first: Windows refuses replacing a runner
 * a stub is running, so the first stays. */
export function publish(building: string, exe: string): void {
  try {
    linkSync(building, exe);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
  } finally {
    rmSync(building, { force: true });
  }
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

/** Removes a stub dir, retried for 5 s while Windows holds a file in it; Bun's `rmSync` ignores `maxRetries`. */
export function unstub(dir: string): void {
  for (let tries = 1; ; tries++) {
    try {
      return rmSync(dir, { recursive: true, force: true });
    } catch (error) {
      if (tries === 20 || !["EPERM", "EBUSY"].includes((error as NodeJS.ErrnoException).code ?? "")) throw error;
      Bun.sleepSync(250);
    }
  }
}

/** The kernel's `x-taji-proof` of `nonce` on `port` (`wire::Tokens::proof`): under each of `tokens`, in order. */
export function proofOf(port: number, nonce: string, tokens: string[]): string {
  return tokens.map((one) => createHmac("sha256", one).update(`${port}:${nonce}`).digest("hex")).join(", ");
}

/** The kernel's 401 to a request without one of its `tokens`, its proof of them where the request carries a nonce. */
export function unauthorized(request: Request, port: number, tokens: string[]): Response {
  const nonce = request.headers.get("x-taji-nonce");
  return Response.json(
    { error: "unauthorized" },
    { status: 401, headers: nonce === null ? {} : { "x-taji-proof": proofOf(port, nonce, tokens) } },
  );
}

/** `PATH` with `dir` first, spelled as this OS's environment spells it (`Path` on Windows). */
export function pathWith(dir: string): Record<string, string> {
  const key = Object.keys(process.env).find((name) => name.toLowerCase() === "path") ?? "PATH";
  return { [key]: `${dir}${delimiter}${process.env[key] ?? ""}` };
}
