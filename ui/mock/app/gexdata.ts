// The GEX scene's figures: the last 56 bars of an SPX 5m session and a small made-up book of SPX options, priced with
// Black-Scholes gamma the way the plugin's model is (USD per 1% move, calls long to dealers and puts short), so the lines,
// profile, curve, net plot, card and expiries all agree. Pure arithmetic, no randomness. Mock only: no kernel figure.
import type { Row } from "@taji/plugin";

const OPEN = Date.UTC(2026, 8, 30, 13, 30) / 1000;
const BARS = 76;
const PATH: [number, number][] = [[0, 5998], [10, 6010], [20, 5985], [30, 5962], [38, 5956], [48, 5990], [58, 6025], [66, 6043], [75, 6021]];
const at = (i: number) => {
  const k = PATH.findIndex(([x]) => x >= i);
  const [x0, y0] = PATH[Math.max(k - 1, 0)]!;
  const [x1, y1] = PATH[k]!;
  return x1 === x0 ? y1 : y0 + ((y1 - y0) * (i - x0)) / (x1 - x0);
};
const close = (i: number) => Number((at(i) + 3 * Math.sin(i * 1.3) + 2 * Math.sin(i / 2.3)).toFixed(2));

const SKIP = 20;
export const ROWS: Row[] = Array.from({ length: BARS }, (_, i) => {
  const o = i === 0 ? 5997.5 : close(i - 1);
  const c = i === BARS - 1 ? 6021.4 : close(i);
  const reach = 1.2 + 2.2 * Math.abs(Math.sin(i * 0.9));
  return {
    t: OPEN + i * 300,
    o,
    h: Number((Math.max(o, c) + reach).toFixed(2)),
    l: Number((Math.min(o, c) - reach).toFixed(2)),
    c,
    v: 0,
    ...(i === BARS - 1 ? { closed: false } : {}),
  };
}).map((r) => ({ ...r, v: 90_000 + ((Math.round(r.t / 300) * 7919) % 160_000) })).slice(SKIP);

export const SPOT = ROWS.at(-1)!.c;

/** Days to expiry and the weight of its open interest. */
const EXPIRIES = [
  { label: "Sep 30", days: 0, w: 1.0, p: 1 },
  { label: "Oct 1", days: 1, w: 0.45, p: 1 },
  { label: "Oct 2", days: 2, w: 0.4, p: 1.0 },
  { label: "Oct 5", days: 5, w: 0.35, p: 1.05 },
  { label: "Oct 9", days: 9, w: 0.6, p: 1.1 },
  { label: "Oct 16", days: 16, w: 1.5, p: 1.45 },
  { label: "Oct 30", days: 30, w: 1.2, p: 1.3 },
  { label: "Nov 20", days: 51, w: 1.1, p: 1.5 },
  { label: "Dec 18", days: 79, w: 1.8, p: 1.1 },
  { label: "Mar 19", days: 170, w: 1.4, p: 1.0 },
];
const bucketOf = (days: number) => (days === 0 ? 0 : days <= 7 ? 1 : days <= 30 ? 2 : days <= 60 ? 3 : days <= 120 ? 4 : 5);

const STEP = 5;
const STRIKES = Array.from({ length: 121 }, (_, i) => 5700 + i * STEP);
const bump = (k: number, centre: number, width: number) => Math.exp(-(((k - centre) / width) ** 2));
const callOI = (k: number) =>
  (0.4 * bump(k, 6040, 120) + 1.45 * bump(k, 6000, 7) + 0.95 * bump(k, 6050, 7) + 0.7 * bump(k, 6100, 7) + 0.4 * bump(k, 6025, 6) + 0.3 * bump(k, 5975, 6) + 0.9 * bump(k, 6075, 6) + 0.8 * bump(k, 6150, 6)) * (k % 25 === 0 ? 1 : 0.35);
const putOI = (k: number) =>
  (0.45 * bump(k, 5930, 120) + 1.1 * bump(k, 5950, 7) + 1.0 * bump(k, 5900, 7) + 0.7 * bump(k, 5850, 7) + 0.5 * bump(k, 5925, 6) + 0.5 * bump(k, 5975, 6) + 0.3 * bump(k, 6000, 6)) * (k % 25 === 0 ? 1 : 0.35);
const iv = (k: number, days: number) => (k < 6000 ? 0.135 + 0.00028 * (6000 - k) : 0.135 - 0.00004 * (k - 6000)) * (days === 0 ? 1.12 : 1);
const OI_SCALE = 1_320;
const pdf = (x: number) => Math.exp(-0.5 * x * x) / Math.sqrt(2 * Math.PI);

/** One contract's dollar gamma per 1% move at `spot`, in billions. */
function gex(spot: number, k: number, days: number, oi: number): number {
  const t = Math.max(days, 0.3) / 365;
  const sigma = iv(k, days);
  const d1 = (Math.log(spot / k) + (0.04 + 0.5 * sigma * sigma) * t) / (sigma * Math.sqrt(t));
  return (pdf(d1) / (spot * sigma * Math.sqrt(t))) * oi * 100 * spot * spot * 0.01 / 1e9;
}
const book = STRIKES.flatMap((k) => EXPIRIES.map((e) => ({ k, e, calls: callOI(k) * e.w * OI_SCALE, puts: putOI(k) * e.w * e.p * OI_SCALE })));
const netAt = (spot: number) => book.reduce((sum, c) => sum + gex(spot, c.k, c.e.days, c.calls) - gex(spot, c.k, c.e.days, c.puts), 0);

type Strike = { k: number; net: number; calls: number; puts: number; buckets: number[] };
const PROFILE: Strike[] = STRIKES.map((k) => {
  const buckets = [0, 0, 0, 0, 0, 0];
  let calls = 0;
  let puts = 0;
  for (const c of book.filter((one) => one.k === k)) {
    const [up, down] = [gex(SPOT, k, c.e.days, c.calls), gex(SPOT, k, c.e.days, c.puts)];
    buckets[bucketOf(c.e.days)]! += up - down;
    calls += up;
    puts += down;
  }
  return { k, net: calls - puts, calls, puts: -puts, buckets };
});

/** Net exposure at a hypothetical spot, every 0.25% over 15% each way. */
const CURVE = Array.from({ length: 121 }, (_, i) => {
  const s = Number((SPOT * (0.85 + i * 0.0025)).toFixed(2));
  return { s, net: netAt(s) };
});
const crossing = CURVE.findIndex((p, i) => i > 0 && CURVE[i - 1]!.net < 0 && p.net >= 0);
const [lo, hi] = [CURVE[crossing - 1]!, CURVE[crossing]!];

const by = <T>(rows: T[], value: (row: T) => number) => rows.reduce((best, row) => (value(row) > value(best) ? row : best));
const payout = (settle: number) => book.reduce((sum, c) => sum + Math.max(settle - c.k, 0) * c.calls + Math.max(c.k - settle, 0) * c.puts, 0);

export const LEVELS = {
  flip: Number((lo.s + ((hi.s - lo.s) * -lo.net) / (hi.net - lo.net)).toFixed(1)),
  callWall: by(PROFILE.filter((p) => p.k > SPOT), (p) => p.calls).k,
  putWall: by(PROFILE.filter((p) => p.k <= SPOT), (p) => -p.puts).k,
  magnet: by(PROFILE, (p) => Math.abs(p.net)).k,
  maxPain: STRIKES.reduce((best, k) => (payout(k) < payout(best) ? k : best)),
};

/** The net plot: the book repriced at each bar's close. */
export const NET_SERIES = ROWS.map((r) => Number(netAt(r.c).toFixed(3)));

export const EXPIRY_NET = EXPIRIES.map((e) => {
  const mine = book.filter((c) => c.e === e);
  const calls = mine.reduce((sum, c) => sum + gex(SPOT, c.k, e.days, c.calls), 0);
  const puts = mine.reduce((sum, c) => sum + gex(SPOT, c.k, e.days, c.puts), 0);
  return { label: e.label, days: e.days, net: calls - puts, calls, puts: -puts };
});

const sum = (rows: Strike[], pick: (row: Strike) => number) => rows.reduce((total, row) => total + pick(row), 0);
export const CARD = {
  net: sum(PROFILE, (p) => p.net),
  sameDay: sum(PROFILE, (p) => p.buckets[0]!),
  calls: sum(PROFILE, (p) => p.calls),
  puts: sum(PROFILE, (p) => p.puts),
  above: sum(PROFILE.filter((p) => p.k > SPOT), (p) => p.net),
  below: sum(PROFILE.filter((p) => p.k <= SPOT), (p) => p.net),
};

const B = 1e9;
const LAST = ROWS.at(-1)!.t;
const list = (pick: (row: Strike) => number) => PROFILE.map((p) => pick(p) * B);
/** `taji-gex`'s products as the plugin serves them, in USD per 1% move: `levels` at each bar, `strikes` and `curve` at the last. */
export const PRODUCTS: Record<string, Record<string, unknown>[]> = {
  "taji-gex.levels": ROWS.map((r, i) => ({
    ts_utc: r.t,
    spot: r.c,
    net: NET_SERIES[i]! * B,
    calls: CARD.calls * B,
    puts: CARD.puts * B,
    same_day: CARD.sameDay * B,
    above_spot: CARD.above * B,
    below_spot: CARD.below * B,
    flip: LEVELS.flip,
    call_wall: LEVELS.callWall,
    put_wall: LEVELS.putWall,
    magnet: LEVELS.magnet,
    max_pain: LEVELS.maxPain,
  })),
  "taji-gex.strikes": [
    {
      ts_utc: LAST,
      price: PROFILE.map((p) => p.k),
      value: list((p) => p.net),
      calls: list((p) => p.calls),
      puts: list((p) => p.puts),
      ...Object.fromEntries(["d0", "d1_7", "d8_30", "d31_60", "d61_120", "d121"].map((name, b) => [name, list((p) => p.buckets[b]!)])),
    },
  ],
  "taji-gex.curve": [{ ts_utc: LAST, price: CURVE.map((p) => p.s), value: CURVE.map((p) => p.net * B) }],
};
