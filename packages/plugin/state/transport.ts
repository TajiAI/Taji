// A sandboxed frame's way to the kernel and the host: `frame/boot.tsx` sets it once, to calls over its channel to the
// host. In the window `via` stays null and `read`, `verb`, `verbOnLeave`, `openSocket`, `run` and the host's services
// (`ui/host.ts`) take their own paths.
import type { Answer, Ask } from "../ui/host";
import type { openSocket } from "./socket";
import type { verb, verbOnLeave } from "./wire";

export type Transport = {
  read: (path: string, signal?: AbortSignal) => Promise<unknown>;
  verb: typeof verb;
  verbOnLeave: typeof verbOnLeave;
  openSocket: typeof openSocket;
  run: (id: string, args?: unknown) => Promise<unknown>;
  pickSymbol: () => Promise<string | null>;
  setChartSymbol: (symbol: string) => Promise<void>;
  say: (note: string) => void;
  ask: (ask: Ask) => Promise<Answer>;
  /** Calls `on` with the book's pick (among accounts trading `cls`, given one) now and on each change, until the answer is called. */
  picked: (on: (account: { id: string; alias: string; live: boolean } | null) => void, cls?: string) => () => void;
};

export let via: Transport | null = null;

/** `null` puts the window's paths back: a test that boots a frame in the window's realm. */
export function setTransport(t: Transport | null): void {
  via = t;
}
