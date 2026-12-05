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
