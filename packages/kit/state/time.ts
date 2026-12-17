// Time stamps in the display zone (`useDisplayTz`), shared by every surface.
import { useEffect, useState } from "react";

/**
 * Epoch ms, re-read on each whole `periodMs` of the clock so freshness, calendar and age labels turn without another
 * re-render, and every clock on screen turns at the same instant rather than each on its own mount's phase.
 */
export function useNow(periodMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const next = () => {
      timer = setTimeout(() => {
        setNow(Date.now());
        next();
      }, periodMs - (Date.now() % periodMs));
    };
    next();
    return () => clearTimeout(timer);
  }, [periodMs]);
  return now;
}

/** A clock time in `timeZone`: `3:45 PM`. */
export function clockIn(timeZone: string): (ms: number) => string {
  const time = new Intl.DateTimeFormat("en-US", { timeZone, hour: "numeric", minute: "2-digit", hour12: true });
  return (ms) => time.format(ms);
}

/** The as-of stamp in `timeZone`: `Wed, Sep 30 · 3:45 PM`, off epoch seconds. */
export function asOfIn(timeZone: string): (t: number) => string {
  const day = new Intl.DateTimeFormat("en-US", { timeZone, weekday: "short", month: "short", day: "numeric" });
  const time = clockIn(timeZone);
  return (t) => `${day.format(t * 1000)} · ${time(t * 1000)}`;
}
