type Contents = {
  on(event: "unresponsive" | "responsive", listener: () => void): unknown;
  isDestroyed(): boolean;
  forcefullyCrashRenderer(): void;
};
type Clock = { set(fn: () => void, ms: number): unknown; clear(id: never): void };

export const GRACE = 10_000;

/** A page that stays unresponsive for `GRACE` is crashed, which its `render-process-gone` handler recovers (a window closed meanwhile has nothing to crash): a hung one otherwise leaves the window frozen with nothing to say so. */
export function crashedIfStillHung(contents: Contents, clock: Clock = { set: setTimeout, clear: clearTimeout }) {
  let timer: unknown;
  contents.on("unresponsive", () => {
    timer ??= clock.set(() => {
      timer = undefined;
      if (!contents.isDestroyed()) contents.forcefullyCrashRenderer();
    }, GRACE);
  });
  contents.on("responsive", () => {
    clock.clear(timer as never);
    timer = undefined;
  });
}

type Frame = { url: string; osProcessId: number };
const PLUGIN = /^\/plugin\/([a-z0-9_-]+)\//;
const pluginOf = (url: string) => URL.parse(url)?.pathname.match(PLUGIN)?.[1];

/**
 * A hung plugin's frames stopped (M11 D3): kills, by `kill`, each process holding a frame of `plugin` among `frames`,
 * never `page`'s own; answers the plugins whose frames those processes held, for the page to tell. Electron raises no
 * event for the kill, so the page, which asked, owns what follows.
 */
export function stopFrames(frames: Frame[], page: number, plugin: unknown, kill: (pid: number) => void): string[] {
  if (typeof plugin !== "string") return [];
  const pids = new Set(frames.filter((f) => pluginOf(f.url) === plugin && f.osProcessId > 0 && f.osProcessId !== page).map((f) => f.osProcessId));
  pids.forEach(kill);
  return [...new Set(frames.filter((f) => pids.has(f.osProcessId)).flatMap((f) => pluginOf(f.url) ?? []))].sort();
}
