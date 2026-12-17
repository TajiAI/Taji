// The trading panel's word on how fresh the venue's read is, off the account node.
import { clockIn } from "@taji/kit/state/time";

export type Freshness = { text: string; tone: "quiet" | "warn" };

type Read = { as_of: string | null; paused_until: string | null; refresh_failed: { at: string; why: string } | null };

/** A read older than this is shown as a warning. */
const STALE_MS = 120_000;

/** How often freshness consumers re-read the clock (`useNow`). */
export const FRESHNESS_TICK_MS = 15_000;

/** What the trading panel says beside the readouts, off the account node, at `now` (ms), in `zone`. */
export function freshness(a: Read, now: number, zone: string): Freshness | null {
  const time = (at: string) => clockIn(zone)(Date.parse(at));
  if (a.refresh_failed) return { text: `Not refreshed since ${time(a.refresh_failed.at)} · ${a.refresh_failed.why}`, tone: "warn" };
  if (a.paused_until && Date.parse(a.paused_until) > now) return { text: `Venue paused until ${time(a.paused_until)}`, tone: "warn" };
  if (a.as_of) return { text: `As of ${time(a.as_of)}`, tone: now - Date.parse(a.as_of) > STALE_MS ? "warn" : "quiet" };
  return null;
}

/** The worst of several accounts' freshness: a warn beats a quiet, a word beats none. */
export function worst(all: (Freshness | null)[]): Freshness | null {
  return all.find((f) => f?.tone === "warn") ?? all.find((f) => f !== null) ?? null;
}
