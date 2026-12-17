// The pan's glide after a drag let go with speed, the kinetic scroll, pure: the pointer's samples, the speed it was let
// go at, and the glide that speed starts. The bars move as a body on viscous friction, dv/dt = −v/τ.

/** Speeds in px a ms, times in ms. */
export const KINETIC = {
  /** The friction's time constant: a glide is 95% done in 3τ = 0.75 s, over before the eye moves on to read the bars. */
  tau: 250,
  /** The release speed is the pointer's over its last 50 ms (three frames at 60 Hz): the hand as it let go, not as the
   *  throw began, and wide enough that one report's ms of jitter moves it 2%. */
  span: 50,
  /** A moving pointer reports every frame, so a newest sample this much older than the release, three 60 Hz frames
   *  silent, is a hand that stopped before letting go: no glide. */
  still: 50,
  /** Under this a drag was placing the bars, not throwing them (a plot's width in about 4 s): a glide would carry them
   *  0.3·τ = 75 px past where they were set. */
  minSpeed: 0.3,
  /** The hardest throw travels 6·τ = 1,500 px in all, about a wide plot's width, so no fling loses more than a screen. */
  maxSpeed: 6,
  /** The glide ends at this speed, 1 px every three frames at 60 Hz, which reads as stopped; the 0.02·τ = 5 px left it
   *  stops short of rather than crawl on. */
  endSpeed: 0.02,
} as const;

/** The pointer's x at time `t` (ms). */
export type Sample = { t: number; x: number };

type Report = { timeStamp: number; clientX: number };

/**
 * The samples, newest first, with the move `e` taken: each report it coalesced (a fast pointer's between frames) at the
 * report's own time, which the handler's clock would bunch at the frame. Kept back to the first sample `span` older than
 * the newest, the reference the release speed reads from.
 */
export function sampled(samples: readonly Sample[], e: Report & { getCoalescedEvents?: () => Report[] }): Sample[] {
  const reports = e.getCoalescedEvents?.() ?? [];
  const next = [...(reports.length ? reports : [e])].reverse().map((one) => ({ t: one.timeStamp, x: one.clientX }));
  const all = [...next, ...samples];
  const t = all[0]!.t;
  const reach = all.findIndex((one) => t - one.t >= KINETIC.span);
  return reach < 0 ? all : all.slice(0, reach + 1);
}

/**
 * The speed a drag ended by `end` glides on, in px a ms (positive moves the bars right), or null for none: the pointer's
 * velocity over its last `span`, from the kept reference to its newest sample. Null for a `pointercancel` (the browser
 * took the gesture: nothing was let go), a newest sample more than `still` before the release (a pause before letting
 * go), or a speed under `minSpeed`; held to `maxSpeed`.
 */
export function releaseSpeed(samples: readonly Sample[], end: { type: string; timeStamp: number }): number | null {
  const [newest, oldest] = [samples[0], samples.at(-1)];
  if (end.type !== "pointerup" || !newest || !oldest || end.timeStamp - newest.t > KINETIC.still || !(newest.t > oldest.t)) return null;
  const v = (newest.x - oldest.x) / (newest.t - oldest.t);
  return Math.abs(v) < KINETIC.minSpeed ? null : Math.sign(v) * Math.min(Math.abs(v), KINETIC.maxSpeed);
}

/**
 * The glide from a release at `speed` px a ms: at `t` ms after it, the px moved since, `speed · τ · (1 − e^(−t/τ))`
 * (`speed · τ` in all), and whether its speed has fallen under `endSpeed`.
 */
export function glider(speed: number): (t: number) => { moved: number; done: boolean } {
  const { tau, endSpeed } = KINETIC;
  return (t) => {
    const left = Math.exp(-Math.max(t, 0) / tau);
    return { moved: speed * tau * (1 - left), done: Math.abs(speed) * left < endSpeed };
  };
}

/**
 * A glide running when the pane's loaded window changes, whether its stopping place is kept: a reread of the same series
 * holds where it stopped (framed again there, committed once still); another symbol, timeframe or brick style keeps
 * nothing, as the old window's indices name none of the new bars, and takes the default frame uncommitted.
 */
export const keptOnReread = (swapped: boolean, rebricked: boolean): boolean => !swapped && !rebricked;
