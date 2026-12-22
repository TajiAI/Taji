// When a `/ws/market` stream is asked again. A lapse or a refusal ends the kernel's stream for good, so it is asked a
// second after a lapse, doubling to half a minute until a row comes, and half a minute after a refusal with no lapse
// before it.
const LAPSE_MS = 1_000;
const REFUSED_MS = 30_000;

/** `framed` a row came: nothing is asked again. `lapsing` it lapsed and no row came since. `stop` drops the one pending. */
export type Retry = { lapsed(): void; refused(): void; framed(): void; lapsing(): boolean; stop(): void };

/** `ask` run once at each due time, one pending at a time. */
export function retry(ask: () => void): Retry {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let next = LAPSE_MS;
  const after = (ms: number) => {
    timer = setTimeout(() => {
      timer = null;
      ask();
    }, ms);
  };
  const lapsing = () => next > LAPSE_MS;
  const lapsed = () => {
    if (timer !== null) return;
    after(next);
    next = Math.min(next * 2, REFUSED_MS);
  };
  const stop = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  return {
    lapsed,
    lapsing,
    stop,
    refused() {
      if (lapsing()) lapsed();
      else if (timer === null) after(REFUSED_MS);
    },
    framed() {
      stop();
      next = LAPSE_MS;
    },
  };
}
