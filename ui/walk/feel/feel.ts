// `feel_walk.sh`'s drive: Taji's own window on a busy desk, each everyday act timed as a person would feel it. An act's `ack` is
// the browser's own Event Timing of its input (press to next paint), `done` the press to the first frame holding what it was
// for, `block` its longest long-animation-frame's blocking time, `shift` what moved with no input behind it. A stream's row
// is what a second of it costs: main-thread task time, script, layouts, style recalculations, frames past 1.5 of the
// display's own. One JSON row each in `feel.json`; a line past its budget is `OVER`.
//
//   bun walk/feel/feel.ts <base url> <out dir>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN, GATE_TOKEN; FEEL_ONLY=<regex>)
import { writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { loadavg } from "node:os";
import { join } from "node:path";
import { _electron, type CDPSession, type Page } from "playwright-core";
import { within } from "../within";

const [base, out] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "", FEEL_ONLY = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const only = new RegExp(FEEL_ONLY);
const sleep = (ms: number) => new Promise((wake) => setTimeout(wake, ms));
const eid = (name: string) => `[data-eid="${name}"]`;

async function call<T = Record<string, unknown>>(path: string, body?: unknown): Promise<T> {
  const r = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { "x-taji-token": TOKEN, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = (await r.json().catch(() => null)) as T;
  if (!r.ok) console.log(`NOTE ${path}: ${r.status} ${JSON.stringify(answer).slice(0, 300)}`);
  return answer;
}

type Row = Record<string, string | number | null | undefined | boolean>;
const rows: Row[] = [];
let over = 0;
const say = (row: Row, past: string[]) => {
  rows.push({ ...row, over: past.join(",") || undefined });
  if (past.length) over++;
  const { name, ...rest } = row;
  console.log(`${past.length ? "OVER" : "ok  "} ${String(name).padEnd(34)} ${Object.entries(rest).filter(([, v]) => v !== undefined).map(([k, v]) => `${k}=${v}`).join(" ")}${past.length ? `   past ${past.join(", ")}` : ""}`);
};

/** What the page keeps for the walk. */
const PROBE = () => {
  type Late = { at: number; ms: number; block: number; by: string[] };
  const kept = { events: [] as { name: string; at: number; ms: number; wait: number; run: number }[], late: [] as Late[], shift: 0, moved: [] as string[], press: 0 };
  (window as unknown as { feel: typeof kept }).feel = kept;
  const watch = (type: string, seen: (e: never) => void, more = {}) => {
    try {
      new PerformanceObserver((list) => list.getEntries().forEach((e) => seen(e as never))).observe({ type, buffered: true, ...more });
    } catch {}
  };
  watch("event", (e: PerformanceEventTiming) => void kept.events.push({ name: e.name, at: e.startTime, ms: e.duration, wait: e.processingStart - e.startTime, run: e.processingEnd - e.processingStart }), { durationThreshold: 16 });
  watch("long-animation-frame", (e: PerformanceEntry & { blockingDuration: number; scripts: { invoker: string; sourceFunctionName: string; sourceURL: string; duration: number; forcedStyleAndLayoutDuration: number }[] }) =>
    void kept.late.push({ at: e.startTime, ms: e.duration, block: e.blockingDuration, by: [...e.scripts].sort((a, b) => b.duration - a.duration).slice(0, 3).map((s) => `${Math.round(s.duration)}ms ${s.invoker}/${s.sourceFunctionName}@${s.sourceURL.split("/").pop()} forced ${Math.round(s.forcedStyleAndLayoutDuration)}`) }));
  watch("layout-shift", (e: PerformanceEntry & { value: number; hadRecentInput: boolean; sources: { node: Element | null }[] }) => {
    kept.shift += e.hadRecentInput ? 0 : e.value;
    for (const s of e.sources) if (s.node instanceof Element) kept.moved.push(s.node.closest("[data-eid]")?.getAttribute("data-eid") ?? s.node.tagName);
  });
  for (const type of ["pointerdown", "keydown", "wheel"]) addEventListener(type, (e) => void (kept.press ||= e.timeStamp), { capture: true, passive: true });
};
type Kept = { events: { name: string; at: number; ms: number; wait: number; run: number }[]; late: { at: number; ms: number; block: number; by: string[] }[]; shift: number; moved: string[]; press: number };

const main = async () => {
  // ── the desks: one busy, one plain ─────────────────────────────────────────
  const first = (await call<{ id: string; active: boolean }[]>("/read/desks")).find((d) => d.active)!;
  const busy = first.id;
  const chart = 1;
  const symbols = Array.from({ length: 50 }, (_, n) => `equity:L${String(n).padStart(2, "0")}`);
  await call(`/verb/desk/${busy}/watchlist/create`, { name: "Busy" });
  for (const symbol of symbols) await call(`/verb/desk/${busy}/watchlist/add`, { symbol });
  const sma = await call<{ id: string; indicator: { defaults: unknown } }>("/read/catalog/indicator/sma");
  await call(`/verb/desk/${busy}/chart/${chart}/add_indicator`, { pane_id: chart, definition: sma.id, params: sma.indicator.defaults });
  for (const kind of (process.env.FEEL_PANES ?? "watchlist,chart,chart,book,notes").split(",")) await call(`/verb/desk/${busy}/layout/add_pane`, { kind });
  const panes = (await call<{ panes: { paneId: number; kind: string }[] }>(`/read/desk/${busy}/layout`)).panes;
  let n = 1;
  for (const pane of panes) if (pane.kind === "chart" && pane.paneId !== chart) await call(`/verb/desk/${busy}/chart/${pane.paneId}/set_symbol`, { pane_id: pane.paneId, symbol: symbols[n++] });
  const plain = await call<{ id?: string; desk?: string }>("/verb/desks/new", { name: "Plain" });
  console.log("NOTE panes", panes.map((p) => p.kind).join(" "), "plain", JSON.stringify(plain).slice(0, 80), "load", loadavg()[0].toFixed(0));
  await call(`/verb/desk/${busy}/switch`, {});
  for (const pane of panes) if (pane.kind === "chart") await call(`/verb/desk/${busy}/chart/${pane.paneId}/set_timeframe`, { pane_id: pane.paneId, timeframe: "1m" });

  // ── the window ─────────────────────────────────────────────────────────────
  const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
  const launched = performance.now();
  const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron");
  const page = await within(app.firstWindow(), 60_000, "the first window");
  const faults: string[] = [];
  page.on("pageerror", (e) => faults.push((e.stack ?? String(e)).split("\n").slice(0, 5).join(" < ").slice(0, 600)));
  page.on("console", (m) => m.type() === "error" && faults.push(m.text().slice(0, 300)));
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const opened = performance.now() - launched;
  await page.waitForSelector(eid("grid"), { timeout: 60_000 });
  const desk = performance.now() - launched;
  await page.waitForSelector("canvas[data-bars]:not([data-bars='0'])", { timeout: 60_000 });
  say({ name: "launch", window: Math.round(opened), desk: Math.round(desk), bars: Math.round(performance.now() - launched) }, desk > 3000 ? ["desk 3000"] : []);
  await page.evaluate(PROBE);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  await page.setViewportSize({ width: 1600, height: 1000 }).catch(() => {});
  await sleep(3000);
  await page.screenshot({ path: join(out, "busy.png") });
  writeFileSync(join(out, "eids.txt"), (await page.evaluate(() => [...new Set([...document.querySelectorAll("[data-eid]")].map((e) => `${e.getAttribute("data-eid")}\t${e.tagName}\t${(e.getAttribute("aria-label") ?? "").slice(0, 60)}`))].sort())).join("\n"));
  if (process.env.FEEL_SCRIPT) await (await import(process.env.FEEL_SCRIPT)).default({ page, app, cdp, act, stream, call, sleep, eid, busy, plain, panes, out, base, say });
  else await (await import("./acts")).default({ page, app, cdp, act, stream, call, sleep, eid, busy, plain, panes, out, base, say });
  if (faults.length) console.log("NOTE page errors", [...new Set(faults)].slice(0, 8).join("\n     "));
  writeFileSync(join(out, "feel.json"), JSON.stringify({ load: loadavg(), rows, faults }, null, 1));
  await app.close().catch(() => {});
};

export type Budget = { ack?: number; done?: number };
/** One act: `press` it, then until `shown` (a page predicate's source) holds after a painted frame. */
async function act(page: Page, name: string, press: () => Promise<unknown>, shown: string | null, { ack = 50, done = 100 }: Budget = {}, times = 1, between?: () => Promise<unknown>) {
  if (!only.test(name)) return;
  const acks: number[] = [], dones: (number | null)[] = [], blocks: number[] = [];
  let shift = 0;
  let why = "";
  let moved: string[] = [];
  for (let i = 0; i < times; i++) {
    await sleep(350);
    await page.evaluate(() => {
      const feel = (window as unknown as { feel: Kept }).feel;
      Object.assign(feel, { events: [], late: [], shift: 0, moved: [], press: 0 });
    });
    const waited = shown === null ? Promise.resolve(null) : page.evaluate(
      ([shown]) => new Promise<number | null>((done) => {
        const holds = new Function(`return (${shown})`) as () => unknown;
        const feel = (window as unknown as { feel: Kept }).feel;
        const until = performance.now() + 8000;
        const look = () => {
          if (feel.press && holds()) return void requestAnimationFrame(() => setTimeout(() => done(performance.now() - feel.press)));
          if (performance.now() > until) return done(null);
          requestAnimationFrame(look);
        };
        look();
      }), [shown] as const);
    await press().catch((e) => console.log(`NOTE ${name}: ${String(e).split("\n")[0]}`));
    dones.push(await waited);
    await sleep(250);
    const kept = await page.evaluate(() => (window as unknown as { feel: Kept }).feel);
    acks.push(Math.max(0, ...kept.events.filter((e) => /^(pointer(down|up)|key(down|up)|click|input|mouse(down|up))$/.test(e.name)).map((e) => e.ms)));
    const worst = kept.late.sort((a, b) => b.ms - a.ms)[0];
    blocks.push(worst?.block ?? 0);
    if (worst && !why) why = `${Math.round(worst.ms)}ms: ${worst.by.join(" | ")}`;
    shift += kept.shift;
    moved = moved.concat(kept.moved);
    if (between) await between();
  }
  const mid = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)] ?? 0;
  const got = dones.filter((d): d is number => d !== null);
  const row = { name, ack: Math.round(mid(acks)), ackMax: Math.round(Math.max(...acks)), done: shown === null ? undefined : got.length ? Math.round(mid(got)) : "never", doneMax: got.length > 1 ? Math.round(Math.max(...got)) : undefined, block: Math.round(Math.max(...blocks)), shift: shift > 0.001 ? shift.toFixed(3) : undefined, moved: shift > 0.001 ? [...new Set(moved)].slice(0, 4).join("+") : undefined, why: why || undefined };
  const past: string[] = [];
  if (row.ack > ack) past.push(`ack ${ack}`);
  if (shown !== null && (got.length < times || mid(got) > done)) past.push(`done ${done}`);
  say(row, past);
}

const COUNTS = ["TaskDuration", "ScriptDuration", "LayoutDuration", "RecalcStyleDuration", "LayoutCount", "RecalcStyleCount"] as const;
/** What `during` costs the page a second. */
async function stream(page: Page, cdp: CDPSession, name: string, during: () => Promise<unknown>, perFrame = 8.3) {
  if (!only.test(name)) return;
  const read = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value])) as Record<string, number>;
  await page.evaluate(() => {
    const feel = (window as unknown as { feel: Kept & { frames?: number[]; run?: boolean } }).feel;
    Object.assign(feel, { events: [], late: [], shift: 0, moved: [], frames: [], run: true });
    let last = performance.now();
    const tick = (now: number) => {
      feel.frames!.push(now - last);
      last = now;
      if (feel.run) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const before = await read();
  const from = performance.now();
  await during();
  const seconds = (performance.now() - from) / 1000;
  const after = await read();
  const kept = await page.evaluate(() => {
    const feel = (window as unknown as { feel: Kept & { frames: number[]; run: boolean } }).feel;
    feel.run = false;
    return { ...feel, frames: feel.frames.slice(1) };
  });
  const d = Object.fromEntries(COUNTS.map((k) => [k, (after[k]! - before[k]!) / seconds]));
  const sorted = [...kept.frames].sort((a, b) => a - b);
  const beat = sorted[Math.floor(sorted.length / 4)] ?? 16.7;
  const fps = kept.frames.length / seconds;
  const task = d.TaskDuration! * 1000;
  const worst = kept.late.sort((a, b) => b.ms - a.ms)[0];
  const row = {
    name, secs: seconds.toFixed(1), fps: Math.round(fps), missed: `${Math.round((100 * kept.frames.filter((f) => f > beat * 1.5).length) / Math.max(1, kept.frames.length))}%`,
    p99: Math.round(sorted[Math.floor(sorted.length * 0.99)] ?? 0), taskMsPerS: Math.round(task), msPerFrame: (task / Math.max(1, fps)).toFixed(1), script: Math.round(d.ScriptDuration! * 1000), layout: Math.round(d.LayoutDuration! * 1000), style: Math.round(d.RecalcStyleDuration! * 1000),
    layouts: Math.round(d.LayoutCount!), styles: Math.round(d.RecalcStyleCount!), heapMB: Math.round(after.JSHeapUsedSize! / 1e6), nodes: after.Nodes, shift: kept.shift > 0.001 ? kept.shift.toFixed(3) : undefined, moved: kept.shift > 0.001 ? [...new Set(kept.moved)].slice(0, 4).join("+") : undefined,
    why: worst ? `${Math.round(worst.ms)}ms: ${worst.by.join(" | ")}` : undefined,
  };
  say(row, task / Math.max(1, fps) > perFrame ? [`${perFrame} ms a frame`] : []);
}
export type Drive = { page: Page; app: Awaited<ReturnType<typeof _electron.launch>>; cdp: CDPSession; act: typeof act; stream: typeof stream; call: typeof call; sleep: typeof sleep; eid: typeof eid; busy: string; plain: { id?: string; desk?: string }; panes: { paneId: number; kind: string }[]; out: string; base: string; say: typeof say };

await within(main(), 600_000, "the feel walk").then(() => process.exit(Math.min(over, 99)), (e) => {
  writeFileSync(join(out, "feel.json"), JSON.stringify({ load: loadavg(), rows }, null, 1));
  console.log(`FAIL the walk: ${e?.stack ?? e}`);
  process.exit(99);
});
