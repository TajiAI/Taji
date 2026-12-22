/** The timers of half a second or more set since `hold` (a retry, a socket's jittered reopen), for the test to fire: a
 *  cleared one leaves, a fired one stays. Shorter ones run as they are. */
export const held: { fn: () => void; ms: number }[] = [];

/** Holds them until the returned release is called. */
export function hold(): () => void {
  const [set, clear] = [globalThis.setTimeout, globalThis.clearTimeout];
  globalThis.setTimeout = ((fn: () => void, ms?: number, ...args: unknown[]) => {
    if (ms === undefined || ms < 500) return set(fn, ms, ...args);
    const one = { fn, ms };
    held.push(one);
    return one;
  }) as unknown as typeof setTimeout;
  globalThis.clearTimeout = ((one: never) => (held.includes(one) ? void held.splice(held.indexOf(one), 1) : clear(one))) as typeof clearTimeout;
  return () => {
    held.length = 0;
    [globalThis.setTimeout, globalThis.clearTimeout] = [set, clear];
  };
}
