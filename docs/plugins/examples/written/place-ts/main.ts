import { now, plugin } from "@taji/process";
import { tableFromIPC } from "@uwdata/flechette";

const p = plugin();
const SPAN = 7 * 86_400;

type Bar = { ts_utc: number; knowable: number; close: number; high: number; low: number };
type Scored = { ts_utc: number; score: number };

/** Every 1m bar of `item` in `[first, to)`, walked back one answer at a time. */
async function bars(item: string, first?: number, to?: number): Promise<Bar[]> {
  const found: Bar[] = [];
  const since = first === undefined ? "" : `&from=${first}`;
  let until = to === undefined ? "" : `&to=${to}`;
  let floor: number | undefined;
  for (;;) {
    const answer = await p.get("bars", `symbols=${item}&timeframe=1m${since}${until}`);
    const bytes = Uint8Array.from(atob(answer.body_b64), (c) => c.charCodeAt(0));
    // flechette decodes a timestamp as milliseconds.
    const frame: Bar[] = tableFromIPC(bytes)
      .toArray()
      .map((bar) => ({
        ts_utc: Number(bar.start_dt) / 1000,
        knowable: Number(bar.knowable) / 1000,
        close: Number(bar.close),
        high: Number(bar.high),
        low: Number(bar.low),
      }));
    if (frame.length === 0) return found;
    const oldest = frame.reduce((least, bar) => Math.min(least, bar.knowable), Infinity);
    if (floor !== undefined && oldest >= floor) return found;
    found.push(...frame);
    floor = oldest;
    until = `&to=${oldest - 1}&at=${oldest - 1}`;
  }
}

/** Each bar opening in `[first, to)`, scored where it closed in its range. */
function scored(found: Bar[], first: number, to: number): Scored[] {
  const once = new Map<number, Bar>();
  for (const bar of found) if (!once.has(bar.ts_utc)) once.set(bar.ts_utc, bar);
  return [...once.values()]
    .filter((bar) => bar.ts_utc >= first && bar.ts_utc < to)
    .sort((a, b) => a.ts_utc - b.ts_utc)
    .map((bar) => {
      const place = bar.high > bar.low ? (bar.close - bar.low) / (bar.high - bar.low) : 0.5;
      return { ts_utc: bar.ts_utc, score: Math.round(Math.min(1, Math.max(0, place)) * 10_000) / 10_000 };
    });
}

p.read("place-ts.score", async (ask) => {
  const to = ask.to ?? Math.floor(now());
  const first = Math.max(ask.from ?? 0, to - SPAN);
  return scored(await bars(`${ask.class}:${ask.asked}`, first, to), first, to);
});

p.stream(async (sub) => {
  const rows = scored(await bars(`${sub.class}:${sub.asked}`), 0, Number.MAX_SAFE_INTEGER);
  for (let i = 0; i < rows.length; i += 128) p.push(sub.sub, rows.slice(i, i + 128));
  p.end(sub.sub, 503, "scored once: read it at history");
});

p.run();
