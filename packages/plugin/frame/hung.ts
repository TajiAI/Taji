// The frames watchdog (D3): the host pings each frame it holds over its port (`ping`, a name no frame serves: its thrown
// answer, which every frame built yet sends, is the beat); a frame left unanswered past `HUNG_MS` is hung, and its
// plugin's frames process is killed through the window's door (`window.taji.stop`, `window/src/main.ts`). Electron says
// nothing of that kill, so every frame of the plugins that shared the process hears it here: the hung plugin's take its
// sentence, any other's remount. Taji restarts nothing on its own; the trader's Restart, wherever the failure shows (a
// pane, a chart layer's error), revives every frame of the plugin. The phone has no door, so no watchdog: a page cannot
// kill a process (D6).

/** How often a frame is pinged, and how long one ping may go unanswered before the frame is hung. */
export const BEAT_MS = 1000;
export const HUNG_MS = 5000;

/**
 * `ping` every `beat` ms, one in flight; `hung` once when a ping has gone `window` ms with no answer, a thrown answer
 * being one. The age is the ping's own, so a throttled timer delays a verdict and never makes one. Returns the stop.
 */
export function watch(ping: () => Promise<unknown>, hung: () => void, beat = BEAT_MS, window = HUNG_MS): () => void {
  let asked: number | null = null;
  const timer = setInterval(() => {
    if (asked === null) {
      const at = (asked = performance.now());
      const heard = () => void (asked === at && (asked = null));
      ping().then(heard, heard);
    } else if (performance.now() - asked >= window) {
      clearInterval(timer);
      hung();
    }
  }, beat);
  return () => clearInterval(timer);
}

type Door = (plugin: string) => Promise<string[]>;
const door = (): Door | undefined => (globalThis as { taji?: { stop?: Door } }).taji?.stop;

/** Whether this page can stop a frames process: Taji's window. */
export const canStop = (): boolean => door() !== undefined;

/** Each plugin's held frames, told when its process is killed (`true` for the plugin that hung), with how each reports the
 *  hang to its plugin's health and how it mounts again on a Restart. */
type Held = { on(hung: boolean): void; fault?(): void; restart?(): void };
const HELD = new Map<string, Set<Held>>();
const STOPPING = new Set<string>();

/** Holds `on` for `plugin`'s frames process, `fault` the report a frame makes, `restart` its revival; the returned function
 *  lets go. */
export function held(plugin: string, on: (hung: boolean) => void, fault?: () => void, restart?: () => void): () => void {
  const all = HELD.get(plugin) ?? new Set();
  const one = { on, fault, restart };
  HELD.set(plugin, all.add(one));
  return () => void all.delete(one);
}

/** Kills hung `plugin`'s frames process, reports it once through a held frame, and tells each held frame of the plugins
 *  the process held; false when another stop of it is under way, or this page has no door. */
export async function stopped(plugin: string): Promise<boolean> {
  const stop = door();
  if (!stop || STOPPING.has(plugin)) return false;
  STOPPING.add(plugin);
  try {
    const shared = await stop(plugin);
    const hung = [...(HELD.get(plugin) ?? [])];
    hung.find((one) => one.fault)?.fault!();
    for (const one of new Set(shared)) if (one !== plugin) for (const other of [...(HELD.get(one) ?? [])]) other.on(false);
    for (const one of hung) one.on(true);
    return true;
  } finally {
    STOPPING.delete(plugin);
  }
}

/** The trader's Restart of `plugin`: each of its held frames that was stopped mounts again, in a new frames process. */
export function restart(plugin: string): void {
  for (const one of [...(HELD.get(plugin) ?? [])]) one.restart?.();
}
