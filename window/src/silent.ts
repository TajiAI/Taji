// A kernel that listens but does not answer: how the window tells it from a slow one, and how a Restart ends it.
import { Interrupted } from "../../agent/src/mcp/wire";

/** How long a quit or a restart waits on each thing it asks the kernel. */
export const ASK_MS = 1000;
/** How long one of `watchAnswers`' asks waits, and how many running go unanswered before Restart is offered: 30 s, as several asks, so a wake from sleep that times one out offers nothing. */
export const PATIENT_MS = 10_000;
const TRIES = 3;

const sleep = (ms: number) => new Promise((wake) => setTimeout(wake, ms));

/** Asks on and on, and runs `silent` each time `TRIES` asks in a row went unanswered. A refusal is an answer, and a refused connect the probe's to tell. */
export async function watchAnswers(ask: () => Promise<unknown>, silent: () => Promise<void>, pause = PATIENT_MS): Promise<never> {
  for (let missed = 0; ; ) {
    const unanswered = await ask().then(
      () => false,
      (err) => err instanceof Interrupted,
    );
    missed = unanswered ? missed + 1 : 0;
    if (missed === TRIES) {
      missed = 0;
      await silent();
    }
    await sleep(missed > 0 ? Math.min(pause, 1000) : pause);
  }
}

/** The process that logged the newest boot line (`boot_line`, `engine/crates/taji/src/kernel.rs`) in `log`, a kernel's own log. */
export function bootedPid(log: string): number | undefined {
  const line = [...log.matchAll(/\bbooted pid=(\d+) /g)].at(-1);
  return line && Number(line[1]);
}

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return (err as NodeJS.ErrnoException).code !== "ESRCH";
  }
};

/** Whether `pid` has ended within `ms`. */
export async function ended(pid: number, ms: number): Promise<boolean> {
  for (const deadline = Date.now() + ms; alive(pid); await sleep(50)) if (Date.now() > deadline) return false;
  return true;
}

/** Ends process `pid`; whether it went. The kernel takes a first SIGTERM as a quit for its loop to run and a second as the
 *  end (`exit_trace.rs`); a suspended process hears only SIGKILL. Windows ends it on the first. */
export async function end(pid: number, ms = ASK_MS): Promise<boolean> {
  for (const signal of ["SIGTERM", "SIGTERM", "SIGKILL"] as const) {
    try {
      process.kill(pid, signal);
    } catch {
      return !alive(pid);
    }
    if (await ended(pid, ms)) return true;
  }
  return false;
}
