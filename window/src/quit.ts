// What the window's own quits (Cmd+Q, the tray's Quit, the update's Restart) ask first, off the kernel's `busy` (what
// runs, and what Taji holds, which the kernel refuses a quit over unless it stops them too), what the kernel suspended
// that the OS is told, and how it tells a kernel that was quit from one that stopped: the page's Quit confirm's words
// (`ui/src/shell/running.ts`), and the line the kernel logs on each way it ends (`engine/crates/taji/src/exit_trace.rs`).
import { closeSync, openSync, readSync, statSync } from "node:fs";
import { Worker } from "node:worker_threads";
import type { Wire } from "../../agent/src/mcp/wire";
import { quitSaid, type Busy } from "../../ui/src/shell/running";

/** A `trading/exits` row, as far as a suspension is told. */
export type ExitsRow = {
  symbol: string;
  owners?: { account?: string; legs?: { leg: string; level: string; suspended?: string | null }[] }[];
  activations?: { account?: string; suspended?: string | null }[];
};

/** What `busy` reads; null when the wire would not say. */
export async function seats(taji: Wire): Promise<Busy | null> {
  try {
    const busy = await taji.read("busy");
    return busy.status === 200 ? (busy.body as Busy) : null;
  } catch {
    return null;
  }
}

/** The confirm's body, or null to ask the kernel at once. A read that failed asks anyway. */
export function quitAsk(busy: Busy | null): string | null {
  if (busy === null)
    return "Taji could not check what is running or which exits it holds. Whatever runs stops, and held exits are not sent, until Taji is open again and the vault is unlocked. Positions stay open.";
  return busy.running.length + busy.held.length === 0 ? null : quitSaid(busy.running, busy.held);
}

/**
 * The user's own quit: `agreed` on what it stops, asked first where `quitAsk` says so and again on the exits the kernel
 * refused over, then `quit`, `ui/quit`'s, the held exits stopped too where the sentence agreed to said they are not sent.
 */
export async function askedQuit(busy: Busy | null, agreed: (said: string) => Promise<boolean>, quit: (stopExits: boolean) => Promise<string[] | null>): Promise<void> {
  let said = quitAsk(busy);
  let stopExits = busy === null || busy.held.length > 0;
  for (;;) {
    if (said !== null && !(await agreed(said))) return;
    const refused = await quit(stopExits);
    if (refused === null) return;
    stopExits = true;
    said = quitSaid(busy?.running ?? [], refused);
  }
}

/**
 * Each level and held order the kernel suspended (a cross while Taji was closed among them) not in `told`, which then
 * holds what is suspended now, by account: one watched again and suspended again is told again. `<symbol> <leg> <level>: <why>`.
 */
export function suspensions(rows: ExitsRow[], told: Set<string>): string[] {
  const said = rows.flatMap((row) => [
    ...(row.owners ?? []).flatMap((owner) =>
      (owner.legs ?? []).flatMap((leg) => (leg.suspended ? [{ account: owner.account, line: `${row.symbol} ${leg.leg} ${leg.level}: ${leg.suspended}` }] : [])),
    ),
    ...(row.activations ?? []).flatMap((held) => (held.suspended ? [{ account: held.account, line: `${row.symbol} held order: ${held.suspended}` }] : [])),
  ]);
  const key = (one: (typeof said)[number]) => `${one.account} ${one.line}`;
  const fresh = said.filter((one) => !told.has(key(one)));
  told.clear();
  for (const one of said) told.add(key(one));
  return fresh.map((one) => one.line);
}

/** The log's last exit line (`pid=N: panic` or `pid=N exiting: ...`) and whether it is a `ui/quit` (the page's Quit, the agent's, `taji quit`), not a signal, a panic or nothing. */
export function quitVerdict(log: string): { asked: boolean; line: string | null } {
  const match = [...log.matchAll(/^.*\bpid=\d+(?:: panic.*| exiting: (.*))/gm)].at(-1);
  return { asked: match?.[1]?.trim() === "ui/quit", line: match?.[0] ?? null };
}

/** The last 64 KiB of the file, `""` when there is none. */
export function tail(path: string): string {
  try {
    const size = statSync(path).size;
    const length = Math.min(size, 65536);
    const buf = Buffer.alloc(length);
    const fd = openSync(path, "r");
    try {
      readSync(fd, buf, 0, length, size - length);
    } finally {
      closeSync(fd);
    }
    return buf.toString("utf8");
  } catch {
    return "";
  }
}

/** The worker's script: `ui/quit` stopping held exits too (the session is ending), then up to the caller's wait for the listener to close, as `taji quit --yes` does. A request that fails means nothing listens. */
const STOP = `
const { workerData: { port, token, flag } } = require("node:worker_threads");
const { connect } = require("node:net");
const { request } = require("node:http");
const done = () => { Atomics.store(flag, 0, 1); Atomics.notify(flag, 0); };
const closed = () => {
  const probe = connect(port, "127.0.0.1", () => { probe.destroy(); setTimeout(closed, 100); });
  probe.on("error", done);
};
const body = '{"stop_exits":true}';
const post = request({ host: "127.0.0.1", port, method: "POST", path: "/verb/ui/quit", headers: { "x-taji-token": token, "content-length": body.length } }, (res) => { res.resume(); res.on("end", closed); });
post.on("error", done);
post.end(body);
`;

/**
 * Stops the kernel on `port` and blocks until its listener has closed or `ms` have passed; whether it closed. For Windows'
 * `session-end`, which ends the process the moment its handlers return, so no later turn of the event loop would run a
 * request: a worker thread sends it while this one waits.
 */
export function stopNow(port: number, token: string, ms = 5000): boolean {
  const flag = new Int32Array(new SharedArrayBuffer(4));
  const worker = new Worker(STOP, { eval: true, workerData: { port, token, flag } });
  Atomics.wait(flag, 0, 0, ms);
  void worker.terminate();
  return Atomics.load(flag, 0) === 1;
}
