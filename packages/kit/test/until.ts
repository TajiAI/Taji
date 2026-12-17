/** Until `done()`, a macrotask at a time, and at least one; bun's per-test timeout is the hang guard. For a test with no DOM: `dom.ts`'s `until` is the one inside `act`. Real timers only: a fake clock stops `Bun.sleep`. */
export async function until(done: () => boolean): Promise<void> {
  do await Bun.sleep(1);
  while (!done());
}

/** Until `state()` reads the same for `turns` turns in a row: replies, React Query's timer-turn notifies and what they trigger all run in turns, so what a chain needs is a count of turns, never of milliseconds. */
export async function quiet(state: () => string, turns = 3): Promise<void> {
  let last = state();
  for (let still = 0; still < turns; ) {
    await until(() => true);
    const now = state();
    still = now === last ? still + 1 : 0;
    last = now;
  }
}

/** One zero-delay timer turn: what a reply, a resolved promise or a zero timer queued before it runs first. */
export const turn = (): Promise<void> => new Promise((wake) => setTimeout(wake, 0));
