// The chart's speed against its budgets on the `chart-perf` scene, page-side:
// five rounds of each act read off the page's `chart:<act>` measures (`chart:first_bars` with where its time went),
// frame times through a drag and a wheel, whether a settled window holds, whether a settled chart's own code schedules no
// animation frame (`chart idle wakes`; the orb's resting loop is outside it), that
// watchlist quotes of a symbol the pane does not show land on the watchlist's row (`chart-perf-watch`) and commit the
// pane 0 times, and that ticks of an indicator-free chart (`canvas-popup`) commit it 0 times. Beside them, printed and not yet gated: a drawing placed
// by ⌥H and dragged (`chart:draw`, `draw-placed`), the provider page's data
// switch (`chart:switch`, `connections-alpaca`), and the pane's first frame with every read stalled. Then the
// draw budget (`drawRounds`): on `draw-placed`, a 40-step pan, then a trendline
// drawn by ⌥T, a press, a 40-step drag and a release, ROUNDS each, the drag's
// frame p95 held to DRAW_RATIO × the pan's and the Pane's commits through the
// moves to 0; PERF_CPU=<n> throttles the page's CPU n× for those rounds and
// the flag's (CDP `Emulation.setCPUThrottlingRate`), named in each row; printed as `info`
// unless PERF_GATE=1, which makes them rows like the rest. On a production
// build, as the window runs it: the dev server's React (StrictMode's double
// renders, per-element owner stacks) about doubles every act.
//
//   [PERF_CPU=4] [PERF_GATE=1] bun run mock/app/perf.ts <out.json>     exit code = FAIL count
//
// `--electron` is the 120 Hz gate instead: the worktree's Electron on the built-in display, the page's rAF idle (about
// 8.3 ms, else the run stops: ProMotion is off or capped), then a drag and a wheel on `chart-perf` (one pane),
// `chart-perf-4` (four panes) and `chart-perf` with ticks arriving, each held to at most MISSED_FRACTION of its
// frames over MISSED_MS and none over FRAME_MAX_120. A miss is reported with its slowest frames and the long animation frames behind them, not fixed.
// Then `chart idle wakes` and `watchlist ticks` and `bare ticks` as above; `own
// ticks`, which ticks the shown symbol at LOAD_TICKS_PER_S and holds the pane's renders to OWN_RENDERS_PER_TICK a tick; `four panes live
// ticks`, which holds `chart-perf-4`'s drag and wheel to the same rule while all four tick at that rate; and
// `draw` is the draw budget's rounds on `draw-placed`, the drag also held to the miss rule (PERF_CPU throttles it).
//
// On the page, beside them, the heatmap's cases (`HEAT_CASES`): the `heatmap-day` scene (23 hours
// of book columns) panned as the pan case pans, but three round trips of 480 px (a few hundred frames for a p95 to rest on), alone,
// with 4 depth rows a second pushed through the mock's `__product` and, on `heatmap-day-bubbles`, with 20 prints a second; held to the
// pan's budget (FRAME_P95, FRAME_MAX), printed as `info` unless PERF_GATE=1 makes them rows, the draw rows' way.
//
// Both modes also print, gating nothing, the frame cases (`FRAME_CASES`): a crosshair sweep and a wheel zoom over the
// chart of `canvas-trading` at rest, with the dock and the window's composer shown, and of `canvas-popup` with ticks
// arriving; p50, p95, max and the frames over a missed refresh (MISSED_MS here, FRAME_P95 on the page's 60 Hz), the
// base's against the tip's.
//
//   [PERF_CPU=4] bun run mock/app/perf.ts --electron <out.json>     exit code = FAIL count
import { writeFileSync } from "node:fs";
import { SourceMap } from "node:module";
import { chromium, type Page } from "playwright-core";
import { launch, openWindow } from "./electron";
import { serveProd } from "./prod";
import { heatDepth, heatPrints } from "./heat";
import { HEAT_DAY, NOW } from "./scenes";

const electron = process.argv.includes("--electron");
const out = process.argv.slice(2).find((arg) => !arg.startsWith("--"));
if (!out) throw new Error("usage: bun run mock/app/perf.ts [--electron] <out.json>");

const ROUNDS = 5;
const ACT_MS = 100;
const FRAME_P95 = 18;
const FRAME_MAX = 50;
const HOLD = 0.01;
/** A missed refresh at 120 Hz: over 1.5 vsyncs. */
const MISSED_MS = 12.5;
const MISSED_FRACTION = 0.01;
const FRAME_MAX_120 = 25;
/** Ticks per second on the visible symbol through a live-ticks case. */
const TICKS_PER_S = 10;
/** Ticks per second through the load cases (the pane's own-symbol ticks, four ticking panes): past one a frame at 60 Hz, so a render per tick shows. */
const LOAD_TICKS_PER_S = 50;
/** How long the own-symbol case ticks, in seconds. */
const OWN_TICKS_S = 3;
/** The pane's renders a tick of its own symbol may cost: a tick inside the drawn window costs none (`Pane.ticks.dom.test.tsx`); one past it, a new bar or the indicator values' own frame costs one. */
const OWN_RENDERS_PER_TICK = 2;
/** Quotes sent to a watchlist symbol the pane does not show; the pane should render 0 times over them. */
const QUOTE_TICKS = 100;
/** `chart-perf` with the Watchlist beside it: the scene whose rows stream the quotes `quoteTicks` sends. */
const WATCH_SCENE = "chart-perf-watch";
/** The watchlist's symbol (`desk-watchlist.json`) that `WATCH_SCENE`'s pane, on ESZ26, does not show. */
const UNSHOWN = "AAPL";
/** A chart with no indicator bound (AAPL 5m): a tick inside its window commits the pane 0 times, where a bound indicator's values frame commits it once a tick. */
const BARE_SCENE = "canvas-popup";
/** A settled page waits this long, then `idleWakes` counts for the next. */
const IDLE_SETTLE_MS = 1000;
const IDLE_MS = 2000;
/** Every read answered this late in the stalled case (`?stall=`, mock/app/kernel.ts `stallOfQuery`). */
const STALL_MS = 5000;
/** A trendline's drag frames against the pan's on one scene: its p95 at most this many times the pan's. */
const DRAW_RATIO = 1.2;
/** Pointer moves in one pan and one trendline drag. */
const DRAW_MOVES = 40;
/** The page's CPU slowdown through the draw rounds: the budget reads "at 4× CPU". */
const CPU = Number(process.env.PERF_CPU ?? 1);
/** The draw rows are rows, counted in the exit code, rather than `info`. */
const DRAW_GATE = process.env.PERF_GATE === "1";
/** The draw rows' name: the CPU throttle they ran under, where there was one. */
const DRAWN = `draw${CPU > 1 ? ` at ${CPU}× CPU` : ""}`;

/** The heatmap's cases: a scene panned, a product's rows pushed at `perS` a second, made from the seconds past the scene's last (HEAT_DAY ends at NOW). */
const HEAT_CASES: { name: string; scene: string; push?: { product: string; perS: number; rows: (spec: typeof HEAT_DAY) => Record<string, unknown>[] } }[] = [
  { name: "heatmap day", scene: "heatmap-day" },
  { name: "heatmap day appends", scene: "heatmap-day", push: { product: "taji-orderflow.depth", perS: 4, rows: (spec) => heatDepth(spec, HEAT_DAY.to, HEAT_DAY.to + 240) } },
  { name: "heatmap day bubbles", scene: "heatmap-day-bubbles", push: { product: "taji-orderflow.prints", perS: 20, rows: (spec) => heatPrints({ ...spec, rate: 20 }, HEAT_DAY.to, HEAT_DAY.to + 60) } },
];
/** Time after a heatmap scene's bars draw for its layer's reads to answer: no page signal says so. */
const HEAT_SETTLE_MS = 3000;

const median = (all: number[]) => [...all].sort((a, b) => a - b)[Math.floor(all.length / 2)] ?? NaN;
const pct = (all: number[], p: number) => [...all].sort((a, b) => a - b)[Math.min(all.length - 1, Math.floor((all.length * p) / 100))] ?? NaN;
const ms = (n: number) => n.toFixed(1);

type Loaf = { duration: number; blocking: number; at: number; renderStart: number; styleStart: number; scripts: string[] };
type Frames = { ms: number[]; at: number[]; loaf: Loaf[] };

/** Starts the page's frame log: one rAF delta per frame, and the long animation frames (the trace behind a slow one). */
const record = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { __frames: number[]; __at: number[]; __loaf: Loaf[]; __recording: boolean; __watch?: PerformanceObserver };
    w.__frames = [];
    w.__at = [];
    w.__loaf = [];
    w.__recording = true;
    w.__watch?.disconnect();
    w.__watch = new PerformanceObserver((list) => {
      for (const one of list.getEntries() as unknown as (PerformanceEntry & { blockingDuration: number; renderStart: number; styleAndLayoutStart: number; scripts: { invoker: string; sourceURL: string; duration: number }[] })[])
        w.__loaf.push({
          duration: one.duration,
          blocking: one.blockingDuration,
          at: one.startTime,
          renderStart: one.renderStart,
          styleStart: one.styleAndLayoutStart,
          scripts: one.scripts.map((script) => `${script.invoker} ${script.sourceURL.split("/").pop()} ${script.duration.toFixed(1)}`),
        });
    });
    w.__watch.observe({ type: "long-animation-frame", buffered: false });
    let last = performance.now();
    const loop = (t: number) => {
      w.__frames.push(t - last);
      w.__at.push(t);
      last = t;
      if (w.__recording) requestAnimationFrame(loop);
    };
    requestAnimationFrame((t) => ((last = t), requestAnimationFrame(loop)));
  });
const frames = (page: Page): Promise<Frames> =>
  page.evaluate(() => {
    const w = window as unknown as { __frames: number[]; __at: number[]; __loaf: Loaf[]; __recording: boolean; __watch?: PerformanceObserver };
    w.__recording = false;
    w.__watch?.disconnect();
    return { ms: w.__frames, at: w.__at, loaf: w.__loaf };
  });
const stats = (all: number[]) => ({ p50: pct(all, 50), p95: pct(all, 95), max: Math.max(...all), n: all.length });
const missed = (all: number[]) => all.filter((frame) => frame > MISSED_MS).length;

/** The gesture's slowest frames with when each ended, and the five longest animation frames: what a miss is reported with. */
const trace = (f: Frames) => ({
  slowest: f.ms
    .map((frame, i) => ({ ms: frame, at: f.at[i]! }))
    .sort((a, b) => b.ms - a.ms)
    .slice(0, 5),
  loaf: [...f.loaf].sort((a, b) => b.duration - a.duration).slice(0, 5),
});

/** The page `scene` ready: `panes` chart canvases, each with bars, on a GPU engine; else null. */
const ready = (page: Page, panes: number) =>
  page
    .waitForFunction(
      (panes) => {
        const all = [...document.querySelectorAll<HTMLCanvasElement>("canvas[data-series]")];
        return all.length === panes && all.every((at) => Number(at.dataset.bars) > 0 && /^webg/.test(at.dataset.backend ?? "")) ? all[0]!.dataset.backend : null;
      },
      panes,
      { timeout: 30_000 },
    )
    .then((handle) => handle.jsonValue())
    .catch(() => null);

/**
 * How many animation frames the chart's own code asks for over `IDLE_MS` after `IDLE_SETTLE_MS`: a settled chart asks for
 * none (three's loop never stopped before it was stopped after each paint). An ask is the chart's when a frame of its
 * caller's stack maps, through the build's source maps (`prod.ts`), into `plugins/chart/`; the orb's resting loop is
 * outside it.
 */
async function idleWakes(page: Page): Promise<number> {
  await page.waitForTimeout(IDLE_SETTLE_MS);
  await page.evaluate(() => {
    const w = window as unknown as { __wakes: Record<string, number> };
    const ask = window.requestAnimationFrame.bind(window);
    w.__wakes = {};
    Error.stackTraceLimit = 50;
    window.requestAnimationFrame = (callback) => {
      const stack = new Error().stack!.split("\n").slice(2).join("\n");
      w.__wakes[stack] = (w.__wakes[stack] ?? 0) + 1;
      return ask(callback);
    };
  });
  await page.waitForTimeout(IDLE_MS);
  const asked = await page.evaluate(() => (window as unknown as { __wakes: Record<string, number> }).__wakes);
  let wakes = 0;
  for (const [stack, n] of Object.entries(asked)) if (await chartsStack(stack)) wakes += n;
  return wakes;
}

const maps = new Map<string, Promise<SourceMap>>();
/** Whether any frame of a Chrome stack is the chart plugin's source, by its chunk's `.map`. */
async function chartsStack(stack: string): Promise<boolean> {
  for (const [, url, line, column] of stack.matchAll(/(https?:\/\/[^\s)]+\.js):(\d+):(\d+)/g)) {
    let map = maps.get(url!);
    if (!map) {
      map = fetch(`${url}.map`).then(async (answer) => {
        if (!answer.ok) throw new Error(`chart idle wakes: no source map at ${url}.map (${answer.status})`);
        return new SourceMap(await answer.json());
      });
      maps.set(url!, map);
    }
    const origin = (await map).findOrigin(Number(line), Number(column)) as { fileName?: string };
    if (origin.fileName?.includes("plugins/chart/")) return true;
  }
  return false;
}

type Slow = { startTime: number; duration: number; scripts: { sourceURL: string; duration: number }[] };

/** Every page's long animation frames from its first script, for `firstBarsParts` (an observer is the only way to read them). */
const watchLoaf = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as { __slow: Slow[] };
    w.__slow = [];
    new PerformanceObserver((list) => {
      for (const one of list.getEntries() as unknown as Slow[]) w.__slow.push({ startTime: one.startTime, duration: one.duration, scripts: one.scripts.map((s) => ({ sourceURL: s.sourceURL, duration: s.duration })) });
    }).observe({ type: "long-animation-frame", buffered: true });
  });

/** Where `chart:first_bars`' time went: the time inside long animation frames (over 50 ms, all the page reports), their script time by file (hash dropped), and the rest of the act. */
async function firstBarsParts(page: Page): Promise<{ ms: number; long: number; rest: number; by: Record<string, number> }> {
  await page.waitForTimeout(200);
  return page.evaluate(() => {
    const act = performance.getEntriesByName("chart:first_bars:act", "mark").at(-1)!.startTime;
    const took = performance.getEntriesByName("chart:first_bars", "measure").at(-1)!.duration;
    const by: Record<string, number> = {};
    let long = 0;
    for (const one of (window as unknown as { __slow: Slow[] }).__slow) {
      const [from, to] = [Math.max(one.startTime, act), Math.min(one.startTime + one.duration, act + took)];
      if (to <= from) continue;
      long += to - from;
      for (const script of one.scripts) {
        const file = script.sourceURL.split("/").pop()!.replace(/-[\w-]{8}\.js$/, "");
        by[file] = (by[file] ?? 0) + script.duration;
      }
    }
    return { ms: took, long, rest: took - long, by };
  });
}

/** `QUOTE_TICKS` quotes of `UNSHOWN` at `TICKS_PER_S` through the mock's `__quote`: the pane's renders (`data-renders`)
 *  before and after, and whether the watchlist row shows the last one (else no stream asked the symbol). */
async function quoteTicks(page: Page): Promise<{ sent: number; renders: number; landed: boolean }> {
  const renders = () => page.evaluate(() => Number(document.querySelector<HTMLElement>(".chart[data-renders]")?.dataset.renders ?? NaN));
  const before = await renders();
  const last = await page.evaluate(
    ({ symbol, n, every }) =>
      new Promise<string>((done) => {
        const w = window as unknown as { __quote: (symbol: string, patch: { last: string }) => void };
        let k = 0;
        const timer = window.setInterval(() => {
          const last = (191 + (k % 50) / 100).toFixed(2);
          w.__quote(symbol, { last });
          if (++k === n) (window.clearInterval(timer), done(last));
        }, every);
      }),
    { symbol: UNSHOWN, n: QUOTE_TICKS, every: 1000 / TICKS_PER_S },
  );
  await page.waitForTimeout(300);
  const landed = await page.evaluate((last) => [...document.querySelectorAll('[data-eid="watchlist"] *')].some((el) => el.childElementCount === 0 && el.textContent?.includes(last)), last);
  return { sent: QUOTE_TICKS, renders: (await renders()) - before, landed };
}

/** The rows of the idle, watchlist and bare-tick cases, shared by both modes. */
const idleRow = (row: (ok: boolean, line: string) => void, wakes: number) => row(wakes === 0, `chart idle wakes: a settled chart's code asked for ${wakes} animation frames over ${IDLE_MS / 1000} s = 0`);
function quoteRows(row: (ok: boolean, line: string) => void, q: Awaited<ReturnType<typeof quoteTicks>>) {
  row(q.landed, `watchlist ticks: the row showed the last of ${q.sent} quotes of ${UNSHOWN} at ${TICKS_PER_S}/s`);
  row(q.renders === 0, `watchlist ticks: the pane rendered ${q.renders} times over them = 0`);
}
const bareRow = (row: (ok: boolean, line: string) => void, b: { sent: number; renders: number }) =>
  row(b.renders === 0, `bare ticks: ${b.sent} ticks at ${LOAD_TICKS_PER_S}/s inside the window of a chart with no indicator, the pane rendered ${b.renders} times = 0`);

/** A symbol and interval whose open bar ticks (`startTicks`) over a case's run. */
type Ticking = { symbol: string; timeframe: string; t: number; o: number; c: number };

/** `per` (`TICKS_PER_S`) open-bar frames a second through the mock's `__bar`: a random walk from `from.c` inside `from.o` ± 1. */
const startTicks = (page: Page, from: Ticking, per = TICKS_PER_S) =>
  page.evaluate(
    ({ from, every }) => {
      const w = window as unknown as { __bar: (frame: unknown) => void; __sent: number; __ticker: number; __took: number[] };
      w.__sent = 0;
      w.__took = [];
      let c = from.c;
      w.__ticker = window.setInterval(() => {
        c = Math.round((c + (Math.random() - 0.5) * 2) * 4) / 4;
        const at = performance.now();
        w.__bar({ symbol: from.symbol, timeframe: from.timeframe, t: from.t, o: from.o, h: Math.max(from.o + 1, c), l: Math.min(from.o - 1, c), c, v: 1000 + w.__sent, closed: false });
        w.__took.push(performance.now() - at);
        w.__sent++;
      }, every);
    },
    { from, every: 1000 / per },
  );

/** The pane's last bar as a `Ticking` of `symbol` and `timeframe`: the open bar a tick there falls inside the drawn window of. */
async function lastBar(page: Page, symbol: string, timeframe: string): Promise<Ticking> {
  const last = await page.evaluate(() => {
    const tree = (window as unknown as { __tree: Record<string, { rows?: { t: number; o: number; c: number }[] }> }).__tree;
    return Object.entries(tree).find(([path]) => /\/chart\/1\/series$/.test(path))?.[1].rows?.at(-1);
  });
  return { symbol, timeframe, t: last!.t, o: last!.o, c: last!.c };
}

/**
 * The shown symbol's open bar ticking at `LOAD_TICKS_PER_S` for `OWN_TICKS_S` (`from`, else ESZ26's 1m): the pane's renders
 * (`data-renders`) over the ticks sent. The tick itself is drawn off React (`Pane.tsx` `onBar`).
 */
async function ownTicks(page: Page, from: Ticking = { symbol: "ESZ26", timeframe: "1m", t: NOW - (NOW % 60), o: 7830, c: 7830.5 }): Promise<{ sent: number; renders: number }> {
  const renders = () => page.evaluate(() => Number(document.querySelector<HTMLElement>(".chart[data-renders]")?.dataset.renders ?? NaN));
  const before = await renders();
  await startTicks(page, from, LOAD_TICKS_PER_S);
  await record(page);
  await page.waitForTimeout(OWN_TICKS_S * 1000);
  await frames(page);
  const sent = await page.evaluate(() => {
    const w = window as unknown as { __ticker: number; __sent: number };
    window.clearInterval(w.__ticker);
    return w.__sent;
  });
  return { sent, renders: (await renders()) - before };
}

/** The frame cases: scenes whose tree is the base's, the dock and the composer shown by their Hiding settings
 *  (hiding.tsx; the base has no composer, so there only the dock shows), a popup over a chart that ticks. */
const FRAME_CASES: { name: string; scene: string; settings?: Record<string, boolean>; ticks?: { symbol: string; timeframe: string } }[] = [
  { name: "trading at rest", scene: "canvas-trading" },
  // Against "at rest", whose hidden composer runs the live orb: the orb's own cost.
  { name: "trading orb off", scene: "canvas-trading", settings: { "taji.composer.hide": false } },
  { name: "trading dock+composer", scene: "canvas-trading", settings: { "taji.dock.hide": false, "taji.composer.hide": false } },
  { name: "popup live", scene: "canvas-popup", ticks: { symbol: "AAPL", timeframe: "5m" } },
];

/** One frame case on `page`, its scene drawn: the settings set through the mock's verb, the dock's and composer's
 *  state read back, ticks started, then a crosshair sweep (three laps of 480 px) and a wheel zoom over the chart. */
async function frameCase(page: Page, one: (typeof FRAME_CASES)[number]) {
  if (one.settings) {
    await page.evaluate(async (settings) => {
      for (const [key, value] of Object.entries(settings)) await fetch("/verb/ui/settings/set", { method: "POST", body: JSON.stringify({ key, value }) });
    }, one.settings);
    await page.waitForTimeout(800);
  }
  const shown = await page.evaluate(() => {
    const on = (eid: string) => {
      const at = document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
      return !!at && !at.inert;
    };
    return { dock: on("dock"), composer: on("prompt") };
  });
  if (one.ticks) await startTicks(page, await lastBar(page, one.ticks.symbol, one.ticks.timeframe));
  const box = (await page.locator(".chart").first().boundingBox())!;
  const centre: [number, number] = [box.x + (box.width - 64) / 2, box.y + (box.height - 22) / 2];
  await page.mouse.move(...centre);
  await record(page);
  for (let lap = 0; lap < 3; lap++) {
    for (let n = -20; n <= 20; n++) await page.mouse.move(centre[0] + 12 * n, centre[1] + 3 * n, { steps: 1 });
    for (let n = 19; n >= -20; n--) await page.mouse.move(centre[0] + 12 * n, centre[1] + 3 * n, { steps: 1 });
  }
  const sweep = await frames(page);
  await page.mouse.move(...centre);
  await record(page);
  for (let lap = 0; lap < 2; lap++) {
    for (let n = 0; n < 20; n++) await page.mouse.wheel(0, -120);
    for (let n = 0; n < 20; n++) await page.mouse.wheel(0, 120);
  }
  const zoom = await frames(page);
  const ticked = one.ticks ? await page.evaluate(() => (window as unknown as { __took: number[] }).__took.length) : 0;
  return { shown, ticks_sent: ticked, sweep, zoom };
}

/** A frame case's printed rows (`over`: the frame time that counts as a miss); its stats for the out file. */
function frameRows(name: string, done: Awaited<ReturnType<typeof frameCase>>, over: number) {
  console.log(`info frame ${name}: dock ${done.shown.dock ? "shown" : "hidden"}, composer ${done.shown.composer ? "shown" : "hidden"}, ${done.ticks_sent} ticks sent`);
  const rows: Record<string, unknown> = { shown: done.shown, ticks_sent: done.ticks_sent };
  for (const act of ["sweep", "zoom"] as const) {
    const all = done[act].ms;
    const s = stats(all);
    const late = all.filter((frame) => frame > over).length;
    rows[act] = { ...s, missed: late, over };
    console.log(`info frame ${name} ${act} p50 ${ms(s.p50)} p95 ${ms(s.p95)} max ${ms(s.max)} ms over ${s.n} frames, ${late} over ${over} ms`);
  }
  return rows;
}

type DrawRounds = {
  pan: Frames[];
  drag: Frames[];
  /** Each round's Pane commits (`.chart[data-renders]`): the press's, the moves' and the release's through the drawing's answer. */
  commits: { press: number; moves: number; release: number }[];
  /** Each trendline's `chart:draw`: the release to the frame showing the kernel's answer. */
  placed: number[];
};

/**
 * On `page` at `draw-placed` (a chart with no drawing on it): ROUNDS pans of DRAW_MOVES moves, back and forth, then ROUNDS
 * trendlines, each armed by ⌥T and drawn by a press, DRAW_MOVES moves and a release, each round waiting on its drawing
 * shown and its `chart:draw` measure. The pans first, so none grabs a drawing. CPU throttled where PERF_CPU asks.
 */
async function drawRounds(page: Page): Promise<DrawRounds> {
  const chart = page.locator(".chart").first();
  const plot = (await chart.boundingBox())!;
  const renders = () => page.evaluate(() => Number(document.querySelector<HTMLElement>(".chart[data-renders]")?.dataset.renders ?? NaN));
  const objects = () => page.evaluate(() => Number(document.querySelector<HTMLElement>("[data-objects]")?.dataset.objects ?? NaN));
  const measures = () => page.evaluate(() => performance.getEntriesByName("chart:draw", "measure").length);
  const cdp = CPU > 1 ? await page.context().newCDPSession(page) : null;
  await cdp?.send("Emulation.setCPUThrottlingRate", { rate: CPU });
  const out: DrawRounds = { pan: [], drag: [], commits: [], placed: [] };
  try {
    const centre: [number, number] = [plot.x + (plot.width - 64) / 2, plot.y + (plot.height - 22) / 2];
    for (let n = 0; n < ROUNDS; n++) {
      const way = n % 2 === 0 ? -1 : 1;
      const from = centre[0] - (way * 6 * DRAW_MOVES) / 2;
      await page.mouse.move(from, centre[1]);
      await record(page);
      await page.mouse.down();
      for (let k = 1; k <= DRAW_MOVES; k++) await page.mouse.move(from + way * 6 * k, centre[1], { steps: 1 });
      await page.mouse.up();
      out.pan.push(await frames(page));
      await page.waitForTimeout(300);
    }
    for (let n = 0; n < ROUNDS; n++) {
      const [had, measured] = [await objects(), await measures()];
      const [x, y] = [plot.x + plot.width / 4, plot.y + 140 + 50 * n];
      await page.mouse.move(x, y);
      await chart.focus();
      await page.keyboard.press("Alt+KeyT");
      const before = await renders();
      await record(page);
      await page.mouse.down();
      const pressed = await renders();
      for (let k = 1; k <= DRAW_MOVES; k++) await page.mouse.move(x + 10 * k, y + k, { steps: 1 });
      const moved = await renders();
      await page.mouse.up();
      out.drag.push(await frames(page));
      await page.waitForFunction(
        ([had, measured]) =>
          Number(document.querySelector<HTMLElement>("[data-objects]")?.dataset.objects) === had + 1 && performance.getEntriesByName("chart:draw", "measure").length > measured,
        [had, measured],
        { timeout: 10_000 },
      );
      out.placed.push(await page.evaluate(() => performance.getEntriesByName("chart:draw", "measure").at(-1)!.duration));
      out.commits.push({ press: pressed - before, moves: moved - pressed, release: (await renders()) - moved });
      await page.keyboard.press("Escape");
    }
  } finally {
    await cdp?.send("Emulation.setCPUThrottlingRate", { rate: 1 });
    await cdp?.detach();
  }
  return out;
}

/** The draw budget's rows off `rounds`: the drag's p95 against DRAW_RATIO × the pan's, and the commits through the moves. */
function drawRows(rounds: DrawRounds, row: (ok: boolean, line: string) => void) {
  const pan = stats(rounds.pan.flatMap((f) => f.ms));
  const drag = stats(rounds.drag.flatMap((f) => f.ms));
  const per = (all: Frames[]) => all.map((f) => stats(f.ms)).map((s) => `${ms(s.p50)}/${ms(s.p95)}/${ms(s.max)}`).join(", ");
  console.log(`info ${DRAWN} rounds p50/p95/max ms: pan ${per(rounds.pan)}; trendline drag ${per(rounds.drag)}; placed chart:draw ${rounds.placed.map(ms).join(", ")}`);
  row(drag.p95 <= DRAW_RATIO * pan.p95, `${DRAWN} drag p95 ${ms(drag.p95)} ≤ ${DRAW_RATIO} × pan p95 ${ms(pan.p95)} = ${ms(DRAW_RATIO * pan.p95)} ms (drag p50 ${ms(drag.p50)} max ${ms(drag.max)} over ${drag.n} frames; pan p50 ${ms(pan.p50)} max ${ms(pan.max)} over ${pan.n})`);
  const moves = rounds.commits.reduce((n, one) => n + one.moves, 0);
  const said = rounds.commits.map((one) => `${one.press}+${one.moves}+${one.release}`).join(", ");
  row(moves === 0, `${DRAWN} Pane commits through ${rounds.commits.length * DRAW_MOVES} moves ${moves} = 0 (press+moves+release per round: ${said})`);
  return { pan, drag, moves };
}

/** The 120 Hz gate; its FAIL count. */
async function gate(): Promise<number> {
  const app = await serveProd();
  const { el, quit } = await launch();
  const results: Record<string, unknown> = {};
  let failed = 0;
  const row = (ok: boolean, line: string) => {
    if (!ok) failed++;
    console.log(`${ok ? "PASS" : "FAIL"} ${line}`);
  };
  const size = { width: 1600, height: 900 };
  try {
    const display = await el.evaluate(({ screen }) => {
      const one = screen.getAllDisplays().find((d) => d.internal);
      return one ? { frequency: one.displayFrequency, scale: one.scaleFactor, size: one.size } : null;
    });
    results.display = display;
    console.log(`info built-in display ${JSON.stringify(display)}`);
    if (!display) {
      row(false, "no built-in display attached");
      return failed;
    }

    const idlePage = await openWindow(el, app.base, "internal", "chart-perf", size);
    if (!idlePage || !(await ready(idlePage, 1))) {
      row(false, "idle: the chart-perf window did not draw on a GPU engine");
      return failed;
    }
    idleRow(row, await idleWakes(idlePage));
    await record(idlePage);
    await idlePage.waitForTimeout(3000);
    const idleFrames = await frames(idlePage);
    const idle = stats(idleFrames.ms);
    results.idle = { ...idle, missed: missed(idleFrames.ms) };
    await idlePage.close();
    const flat = Math.abs(idle.p50 - 1000 / 120) <= 0.7;
    row(flat, `idle rAF p50 ${idle.p50.toFixed(2)} p95 ${idle.p95.toFixed(2)} max ${idle.max.toFixed(2)} ms over ${idle.n} frames, want about ${(1000 / 120).toFixed(1)}`);
    if (!flat) {
      console.log("STOP the window is not at 120 Hz (ProMotion off or capped): the gate cannot run");
      return failed;
    }

    const cases = [
      { name: "one pane", scene: "chart-perf", panes: 1, ticks: false },
      { name: "four panes", scene: "chart-perf-4", panes: 4, ticks: false },
      { name: "live ticks", scene: "chart-perf", panes: 1, ticks: true },
      { name: "four panes live ticks", scene: "chart-perf-4", panes: 4, ticks: true, rate: LOAD_TICKS_PER_S },
      { name: "watchlist ticks", scene: WATCH_SCENE, panes: 1, ticks: false, quotes: true },
      { name: "own ticks", scene: "chart-perf", panes: 1, ticks: false, own: true },
      { name: "bare ticks", scene: BARE_SCENE, panes: 1, ticks: false, bare: true },
      { name: "draw", scene: "draw-placed", panes: 1, ticks: false, draw: true },
    ];
    const done: Record<string, unknown> = {};
    results.cases = done;
    for (const one of cases) {
      const page = await openWindow(el, app.base, "internal", one.scene, size);
      const backend = page && (await ready(page, one.panes));
      if (!page || !backend) {
        row(false, `${one.name}: the ${one.scene} window did not draw ${one.panes} pane(s) on a GPU engine`);
        await page?.close();
        continue;
      }
      await page.waitForTimeout(1000);
      if ("quotes" in one) {
        const q = await quoteTicks(page);
        done[one.name] = { backend, ...q };
        quoteRows(row, q);
        await page.close();
        continue;
      }
      if ("own" in one) {
        const own = await ownTicks(page);
        done[one.name] = { backend, ...own };
        row(own.renders <= OWN_RENDERS_PER_TICK * own.sent, `own ticks: ${own.sent} ticks at ${LOAD_TICKS_PER_S}/s, the pane rendered ${own.renders} times ≤ ${OWN_RENDERS_PER_TICK} a tick`);
        await page.close();
        continue;
      }
      if ("bare" in one) {
        const bare = await ownTicks(page, await lastBar(page, "AAPL", "5m"));
        done[one.name] = { backend, ...bare };
        bareRow(row, bare);
        await page.close();
        continue;
      }
      if ("draw" in one) {
        const rounds = await drawRounds(page);
        const { drag } = drawRows(rounds, row);
        const all = rounds.drag.flatMap((f) => f.ms);
        const ok = missed(all) <= MISSED_FRACTION * drag.n && drag.max <= FRAME_MAX_120;
        done[one.name] = { backend, cpu: CPU, ...rounds, drag, missed: missed(all) };
        row(ok, `${DRAWN} drag max ${drag.max.toFixed(2)} ≤ ${FRAME_MAX_120} ms over ${drag.n} frames, ${missed(all)} over ${MISSED_MS} ≤ ${(MISSED_FRACTION * drag.n).toFixed(1)}`);
        await page.close();
        continue;
      }
      const chart = page.locator(".chart").first();
      const box = (await chart.boundingBox())!;
      const centre: [number, number] = [box.x + (box.width - 64) / 2, box.y + (box.height - 22) / 2];
      if (one.ticks) await startTicks(page, { symbol: "ESZ26", timeframe: "1m", t: NOW - (NOW % 60), o: 7830, c: 7830.5 }, one.rate);
      const acts: Record<string, Frames> = {};
      await page.mouse.move(...centre);
      await record(page);
      await page.mouse.down();
      // Three round trips of 480 px: a few hundred frames for a p95 to rest on.
      for (let lap = 0; lap < 3; lap++) {
        for (let n = 1; n <= 40; n++) await page.mouse.move(centre[0] - 12 * n, centre[1], { steps: 1 });
        for (let n = 39; n >= 0; n--) await page.mouse.move(centre[0] - 12 * n, centre[1], { steps: 1 });
      }
      await page.mouse.up();
      acts.pan = await frames(page);
      await page.waitForTimeout(500);
      await page.mouse.move(...centre);
      await record(page);
      for (let lap = 0; lap < 2; lap++) {
        for (let n = 0; n < 20; n++) await page.mouse.wheel(0, -120);
        for (let n = 0; n < 20; n++) await page.mouse.wheel(0, 120);
      }
      acts.zoom = await frames(page);
      const took = one.ticks ? await page.evaluate(() => (window as unknown as { __took: number[] }).__took) : [];
      const result: Record<string, unknown> = { backend, ticks_sent: took.length, tick_ms: took.length ? { p50: pct(took, 50), p95: pct(took, 95), max: Math.max(...took) } : null };
      done[one.name] = result;
      for (const [act, f] of Object.entries(acts)) {
        const s = stats(f.ms);
        const ok = missed(f.ms) <= MISSED_FRACTION * s.n && s.max <= FRAME_MAX_120;
        result[act] = { ...s, missed: missed(f.ms), trace: trace(f) };
        row(ok, `${one.name} ${act} p50 ${s.p50.toFixed(2)} p95 ${s.p95.toFixed(2)} max ${s.max.toFixed(2)} ≤ ${FRAME_MAX_120} ms over ${s.n} frames, ${missed(f.ms)} over ${MISSED_MS} ≤ ${(MISSED_FRACTION * s.n).toFixed(1)}`);
        if (!ok) console.log(`  trace ${JSON.stringify(trace(f))}`);
      }
      if (one.ticks) console.log(`info live ticks: ${took.length} sent, the mock's __bar call took ${JSON.stringify(result.tick_ms)} ms`);
      await page.close();
    }
    const framed: Record<string, unknown> = {};
    results.frame = framed;
    for (const one of FRAME_CASES) {
      const page = await openWindow(el, app.base, "internal", one.scene, size);
      if (!page || !(await ready(page, 1))) {
        row(false, `frame ${one.name}: the ${one.scene} window did not draw a pane on a GPU engine`);
        await page?.close();
        continue;
      }
      await page.waitForTimeout(1000);
      framed[one.name] = frameRows(`${one.name} (120 Hz)`, await frameCase(page, one), MISSED_MS);
      await page.close();
    }
  } finally {
    writeFileSync(out!, `${JSON.stringify(results, null, 2)}\n`);
    await quit();
    await app.close();
  }
  return failed;
}
if (electron) process.exit(await gate());

const app = await serveProd();
const base = app.base;
const close = async () => {
  await browser.close();
  await app.close();
};
const browser = await chromium.launch({ channel: "chrome", headless: true });
const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
const errors: string[] = [];
page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
page.on("pageerror", (e) => errors.push(String(e)));
await watchLoaf(page);

const canvas = page.locator("canvas[data-series]");
const chart = page.locator(".chart");
const count = (act: string) => page.evaluate((name) => performance.getEntriesByName(name, "measure").length, `chart:${act}`);
const latest = (act: string) => page.evaluate((name) => performance.getEntriesByName(name, "measure").at(-1)!.duration, `chart:${act}`);
const window_ = async () => ({ i0: Number(await chart.getAttribute("data-i0")), i1: Number(await chart.getAttribute("data-i1")) });

/** The scene drawn on a GPU, else the run is void: no engine is not a budget miss. */
async function open(scene = "chart-perf"): Promise<void> {
  await page.goto(`${base}?scene=${scene}`, { waitUntil: "networkidle" });
  const backend = await page
    .waitForFunction(() => {
      const at = document.querySelector<HTMLCanvasElement>("canvas[data-series]");
      return at && Number(at.dataset.bars) > 0 && /^webg/.test(at.dataset.backend ?? "") ? at.dataset.backend : null;
    }, null, { timeout: 15_000 })
    .then((handle) => handle.jsonValue())
    .catch(() => null);
  if (!backend) {
    console.log(`FAIL no engine (${(await canvas.getAttribute("data-backend").catch(() => null)) ?? "no canvas"}; ${errors.join(" | ")})`);
    await close();
    process.exit(1);
  }
}

/** Runs `act`, then waits until `done` holds and a new `chart:<name>` measure exists; that measure's ms. On a timeout
 *  it prints the page's state first: the series count, the act's measures and marks, whether `done` held, and how many
 *  elements each of `selectors` matches. */
async function round(name: string, act: () => Promise<void>, done: string, arg: unknown = null, selectors: string[] = []): Promise<number> {
  const had = await count(name);
  try {
    await act();
    await page.waitForFunction(done, arg, { timeout: 10_000 });
    await page.waitForFunction(([measure, n]) => performance.getEntriesByName(measure as string, "measure").length > (n as number), [`chart:${name}`, had], {
      timeout: 10_000,
    });
  } catch (error) {
    const state = await page.evaluate(
      ({ name, done, selectors }) => ({
        series: document.querySelector<HTMLElement>("canvas[data-series]")?.dataset.series ?? null,
        measures: performance.getEntriesByName(`chart:${name}`, "measure").length,
        marks: performance.getEntriesByName(`chart:${name}:act`, "mark").length,
        // Every act's measures: another act's mark since replaces this one (perf.ts's one pending act).
        all: Object.fromEntries(
          performance
            .getEntriesByType("measure")
            .filter((one) => one.name.startsWith("chart:"))
            .reduce((n, one) => n.set(one.name, (n.get(one.name) ?? 0) + 1), new Map<string, number>()),
        ),
        done: (() => {
          try {
            return Boolean(new Function(`return (${done})`)());
          } catch (e) {
            return String(e);
          }
        })(),
        matched: Object.fromEntries(selectors.map((one) => [one, document.querySelectorAll(one).length])),
      }),
      { name, done, selectors },
    );
    console.log(`STATE chart:${name} timed out (${String(error).split("\n")[0]}): ${JSON.stringify({ had, ...state })}`);
    throw error;
  }
  return latest(name);
}

const series = async () => Number(await canvas.getAttribute("data-series"));
const rebuilds = async () => Number(await page.locator("canvas[data-rebuilds]").getAttribute("data-rebuilds"));

/** A section's rounds; a timeout is its FAIL (its acts' medians come out NaN) and the run goes on to the next. */
const stopped: string[] = [];
async function section(name: string, rounds: () => Promise<void>): Promise<void> {
  try {
    await rounds();
  } catch (error) {
    stopped.push(`${name}: ${String(error).split("\n")[0]}`);
  }
}

await open();
const add: number[] = [];
const remove: number[] = [];
const addRebuilds: number[] = [];
await section("indicators", async () => {
for (let n = 0; n < ROUNDS; n++) {
  const [had, built] = [await series(), await rebuilds()];
  add.push(
    await round(
      "indicator_add",
      async () => {
        await page.getByRole("button", { name: "Indicators", exact: true }).click();
        await page.locator('[data-eid="indicators"] [data-name="rsi"]').click();
      },
      `Number(document.querySelector("canvas[data-series]").dataset.series) === ${had + 1}`,
      null,
      ['[data-eid="indicators"]', '[data-eid="indicators"] [data-name="rsi"]', '[data-name="RSI"]', "canvas[data-series]"],
    ),
  );
  addRebuilds.push((await rebuilds()) - built);
  // The dialog stays open after a pick.
  await page.keyboard.press("Escape");
  await page.locator('[data-name="RSI"]').first().hover();
  remove.push(
    await round(
      "indicator_remove",
      () => page.getByRole("button", { name: "Remove RSI" }).click(),
      `Number(document.querySelector("canvas[data-series]").dataset.series) === ${had}`,
    ),
  );
}
});

const timeframe: number[] = [];
const back: number[] = [];
const switchTo = (tf: string, word: string) =>
  round(
    "timeframe",
    async () => {
      await page.locator('[data-eid="w.1.interval"]').click();
      await page.getByRole("menuitemradio", { name: word, exact: true }).click();
    },
    `document.querySelector('[data-eid="w.1.interval"]')?.textContent === "${tf}"`,
  );
// A stopped section leaves its page mid-act.
if (stopped.length) await open();
await section("timeframe", async () => {
for (let n = 0; n < ROUNDS; n++) {
  timeframe.push(await switchTo("5m", "5 minutes"));
  await page.keyboard.press("Escape");
  back.push(await switchTo("1m", "1 minute"));
  await page.keyboard.press("Escape");
}
});

const first: number[] = [];
const firstParts: Awaited<ReturnType<typeof firstBarsParts>>[] = [];
for (let n = 0; n < ROUNDS; n++) {
  await open();
  await page.waitForFunction(() => performance.getEntriesByName("chart:first_bars", "measure").length > 0, null, { timeout: 10_000 });
  first.push(await latest("first_bars"));
  firstParts.push(await firstBarsParts(page));
}

// A fresh page for the gestures: the one the rounds above leave has switched back and forth.
await open();
const box = (await chart.boundingBox())!;
const centre: [number, number] = [box.x + (box.width - 64) / 2, box.y + (box.height - 22) / 2];
await page.mouse.move(...centre);
await record(page);
await page.mouse.down();
for (let n = 1; n <= 40; n++) await page.mouse.move(centre[0] - 12 * n, centre[1], { steps: 1 });
const pan = stats((await frames(page)).ms);
// A pointer held still before the release leaves no kinetic glide, so the window stays where the drag put it.
await page.waitForTimeout(200);
await page.mouse.up();
const atUp = await window_();
await page.waitForTimeout(1000);
const settled = await window_();

await page.mouse.move(...centre);
await record(page);
for (let n = 0; n < 20; n++) await page.mouse.wheel(0, -120);
const zoom = stats((await frames(page)).ms);

/** One closed bar after the last the pane holds, on the pane's own wire. */
let lastT = NOW - (NOW % 60);
const bar = () => {
  lastT += 60;
  return page.evaluate(
    (t) => (window as unknown as { __bar: (frame: unknown) => void }).__bar({ symbol: "ESZ26", timeframe: "1m", t, o: 7830, h: 7831, l: 7829, c: 7830.5, v: 1000, closed: true }),
    lastT,
  );
};
const shift = (a: { i0: number; i1: number }, b: { i0: number; i1: number }) => ({ di0: b.i0 - a.i0, di1: b.i1 - a.i1 });

// Into history, far enough that the last bar is off the plot, and settled. The drags start past the in-chart `.tl-dock` (8 to 52 px).
const GRIP = 80;
await page.mouse.move(box.x + GRIP, centre[1]);
await page.mouse.down();
for (let n = 1; n <= 20; n++) await page.mouse.move(box.x + GRIP + 80 * n, centre[1], { steps: 1 });
await page.waitForTimeout(200);
await page.mouse.up();
await page.waitForTimeout(1000);
const beforeHistory = await window_();
await bar();
await page.waitForTimeout(300);
const history = shift(beforeHistory, await window_());

await chart.focus();
await page.keyboard.press("Alt+KeyR");
await page.waitForTimeout(1000);
const beforeLive = await window_();
await bar();
await page.waitForTimeout(300);
const live = shift(beforeLive, await window_());

// Back to bar 0, zoomed all the way out (its least spacing) so DRAGS drags of 400 px cover the history.
const DRAGS = 120;
await open();
const bars = Number(await canvas.getAttribute("data-bars"));
await page.mouse.move(...centre);
for (let n = 0; n < 60; n++) await page.mouse.wheel(0, 120);
await page.waitForTimeout(300);
let deepest = (await window_()).i0;
let dragged = 0;
for (; dragged < DRAGS && deepest > 0; dragged++) {
  await page.mouse.move(box.x + GRIP, centre[1]);
  await page.mouse.down();
  await page.mouse.move(box.x + GRIP + 400, centre[1], { steps: 4 });
  await page.mouse.up();
  deepest = Math.min(deepest, (await window_()).i0);
}

// A drawing: ⌥H puts a horizontal line at the crosshair, then a drag moves it; each ends `chart:draw` on the frame
// that shows the kernel's answer (Pane.tsx `drawActed`).
await open("draw-placed");
const plot = (await chart.boundingBox())!;
const hlineCount = () => page.evaluate(() => Number(document.querySelector<HTMLElement>("[data-hlines]")?.dataset.hlines ?? 0));
const hlineY = () => page.evaluate(() => document.querySelector<HTMLElement>("canvas[data-hline-y]")?.dataset.hlineY ?? null);
const drawPlace: number[] = [];
const drawDrag: number[] = [];
await section("draw", async () => {
for (let n = 0; n < ROUNDS; n++) {
  const had = await hlineCount();
  await page.mouse.move(plot.x + plot.width / 3, plot.y + 80 + 40 * n);
  drawPlace.push(
    await round(
      "draw",
      async () => {
        await chart.focus();
        await page.keyboard.press("Alt+KeyH");
      },
      `Number(document.querySelector("[data-hlines]")?.dataset.hlines) === ${had + 1}`,
      null,
      ["[data-hlines]", "canvas[data-hline-y]"],
    ),
  );
  await page.keyboard.press("Escape");
  const top = (await canvas.boundingBox())!.y;
  const from = Number(await hlineY());
  const x = plot.x + plot.width / 2;
  drawDrag.push(
    await round(
      "draw",
      async () => {
        await page.mouse.move(x, top + from);
        await page.mouse.down();
        for (let k = 1; k <= 10; k++) await page.mouse.move(x, top + from + 3 * k, { steps: 1 });
        await page.mouse.up();
      },
      `Math.abs(Number(document.querySelector("canvas[data-hline-y]")?.dataset.hlineY) - ${from + 30}) < 3`,
      null,
      ["canvas[data-hline-y]"],
    ),
  );
}
});

// The draw budget: pans, then trendlines drawn, on a fresh `draw-placed`.
await open("draw-placed");
const budget: { rounds?: DrawRounds } = {};
await section(DRAWN, async () => {
  budget.rounds = await drawRounds(page);
});

// The provider page's data switch: its patch of `link` (`state/act.ts`) shows it, before the verb answers (Provider.tsx `switching`).
await page.goto(`${base}?scene=connections-alpaca`, { waitUntil: "networkidle" });
const use = page.locator('[data-eid="prov.page.use"]');
const switchMs: number[] = [];
await section("switch", async () => {
for (let n = 0; n < 2 * ROUNDS; n++) {
  const was = await use.getAttribute("aria-checked");
  switchMs.push(
    await round(
      "switch",
      () => use.click(),
      `document.querySelector('[data-eid="prov.page.use"]')?.getAttribute("aria-checked") === ${JSON.stringify(was === "true" ? "false" : "true")}`,
      null,
      ['[data-eid="prov.page.use"]'],
    ),
  );
}
});

// A button: the Watchlist's flag on its first row, set then cleared (Watchlist.tsx `flagging`), on `hk-watch` (its `lists`),
// CPU throttled where PERF_CPU asks, as the draw rounds are: the budget's act "visible the next frame" at 4× CPU.
await page.goto(`${base}?scene=hk-watch`, { waitUntil: "networkidle" });
const flagMs: number[] = [];
await section(`flag${CPU > 1 ? ` at ${CPU}× CPU` : ""}`, async () => {
  const flag = page.locator(".wl-flag.wl-unflag").first();
  const cdp = CPU > 1 ? await page.context().newCDPSession(page) : null;
  await cdp?.send("Emulation.setCPUThrottlingRate", { rate: CPU });
  try {
    for (let n = 0; n < 2 * ROUNDS; n++) {
      const label = await flag.getAttribute("aria-label");
      const next = label?.replace(/^(Flag|Unflag) /, (_, word: string) => (word === "Flag" ? "Unflag " : "Flag "));
      flagMs.push(
        await round(
          "flag",
          async () => {
            await flag.hover();
            await flag.click();
          },
          `document.querySelector(".wl-flag.wl-unflag")?.getAttribute("aria-label") === ${JSON.stringify(next)}`,
          null,
          [".wl-flag.wl-unflag", '[data-eid="watchlist"]'],
        ),
      );
    }
  } finally {
    await cdp?.send("Emulation.setCPUThrottlingRate", { rate: 1 });
    await cdp?.detach();
  }
});

// A settled chart: the animation frames the page asks for.
await open();
const wakes = await idleWakes(page);

// Watchlist ticks on a symbol the pane does not show: the row shows them and the pane's renders over them (want 0).
await open(WATCH_SCENE);
const quotes = await quoteTicks(page);

// The shown symbol's own ticks: the pane's renders over them.
await open();
const own = await ownTicks(page);

// Ticks inside the window of a chart with no indicator: the pane's renders over them (want 0).
await open(BARE_SCENE);
const bare = await ownTicks(page, await lastBar(page, "AAPL", "5m"));

// The frame cases, printed: a fresh page each, as the window's.
const frame: Record<string, unknown> = {};
await section("frame", async () => {
  for (const one of FRAME_CASES) {
    await open(one.scene);
    await page.waitForTimeout(1000);
    frame[one.name] = frameRows(`${one.name} (page)`, await frameCase(page, one), FRAME_P95);
  }
});

// The heatmap's cases: a fresh page each, the pan of the pan case, rows pushed on a timer through it where the case has them.
const heat: Record<string, unknown> = {};
const heatRows: { ok: boolean; line: string; trace: string | null }[] = [];
await section("heatmap", async () => {
  for (const one of HEAT_CASES) {
    await open(one.scene);
    await page.waitForTimeout(HEAT_SETTLE_MS);
    const rows = one.push?.rows({ ...HEAT_DAY, to: HEAT_DAY.to + 240 }) ?? [];
    if (one.push)
      await page.evaluate(
        ({ product, rows, every }) => {
          const w = window as unknown as { __product: (product: string, rows: object[]) => void; __pushed: number; __pusher: number };
          w.__pushed = 0;
          w.__pusher = window.setInterval(() => {
            if (w.__pushed < rows.length) w.__product(product, [rows[w.__pushed++]!]);
          }, every);
        },
        { product: one.push.product, rows, every: 1000 / one.push.perS },
      );
    const at = (await chart.boundingBox())!;
    const mid: [number, number] = [at.x + (at.width - 64) / 2, at.y + (at.height - 22) / 2];
    await page.mouse.move(...mid);
    await record(page);
    await page.mouse.down();
    for (let lap = 0; lap < 3; lap++) {
      for (let n = 1; n <= 40; n++) await page.mouse.move(mid[0] - 12 * n, mid[1], { steps: 1 });
      for (let n = 39; n >= 0; n--) await page.mouse.move(mid[0] - 12 * n, mid[1], { steps: 1 });
    }
    await page.mouse.up();
    const f = await frames(page);
    const pushed = one.push ? await page.evaluate(() => (window as unknown as { __pushed: number }).__pushed) : 0;
    await page.evaluate(() => window.clearInterval((window as unknown as { __pusher?: number }).__pusher));
    const s = stats(f.ms);
    const late = f.ms.filter((frame) => frame > FRAME_P95).length;
    heat[one.name] = { ...s, over: late, pushed, of: rows.length, trace: trace(f) };
    const ok = s.p95 <= FRAME_P95 && s.max <= FRAME_MAX;
    heatRows.push({
      ok,
      line: `${one.name} pan p50 ${ms(s.p50)} p95 ${ms(s.p95)} ≤ ${FRAME_P95} max ${ms(s.max)} ≤ ${FRAME_MAX} ms over ${s.n} frames, ${late} over ${FRAME_P95} ms${one.push ? `, ${pushed} of ${rows.length} rows pushed at ${one.push.perS}/s` : ""}`,
      trace: ok ? null : JSON.stringify(trace(f)),
    });
  }
});

// Every read stalled: how long the pane's frame and its canvas take after navigation, page clock.
await page.goto(`${base}?scene=chart-perf&stall=${STALL_MS}`, { waitUntil: "commit" });
const shownAt = (selector: string) =>
  page
    .waitForFunction((one) => (document.querySelector(one) ? performance.now() : null), selector, { polling: "raf", timeout: 4 * STALL_MS })
    .then((handle) => handle.jsonValue() as Promise<number>)
    .catch(() => null);
const [stallFrame, stallCanvas] = await Promise.all([shownAt(".chart"), shownAt("canvas[data-series]")]);

const result = {
  first_bars: { median: median(first), all: first, parts: firstParts },
  indicator_add: { median: median(add), all: add },
  indicator_remove: { median: median(remove), all: remove },
  timeframe: { median: median(timeframe), all: timeframe },
  symbol: null,
  pan,
  zoom,
  snap: { settle: shift(atUp, settled), history, live },
  reach: { bars, i0: deepest },
  draw: { place: { median: median(drawPlace), all: drawPlace }, drag: { median: median(drawDrag), all: drawDrag } },
  draw_budget: budget.rounds ? { cpu: CPU, ...budget.rounds } : null,
  switch: { median: median(switchMs), all: switchMs },
  flag: { cpu: CPU, median: median(flagMs), p95: pct(flagMs, 95), all: flagMs },
  idle_wakes: wakes,
  watchlist_ticks: quotes,
  own_ticks: own,
  bare_ticks: bare,
  frame,
  heat,
  stalled: { stall_ms: STALL_MS, frame_ms: stallFrame, canvas_ms: stallCanvas },
};
writeFileSync(out, `${JSON.stringify(result, null, 2)}\n`);

let failed = 0;
const row = (ok: boolean, line: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"} ${line}`);
};
for (const act of ["first_bars", "indicator_add", "indicator_remove", "timeframe"] as const)
  row(result[act].median <= ACT_MS, `chart:${act} median ${ms(result[act].median)} ms ≤ ${ACT_MS} (${result[act].all.map(ms).join(", ")})`);
console.log(
  `info chart:first_bars median of ${ROUNDS}: ${ms(median(firstParts.map((one) => one.long)))} ms inside long animation frames, ${ms(median(firstParts.map((one) => one.rest)))} ms outside them; script time in those by file (ms): ${Object.entries(
    firstParts.flatMap((one) => Object.entries(one.by)).reduce<Record<string, number[]>>((all, [file, n]) => ((all[file] ??= []).push(n), all), {}),
  )
    .map(([file, all]) => [file, median(all)] as const)
    .sort((a, b) => b[1] - a[1])
    .map(([file, n]) => `${file} ${ms(n)}`)
    .join(", ")}`,
);
console.log(`info symbol: n/a (one symbol in the scene)`);
console.log(`info timeframe back to 1m: ${back.map(ms).join(", ")} ms; rebuilds per indicator add: ${addRebuilds.join(", ")}`);
for (const [name, s] of [["pan", pan], ["zoom", zoom]] as const)
  row(s.p95 <= FRAME_P95 && s.max <= FRAME_MAX, `${name} p50 ${ms(s.p50)} p95 ${ms(s.p95)} ≤ ${FRAME_P95} max ${ms(s.max)} ≤ ${FRAME_MAX} ms over ${s.n} frames`);
const held = (d: { di0: number; di1: number }, by: number) => Math.abs(d.di0 - by) <= HOLD && Math.abs(d.di1 - by) <= HOLD;
const said = (d: { di0: number; di1: number }) => `Δi0 ${d.di0.toFixed(3)} Δi1 ${d.di1.toFixed(3)}`;
row(held(result.snap.settle, 0), `snap settle: the window 1 s after the drag holds (${said(result.snap.settle)}; ${atUp.i0}–${atUp.i1} → ${settled.i0}–${settled.i1})`);
row(held(history, 0), `snap history: a new bar off-screen moves nothing (${said(history)}; at ${beforeHistory.i0}–${beforeHistory.i1})`);
row(held(live, 1), `snap live: a new bar on screen shifts by one (${said(live)}; at ${beforeLive.i0}–${beforeLive.i1})`);
row(deepest < bars - 400 && deepest <= 0, `history: drags of 400 px reach bar 0 within ${DRAGS} (deepest i0 ${deepest} of ${bars} bars after ${dragged})`);
if (budget.rounds) drawRows(budget.rounds, (ok, line) => (DRAW_GATE ? row(ok, line) : console.log(`info ${ok ? "within" : "over"} budget: ${line}`)));
for (const one of heatRows) {
  if (DRAW_GATE) row(one.ok, one.line);
  else console.log(`info ${one.ok ? "within" : "over"} budget: ${one.line}`);
  if (one.trace) console.log(`  trace ${one.trace}`);
}
console.log(`info chart:draw placed by ⌥H median ${ms(median(drawPlace))} ms (${drawPlace.map(ms).join(", ")}); dragged median ${ms(median(drawDrag))} ms (${drawDrag.map(ms).join(", ")})`);
console.log(`info chart:switch median ${ms(median(switchMs))} ms (${switchMs.map(ms).join(", ")})`);
console.log(`info chart:flag${CPU > 1 ? ` at ${CPU}× CPU` : ""} median ${ms(median(flagMs))} p95 ${ms(pct(flagMs, 95))} ms (${flagMs.map(ms).join(", ")})`);
idleRow(row, wakes);
quoteRows(row, quotes);
bareRow(row, bare);
row(own.renders <= OWN_RENDERS_PER_TICK * own.sent, `own ticks: ${own.sent} ticks at ${LOAD_TICKS_PER_S}/s, the pane rendered ${own.renders} times ≤ ${OWN_RENDERS_PER_TICK} a tick`);
console.log(`info stalled (every read ${STALL_MS} ms late): .chart at ${stallFrame === null ? "never" : `${ms(stallFrame)} ms`}, canvas[data-series] at ${stallCanvas === null ? "never" : `${ms(stallCanvas)} ms`} after navigation`);
for (const one of stopped) row(false, `stopped ${one}`);
row(errors.length === 0, `no page errors${errors.length ? ` (${errors.join(" | ")})` : ""}`);

await close();
process.exit(failed);
