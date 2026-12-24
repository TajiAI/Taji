// Starting Taji from a wire client. The bridge and `taji link` both meet a machine
// with nothing on 127.0.0.1:$TAJI_WIRE (unset or `0`: the port in `<state dir>/wire-port`), and both answer it the same way: spawn
// headless Taji (`TAJI_BIN`, else `taji` or `taji.exe` beside this binary) detached, so the
// state owner outlives whatever started it, then wait until its wire proves it
// holds the caller's own token (`Wire.prove`): the bridge's `agent-token`,
// taji-link's and the window's `wire-token`. Anything else on the port is never
// taken for the Taji just started.
import { spawn } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { NotListening, NotTaji, stateDir, tajiBin, wire, wirePort } from "./wire";

/** How long a Taji that already owns the state dir has to answer. One started here has as long as it lives. */
const OWNER_WAIT_MS = 60_000;
const POLL_MS = 250;

/** Where the wire is now, for a message: `TAJI_WIRE=0` has no port until the kernel writes one. */
function where(): string {
  try {
    return `127.0.0.1:${wirePort()}`;
  } catch {
    return `the port in <state dir>/wire-port`;
  }
}

let booting: Promise<void> | undefined;

/** One boot at a time: a second request racing the first waits on the same Taji. `token` reads the caller's token file. */
export function boot(token: () => string): Promise<void> {
  booting ??= launch(token).finally(() => {
    booting = undefined;
  });
  return booting;
}

/** Spawn Taji headless in its own process group, then wait until its wire proves it is that Taji. Its stderr goes to `<state dir>/boot.log`, truncated each launch: a file, never a pipe, which the kernel outlives. */
async function launch(token: () => string): Promise<void> {
  const bin = tajiBin();
  if (!existsSync(bin)) {
    throw new Error(`Taji is not running on ${where()} and there is no Taji binary at ${bin} (set TAJI_BIN)`);
  }
  mkdirSync(stateDir(), { recursive: true });
  const log = join(stateDir(), "boot.log");
  const fd = openSync(log, "w");
  let child;
  try {
    child = spawn(bin, [], {
      detached: true,
      stdio: ["ignore", "ignore", fd],
      windowsHide: true,
      env: { TAJI_HEADLESS: "1", TAJI_WIRE: "7780", ...process.env },
    });
  } finally {
    closeSync(fd);
  }
  let ended: string | undefined;
  let deadline: number | undefined;
  child.on("exit", (code, signal) => {
    // An exit 0 found the state dir owned by a Taji still coming up ("another Taji owns"): wait for that one.
    if (code === 0) return void (deadline = Date.now() + OWNER_WAIT_MS);
    const said = readFileSync(log, "utf8").split(/\r?\n/).map((line) => line.trim()).findLast(Boolean);
    ended = `Taji exited (${code ?? signal}) before its wire answered on ${where()}: ${said ?? "it said nothing"} (${log})`;
  });
  child.on("error", (err) => {
    ended = `Taji did not start from ${bin}: ${err.message}`;
  });
  child.unref();

  // The token is minted per launch, so each poll reads it again: until it is written, the proof fails.
  const taji = wire(wirePort, token);
  for (;;) {
    try {
      await taji.prove();
      return;
    } catch (err) {
      if (!(err instanceof NotListening || err instanceof NotTaji)) throw err;
    }
    if (ended) throw new Error(ended);
    if (deadline !== undefined && Date.now() > deadline) {
      throw new Error(`Taji did not answer on ${where()} within ${OWNER_WAIT_MS / 1000} s`);
    }
    await new Promise((wake) => setTimeout(wake, POLL_MS));
  }
}
