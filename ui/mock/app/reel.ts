// What `clip.ts` and `film.ts` share, apart from `play.ts`: each runs on import, so neither can import the other.
import type { Page } from "playwright-core";

/** The drawn pointer at `x`, `y`, ringed while it presses or holds; run in the page (`page.evaluate`: it closes over nothing). */
export function drawPointer({ x, y, ring }: { x: number; y: number; ring: boolean }): void {
  let pointer = document.getElementById("clip-pointer");
  if (!pointer) {
    pointer = document.createElement("div");
    pointer.id = "clip-pointer";
    pointer.style.cssText = "position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none";
    pointer.innerHTML =
      '<div class="ring" style="position:absolute;left:-17px;top:-17px;width:34px;height:34px;border-radius:50%;border:2px solid rgba(255,255,255,.9);background:rgba(255,255,255,.18)"></div>' +
      '<svg width="22" height="28" viewBox="0 0 22 28" style="position:absolute;left:-2px;top:-2px"><path d="M2 2 L2 22 L7.5 17 L11 25.5 L14.5 24 L11 15.5 L18.5 15.5 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
    document.documentElement.append(pointer);
  }
  pointer.style.transform = `translate(${x}px, ${y}px)`;
  (pointer.querySelector(".ring") as HTMLElement).style.display = ring ? "block" : "none";
}

/** Nodes written into the mock's tree and framed `changed`, as the kernel frames a change: at its path, without the query a
 *  read keys it by; run in the page. */
export function frameNodes(nodes: Record<string, unknown>): void {
  const w = window as unknown as { __tree: Record<string, unknown>; __push: (event: string, data: unknown) => void };
  for (const [path, node] of Object.entries(nodes)) {
    w.__tree[path] = node;
    w.__push("changed", { path: path.split("?")[0] });
  }
}

/**
 * `page`'s clock, from `now` (UTC s) at each document's start, through `Date`, `performance.now`, timers, `requestAnimationFrame`
 * and the document timeline's animations. Free until `window.__freeze()`: it follows real time, so a page loads as it would.
 * Frozen, it moves only by `window.__step(ms)`, which runs the timers due in order, the frame callbacks queued before it and
 * holds every animation at its time; it resolves once the page has drawn the step. Not Playwright's clock: its frames run on
 * a 16 ms grid and it leaves animations on real time.
 */
export async function filmClock(page: Page, now: number): Promise<void> {
  await page.addInitScript(clock, now * 1000);
}

/** Run in the page (`addInitScript`): it closes over nothing. */
function clock(at: number) {
  type Timer = { due: number; every: number | null; run: () => void };
  const w = window as unknown as Window & { __freeze: () => void; __step: (ms: number) => Promise<void> };
  const [RealDate, realNow, realTimeout, realRaf] = [Date, performance.now.bind(performance), setTimeout, requestAnimationFrame];
  const shift = at - realNow();
  let frozen: number | null = null;
  const time = () => frozen ?? realNow();

  class Shifted extends RealDate {
    constructor(...args: [] | [string | number | Date]) {
      super(...((args.length ? args : [time() + shift]) as [number]));
    }
    static override now = () => time() + shift;
  }
  globalThis.Date = Shifted as DateConstructor;
  performance.now = time;

  // A browser reports a callback's throw and runs the rest.
  const call = (run: () => void) => {
    try {
      run();
    } catch (e) {
      reportError(e);
    }
  };

  let ids = 0;
  const timers = new Map<number, Timer>();
  /** Free, a timer is a real one too, which does nothing once the clock is frozen: from then on `__step` runs it. */
  const arm = (id: number, ms: number) =>
    realTimeout(() => {
      const timer = timers.get(id);
      if (frozen !== null || !timer) return;
      fire(id, timer);
      if (timer.every !== null) arm(id, timer.every);
    }, ms);
  const fire = (id: number, timer: Timer) => {
    if (timer.every === null) timers.delete(id);
    else timer.due += timer.every;
    call(timer.run);
  };
  const schedule = (handler: TimerHandler, ms: number | undefined, args: unknown[], repeat: boolean) => {
    const delay = Math.max(0, Number(ms) || 0);
    const run = () => (handler as (...args: unknown[]) => void)(...args);
    timers.set(++ids, { due: time() + delay, every: repeat ? delay : null, run });
    if (frozen === null) arm(ids, delay);
    return ids;
  };
  const clear = (id?: number) => void timers.delete(id ?? 0);
  w.setTimeout = ((handler: TimerHandler, ms?: number, ...args: unknown[]) => schedule(handler, ms, args, false)) as typeof setTimeout;
  w.setInterval = ((handler: TimerHandler, ms?: number, ...args: unknown[]) => schedule(handler, ms, args, true)) as typeof setInterval;
  w.clearTimeout = clear;
  w.clearInterval = clear;

  let frames = new Map<number, FrameRequestCallback>();
  let pumping = false;
  const flush = () => {
    const due = frames;
    frames = new Map();
    const t = time();
    for (const callback of due.values()) call(() => callback(t));
  };
  w.requestAnimationFrame = (callback) => {
    frames.set(++ids, callback);
    if (frozen === null && !pumping) {
      pumping = true;
      realRaf(() => {
        pumping = false;
        if (frozen === null) flush();
      });
    }
    return ids;
  };
  w.cancelAnimationFrame = (id) => void frames.delete(id);

  /** Each animation on the document's timeline, paused when first seen at `t0` holding `c0`: held at `c0 + (now − t0)`. */
  const held = new Map<Animation, { t0: number; c0: number }>();
  const hold = (fresh: boolean) => {
    for (const one of document.getAnimations())
      if (one.timeline === document.timeline && one.playState === "running" && !held.has(one)) {
        // One started since the clock froze starts at 0 at its first step; one running from before keeps its place.
        held.set(one, { t0: frozen!, c0: fresh ? 0 : Number(one.currentTime) });
        one.pause();
      }
    for (const [one, { t0, c0 }] of held) {
      const t = c0 + frozen! - t0;
      if (one.playState === "idle") held.delete(one);
      else if (t >= Number(one.effect?.getComputedTiming().endTime)) {
        held.delete(one);
        one.finish();
      } else one.currentTime = t;
    }
  };

  /** A turn of the event loop: what a step's callback queued (React's render, a promise's chain) runs before the next. */
  const yieldTask = () =>
    new Promise<void>((done) => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => done();
      channel.port2.postMessage(null);
    });
  w.__freeze = () => {
    frozen = realNow();
    hold(false);
  };
  w.__step = async (ms) => {
    await yieldTask();
    hold(true);
    const until = frozen! + ms;
    for (;;) {
      let next: [number, Timer] | undefined;
      for (const entry of timers) if (entry[1].due <= until && (!next || entry[1].due < next[1].due)) next = entry;
      if (!next) break;
      frozen = Math.max(frozen!, next[1].due);
      fire(...next);
      await yieldTask();
    }
    frozen = until;
    flush();
    hold(true);
    await new Promise((drawn) => realRaf(() => realRaf(drawn)));
  };
}
