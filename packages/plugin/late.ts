// A body loaded when first shown, in place of `lazy(() => import(…))`: once its module is held, its first open renders in the
// commit that opens it. A bare `lazy` suspends even over a finished import, and React holds a suspended reveal back 300 ms.
import { lazy, type ComponentType, type LazyExoticComponent } from "react";

/** `load` fetches the body's module ahead of its first open and settles once it is held; a failed load is dropped, and the open asks again. */
export type Late<T extends ComponentType<any>> = LazyExoticComponent<T> & { load: () => Promise<void> };

/** The `load` of each body not yet held, in the order they were made. */
const waiting = new Set<() => Promise<void>>();

export function late<T extends ComponentType<any>>(from: () => Promise<{ default: T }>): Late<T> {
  let held: { default: T } | null = null;
  let coming: Promise<{ default: T }> | null = null;
  const fetched = () =>
    (coming ??= from().then(
      (module) => {
        waiting.delete(load);
        return (held = module);
      },
      (error: unknown) => {
        coming = null;
        throw error;
      },
    ));
  const load = async () => {
    if (!held) await fetched().catch(() => {});
  };
  waiting.add(load);
  // `lazy` reads a held module off a thenable that answers inside `then`: a promise's answer is a microtask late, so it would suspend.
  const now = (module: { default: T }) => ({ then: (done: (module: { default: T }) => void) => done(module) }) as Promise<{ default: T }>;
  return Object.assign(lazy(() => (held ? now(held) : fetched())), { load });
}

const idle = () => new Promise<unknown>((done) => (typeof requestIdleCallback === "function" ? requestIdleCallback(done) : setTimeout(done, 200)));

/** Loads every body not yet held, one at a time, each when the page is idle; the returned call stops it. */
export function warmLate(): () => void {
  let stopped = false;
  void (async () => {
    for (const load of [...waiting]) {
      await idle();
      if (stopped) return;
      await load();
    }
  })();
  return () => void (stopped = true);
}
