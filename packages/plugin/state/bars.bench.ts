// What a bars frame costs the market socket's `onmessage`: `onRows` over the kernel's stream schema
// (`read::bars_stream_schema`, `vwap` null), 4,096 rows a frame as `ws.rs` chunks history (`HISTORY_ROWS`). The load
// is 30,000 rows, the 30k-bar pane the responsiveness design budgets for; 45 sessions of 1m bars are 17,550 regular
// hours, 43,200 from 04:00 to 20:00. Run in Bun by `bars.bench.test.ts`, in Chrome by `bars.bench.chrome.ts`.
import { Bool, Decimal, makeData, makeVector, Table, TimestampMicrosecond, Utf8, tableToIPC, vectorFromArray } from "apache-arrow";

export const ROWS = 4_096;
export const LOAD = 30_000;

/** The page's `/ws/market` answered `hello`, every later message in `sent`: the market socket the bench drives. */
const sent: { type: string; id: string }[] = [];
class Socket {
  binaryType = "blob";
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  constructor(readonly url: string) {
    queueMicrotask(() => this.onopen?.());
  }
  send(text: string) {
    const ask = JSON.parse(text) as { type: string; id: string };
    if (ask.type !== "auth") return void sent.push(ask);
    const json = new TextEncoder().encode(JSON.stringify({ type: "hello", seq: 0 }));
    const out = new Uint8Array(4 + json.length);
    new DataView(out.buffer).setUint32(0, json.length, true);
    out.set(json, 4);
    this.onmessage?.({ data: out.buffer });
  }
  close() {}
}

function decimals(mantissas: (bigint | null)[]) {
  const words = new Uint32Array(mantissas.length * 4);
  mantissas.forEach((m, i) => {
    const bits = BigInt.asUintN(128, m ?? 0n);
    for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
  });
  const nulls = mantissas.some((m) => m === null) ? Uint8Array.from({ length: Math.ceil(mantissas.length / 8) }, () => 0) : undefined;
  return makeVector(makeData({ type: new Decimal(10, 38, 128), length: mantissas.length, nullCount: nulls ? mantissas.length : 0, data: words, nullBitmap: nulls }));
}

/** `count` one-minute bars from `t0` as the kernel streams them: a random walk near 187 to the cent and a hundredth, volume in shares. */
function frame(t0: number, count: number): Uint8Array {
  let price = 1_875_000;
  const bars = Array.from({ length: count }, (_, i) => {
    price += Math.round((Math.random() - 0.5) * 200);
    const span = Math.round(Math.random() * 300);
    return { t: t0 + i * 60, o: price, h: price + span, l: price - span, c: price + Math.round((Math.random() - 0.5) * span), v: Math.round(Math.random() * 500_000) };
  });
  const cells = (f: (bar: (typeof bars)[number]) => number) => decimals(bars.map((bar) => BigInt(f(bar)) * 1_000_000n));
  const stamps = (shift: number) => makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: count, data: BigInt64Array.from(bars.map((bar) => BigInt(bar.t + shift) * 1_000_000n)) }));
  const table = new Table({
    symbol: vectorFromArray(bars.map(() => "AAPL"), new Utf8()),
    provider: vectorFromArray(bars.map(() => "alpaca"), new Utf8()),
    start_dt: stamps(0),
    knowable: stamps(60),
    open: cells((bar) => bar.o),
    high: cells((bar) => bar.h),
    low: cells((bar) => bar.l),
    close: cells((bar) => bar.c),
    volume: decimals(bars.map((bar) => BigInt(bar.v) * 10_000_000_000n)),
    vwap: decimals(bars.map(() => null)),
    trade_count: decimals(bars.map((bar) => BigInt(Math.round(bar.v / 90)) * 10_000_000_000n)),
    up_volume: decimals(bars.map((bar) => BigInt(Math.round(bar.v / 2)) * 10_000_000_000n)),
    down_volume: decimals(bars.map((bar) => BigInt(Math.round(bar.v / 2)) * 10_000_000_000n)),
    closed: vectorFromArray(bars.map(() => true), new Bool()),
  });
  return tableToIPC(table, "stream");
}

const quantile = (ms: number[], q: number) => [...ms].sort((a, b) => a - b)[Math.min(ms.length - 1, Math.floor(q * ms.length))]!;
const round = (ms: number) => +ms.toFixed(3);

/** One frame's `onRows` 100 times after 20 warm, the load's frames back to back 20 times, ms p50/p95, then the load
 *  again a frame a task as the socket delivers it, `phase` told before and after (Chrome's long animation frames). */
export async function benchBars(phase: (at: "tasks" | "done") => void = () => {}) {
  Object.assign(globalThis, { WebSocket: Socket });
  if (typeof location === "undefined") Object.assign(globalThis, { location: { host: "127.0.0.1:7891" } });
  const { feedBars, onRows } = await import("./bars");
  let held = 0;
  const stop = feedBars("AAPL", "1m", undefined, undefined, undefined, { history: (rows) => (held += rows.length), live: () => {}, status: () => {}, from: () => undefined });
  const task = (ms = 0) => new Promise((wake) => setTimeout(wake, ms));
  await task();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const one = frame(1_700_000_000, ROWS);
  for (let i = 0; i < 20; i++) onRows({ type: "rows", id, history: true, seq: 0 }, one);
  const perFrame: number[] = [];
  for (let i = 0; i < 100; i++) {
    const at = performance.now();
    onRows({ type: "rows", id, history: true, seq: 0 }, one);
    perFrame.push(performance.now() - at);
  }
  const chunks = Array.from({ length: Math.ceil(LOAD / ROWS) }, (_, k) => frame(1_700_000_000 + k * ROWS * 60, Math.min(ROWS, LOAD - k * ROWS)));
  const loads: number[] = [];
  for (let i = 0; i < 20; i++) {
    const at = performance.now();
    chunks.forEach((chunk, k) => onRows({ type: "rows", id, history: true, load: k === 0, seq: 0 }, chunk));
    loads.push(performance.now() - at);
  }
  await task(200);
  phase("tasks");
  const tasked: number[] = [];
  for (let k = 0; k < chunks.length; k++) {
    await task();
    const at = performance.now();
    onRows({ type: "rows", id, history: true, load: k === 0, seq: 0 }, chunks[k]!);
    tasked.push(round(performance.now() - at));
  }
  await task(200);
  phase("done");
  stop();
  return {
    frame_rows: ROWS,
    frame_bytes: one.length,
    frame_ms_p50: round(quantile(perFrame, 0.5)),
    frame_ms_p95: round(quantile(perFrame, 0.95)),
    frame_ms_max: round(Math.max(...perFrame)),
    load_rows: LOAD,
    load_frames: chunks.length,
    load_ms_p50: round(quantile(loads, 0.5)),
    load_ms_p95: round(quantile(loads, 0.95)),
    load_tasked_ms: tasked,
    held,
  };
}
