// The docs home's plugin loops, one reel a plugin (`docs/contribute/media.md`): each films one pane of a scene, cued `frame` on
// what `loop.ts` crops to, and its motion over `LOOP.s` and the crossfade past it, cued `loop` where the crossfade starts.
import { ROWS as GEX_ROWS } from "../gexdata";
import { heatBars, heatDepth, heatPrints } from "../heat";
import { DARK, darkLevels, darkPrint, FLOW_BARS, FLOW_SPEC, SCENES, SECTOR_BEATS, sectorRows } from "../scenes";
import { at, cue, framed, load, page } from "./kit";

/** The loop's length, s, and the crossfade `loop.ts` folds the film past it into its first frames with. */
const LOOP = { s: 6, fade: 0.6 };
/** Seconds a reel's `settle` step is given to draw before its loop starts. */
const SETTLE = 0.5;
/** A chart's plot, price axis and time axis: the pane past its toolbar and over its range bar. */
const PLOT = ["pane.drawn", "pane.axis", "pane.corner"];
/** Every plugin loop's `frame` cue size (16:10, scaled to 1920×1200 in `loop.ts`). */
const FRAME = { width: 1200, height: 750 };
/** The window each chart loop is filmed in with the composer unhidden below the canvas: its one chart's `PLOT` is 1200×750. */
const WINDOW = { width: 1236, height: 1078 };

/** Scene `id` in `window`, cued `frame` on `eids`, each of `beats` run in turn at even steps over the loop and its crossfade.
 *  `settle`, where given, runs at the cut and the loop starts `SETTLE` s later, cued `start`: what it changes has drawn. */
async function film(id: string, eids: string[], beats: (() => unknown)[], window = WINDOW, settle?: () => unknown) {
  // Keep the composer in its own row below the canvas so the floating agent orb never protrudes into the cropped plot.
  await load(id, undefined, () => page.setViewportSize(window), false, { "taji.composer.hide": false });
  const box = await cue("frame", eids);
  if (!box || Math.round(box.width) !== FRAME.width || Math.round(box.height) !== FRAME.height) {
    throw new Error(`${id}: frame cue is ${box ? `${box.width}×${box.height}` : "missing"}, expected ${FRAME.width}×${FRAME.height}`);
  }
  const [t0, s] = [settle ? SETTLE : 0, LOOP.s + LOOP.fade];
  const steps: [number, () => unknown][] = [
    ...(settle ? ([[0, settle], [t0, () => cue("start")]] as [number, () => unknown][]) : []),
    ...beats.map((beat, k): [number, () => unknown] => [t0 + (k * s) / beats.length, beat]),
    [t0 + LOOP.s, () => cue("loop")],
    [t0 + s, () => {}],
  ];
  for (const [t, step] of steps.sort((a, b) => a[0] - b[0])) await at(t, step);
}

/** The forming bar of `symbol` on `timeframe` framed as `bar` with close `c`, its high and low stretched to it. */
const tick = (symbol: string, timeframe: string, bar: { t: number; o: number; h: number; l: number; v: number }, c: number) =>
  page.evaluate((frame) => (window as unknown as { __bar: (frame: object) => void }).__bar(frame), { symbol, timeframe, ...bar, h: Math.max(bar.h, c), l: Math.min(bar.l, c), c, closed: false });

/** The page's clock stepped a minute, as a beat that stands for one runs its timers and moves its now. */
const minute = () => page.evaluate(() => (window as unknown as { __step: (ms: number) => Promise<void> }).__step(60_000));

/** Rows pushed onto `product`'s open streams, as the kernel frames a plugin's new rows. */
const push = (product: string, rows: object[]) => page.evaluate(({ product, rows }) => (window as unknown as { __product: (p: string, rows: object[]) => void }).__product(product, rows), { product, rows });

/** The order-flow scene's view with 240 bars across its 1,112 px plot (the last 230, half a bar's edge and the chart's 10.5-bar
 *  margin): the bubbles' 8 px cells, anchored on UTC, are then 103.6 s and divide the tape's period 139 times, so a period
 *  later they group as they did. */
function flowView() {
  const tree = SCENES.find((one) => one.id === "plugin-orderflow")!.tree;
  const key = Object.keys(tree).find((one) => one.endsWith("/chart/1/view"))!;
  const was = tree[key] as { visible_range: { end_utc: number } };
  return { [key]: { ...was, visible_range: { ...was.visible_range, start_utc: was.visible_range.end_utc - 229 * 60 } } };
}

/** ESZ26's next minutes, a bar and its minute of book, prints and best bid and ask a beat, `FLOW_BARS` beats over the loop:
 *  the chart follows each bar in, and as the tape repeats every `FLOW_BARS` minutes the loop's last frame runs on into its
 *  first. Cropped to the plot and price axis: the time axis's labels would change at the join. */
export async function orderflow() {
  const step = LOOP.s / FLOW_BARS;
  const beats = Array.from({ length: Math.round((LOOP.s + LOOP.fade) / step) }, (_, k) => {
    const t = FLOW_SPEC.to + k * 60;
    const spec = { ...FLOW_SPEC, from: t, to: t + 60 };
    const depth = heatDepth(spec, t, t + 60);
    const bar = heatBars(spec)[0]!;
    // The page's clock steps the minute too: a layer reads to now, so a row past it would be dropped.
    return async () => {
      await minute();
      await Promise.all([
        tick("ESZ26", "1m", bar, bar.c),
        push("taji-orderflow.depth", depth),
        push("taji-orderflow.prints", heatPrints(spec, t, t + 60)),
        push("taji-orderflow.bbo", depth.map(({ ts_utc, bid, ask }) => ({ ts_utc, bid, ask }))),
      ]);
    };
  });
  // The view framed at the filmed window: the scene's range is laid out at the kit's, and a resize keeps its bar spacing.
  await film("plugin-orderflow", ["pane.drawn", "pane.axis"], beats, { width: 1236, height: 1106 }, () => framed(flowView()));
}

/** SPX's forming 5m bar run up from 6,021.40 to just under the call wall at 6,050 and turned back, a beat every 60 ms: price
 *  against the levels, the profile and the curve docked beside it. */
export async function gex() {
  const bar = { ...GEX_ROWS.at(-1)! };
  const n = 110;
  const beats = Array.from({ length: n }, (_, k) => {
    const u = k / (n - 1);
    const c = Number((bar.c + 24.5 * Math.sin(Math.PI * Math.min(u / 0.9, 1)) ** 1.4 + 1.6 * Math.sin(k * 0.9) * Math.sin(Math.PI * u)).toFixed(2));
    return async () => {
      await tick("$SPX", "5m", bar, c);
      [bar.h, bar.l] = [Math.max(bar.h, c), Math.min(bar.l, c)];
    };
  });
  await film("plugin-gex", PLOT, beats);
}

/** SPY's forming 1m bar ticking while five blocks are reported off-exchange into the closed minutes before it, as such prints
 *  come late, a bubble each, the levels docked at the axis growing by each one's notional. */
export async function darkpool() {
  const bar = { ...DARK.bar };
  const prints = [...DARK.prints];
  // Bars that hold no print yet, the last the forming one.
  const blocks = [42, 44, 45, 47, 48, 49].map((i, k) => {
    const one = DARK.bars[i]!;
    return darkPrint(Number(((one.h + one.l) / 2).toFixed(2)), 60 + k, one.t + 30);
  });
  const n = 66;
  const beats = Array.from({ length: n }, (_, k) => {
    const c = Number((bar.c + 0.35 * Math.sin(k * 0.21) + 0.12 * Math.sin(k * 1.3)).toFixed(2));
    const b = k % 12 === 4 ? (k - 4) / 12 : -1;
    return async () => {
      await tick("SPY", "1m", bar, c);
      [bar.h, bar.l] = [Math.max(bar.h, c), Math.min(bar.l, c)];
      if (b < 0) return;
      prints.push(blocks[b]!);
      // A `marks` minute is served once a later row closes it: each block's bubble shows as the next block is pushed.
      // Levels stamped the second they are pushed: at a block's own past second the newest row can fail the profile's stale rule and grey it all.
      const now = Math.floor(await page.evaluate(() => Date.now() / 1000));
      await Promise.all([push("taji-darkpool.prints", [blocks[b]!]), push("taji-darkpool.levels", [darkLevels(prints, now)])]);
    };
  });
  await film("plugin-darkpool", PLOT, beats);
}

/** The sector map reread a beat (the page's clock stepped past its 60 s reread) over members whose day changes swing one
 *  period over the loop: tiles recolour and renumber, the last beat's map the first's. */
export async function sectors() {
  const beats = Array.from({ length: SECTOR_BEATS + 1 }, (_, k) => async () => {
    await framed({ "get/constituents": { rows: sectorRows(k) } });
    await minute();
  });
  await film("plugin-sectors", ["taji-sectors.map"], beats, { width: 1236, height: 1048 });
}
