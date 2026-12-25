// The chart's plugin layers in the pane (`layers.ts`): their builds handed to the renderer, their labels at the plot's edge,
// a `taji.levels` line's price-axis tag, and the tooltip of the instance under the pointer.
import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { useDisplayTz, useNode } from "@taji/plugin";
import { readyOn } from "@taji/kit/connections/readiness";
import { classOf } from "@taji/kit/state/item";
import { cellText, type Cols, cssOf, frameBuilder, fresh, onPhone, pluginUrl, tipLines, tokensOf, useTipHold, wordsOf, type Judge, type Shapes, type Unit } from "@taji/plugin/layer";
import { gradient, lut, STOCK, type Ramp, type Scale } from "@taji/plugin/layer/stock";
import type { LayoutNode } from "@taji/kit/shell/layout";
import type { Indicator } from "./marks";
import { dockEdge, overPrice, type LayerDraw, type LayerHooks, type Renderer } from "./draw";
import type { Signal } from "./frames";
import type { Palette } from "./palette";
import type { Mode } from "@taji/kit/chart/view";
import { drawer } from "./scale";
import { flag } from "./flag";
import { cutoffs, recut } from "./cut";
import {
  BUILD_CAP_MS,
  PHONE_CUSTOM_REASON,
  appendable,
  barIndex,
  barsOf,
  boundsOf,
  boxTexts,
  cachedShader,
  circlesIn,
  codeOf,
  customName,
  cutDetail,
  hearLayers,
  judgeSample,
  layerData,
  layerError,
  layerShader,
  layerWord,
  layersVersion,
  loadShader,
  onBars,
  mergedLabels,
  type FootBands,
  type Box,
  newestKnowable,
  overShaderCap,
  pickAt,
  pluginOf,
  projected,
  readingText,
  revive,
  shaderCacheKey,
  shaderUnused,
  slowBuildText,
  rowOf,
  spanOf,
  stale,
  stepOf,
  shapedBy,
  styleOf,
  unwindowed,
  wantsShader,
  widened,
  windowed,
  type Built,
  type Kind,
  type LayerDecl,
  type LayerRead,
  type Lod,
  type Placed,
  type PluginRow,
  type RasterQuads,
  type ShaderOff,
  type Style,
  type View,
  type Windowed,
} from "./layers";

/** A dock band's width and the gap between two, in CSS px: 256 for its two. */
const DOCK = 125;
export const DOCK_GAP = 6;
/** A label's gap from the dock, or the plot's edge, it is held at. */
const EDGE = 8;
/** Two axis tags, or two labels, at least this far apart, in CSS px. */
const TAG = 18;
/** A label's metrics in CSS px, set on it inline: its line, its glyphs, its plate's padding each side and its gap above its line. */
const LABEL = { line: 16, size: 12, side: 4, gap: 2 };
/** A label's padding left and right together. */
const LABEL_PAD = 2 * LABEL.side;
/** A label's text band, its glyphs centred in its line, as px above its `at`. */
const TEXT_BAND = { top: LABEL.gap + (LABEL.line + LABEL.size) / 2, bottom: LABEL.gap + (LABEL.line - LABEL.size) / 2 };
const LABEL_STYLE = { lineHeight: `${LABEL.line}px`, fontSize: LABEL.size, padding: `0 ${LABEL.side}px`, transform: `translate(-100%,calc(-100% - ${LABEL.gap}px))` };
/** An `onBars` layer's legend note off an intraday timeframe. */
const INTRADAY_NOTE = "Draws on intraday charts";

/** Window-held shader off state per binding id, cleared if the plugin reseats at a new version. */
const windowShaderOff = new Map<string, ShaderOff & { version: string }>();

/** One lookup a ramp while a token set stands: the renderer keeps a raster's ramp texture while its array is the same. */
const lutsOf = new WeakMap<ReturnType<typeof tokensOf>, Map<Ramp, Uint8Array>>();

/** The candle body's share of its slot: thin over a `main` layer, between its two halves of each bar, and over a raster, so the columns behind show; null otherwise. */
export const bodyShare = (draws: Pick<LayerDraw, "slot" | "raster">[]): number | null => (overPrice(draws) ? 0.08 : null);

/** A raster's share of texels that draw a ramp colour: every positive size, the sub-cut ones at the ramp's floor. */
export const drawnShare = (value: Float32Array): number => {
  let drawn = 0;
  for (const v of value) if (v > 0) drawn++;
  return drawn / value.length;
};

/** `id`'s share in `held`, counted once per raster; an append writes its columns into the same texels, so it drops `id`'s count (`held.delete`) to be counted again. */
export const shareOf = (held: Map<string, { value: Float32Array; share: number }>, id: string, value: Float32Array): number => {
  let one = held.get(id);
  if (one?.value !== value) held.set(id, (one = { value, share: drawnShare(value) }));
  return one.share;
};

const ownOff = (one: LayerEntry): ShaderOff | null => {
  const held = windowShaderOff.get(one.id);
  if (held) {
    if (held.version === one.version) return { why: held.why, detail: held.detail };
    windowShaderOff.delete(one.id);
  }
  if (one.metaShader) {
    const cached = cachedShader(shaderCacheKey(one.plugin, one.version, layerWord(one.decl.id)));
    if (cached && !cached.ok && cached.off) return cached.off;
  }
  return null;
};

/** A layer as the pane draws it: its declaration, its served columns' units, its last build and band; `error` a refused stream, a builder fault, a slow build or a turned-off shader. */
export type Drawn = {
  id: string;
  /** The binding's name (`GEX levels`), the declaration's label for a lease's layer. */
  name: string;
  decl: LayerDecl;
  plugin: string;
  model: string | null;
  cols: Cols;
  built: Built | null;
  /** A dock layer's band: its right edge's px from the plot's right, and its width. */
  band: [number, number] | null;
  /** A `foot` layer's band of the whole foot's 0..1 (`footBands`), null off the foot. */
  foot: [base: number, share: number] | null;
  /** A `foot` layer's text rows' names, top first (its stock builder's `footRows`); none off the foot or from a custom builder. */
  rows: string[];
  dropped: number;
  error: string | null;
  /** Its plugin hung and Taji stopped its frames: the trader's Restart, which revives the plugin; null otherwise. */
  restart: (() => void) | null;
  /** What a link would ready it with on the chart's class (`readiness`), said in place of its read's refusal; null when nothing would or none is missing. */
  need: string | null;
  /** Seconds its stream's status said it runs late, null where live. */
  delay: number | null;
  /** The provider its newest row's prints came from, and whether that tape is a sample (`LayerData`). */
  tape: string | null;
  sampled: boolean;
  /** The newest `knowable_utc` its staleness is judged by (`newestKnowable`), UTC s. */
  newest: number | null;
  /** The median gap between its newest rows (`LayerData.pace`), s: its staleness is judged by two of them. */
  pace: number | null;
  /** A raster layer's legend key: its column span (ms), its cut-offs, its `value` column's unit and its ramp as a CSS gradient (`gradient`). */
  raster: { spanMs: number; lo: number; hi: number; unit: Unit | undefined; ramp: string } | null;
  /** What it reads while its first read waits, else the builder's one-line `note`: the legend's, after the name. */
  note: string | null;
  /** The quads its raster was last uploaded as (`projected`), what a pick reads. */
  quads: RasterQuads | null;
};

type Raster = NonNullable<Shapes["raster"]>;
/** A layer's draw under its binding's id. */
type Bound = LayerDraw & { id: string };
/** A raster layer's cut-offs and the largest size in view, the raster they were taken on and the visible view, LOD and time they were taken at. */
type Cut = { lo: number; hi: number; top: number; raster: Raster; view: View; lod: Lod; at: number };
type Frame = { view: View; lod: Lod };
/** `kind` null until the catalogue names the product's shape. */
type LayerEntry = Omit<Drawn, "raster" | "note" | "quads" | "delay" | "tape" | "sampled" | "newest" | "pace" | "need" | "foot" | "restart"> & { version: string; metaShader: string | undefined; custom: string | null; read: LayerRead; kind: Kind | null; style: Style };
type PendingBuild = { rows: Built["rows"]; style: string; view: View; lod: Lod; seq: number; started: number; timer: ReturnType<typeof setTimeout> };

/** A layer an answer leases on a chart: drawn beside its bindings while that answer is shown, bound by nothing until Keep. `params` its words and `style`. */
export type Leased = { id: string; definition: string; params: Record<string, unknown> | null; read: LayerRead };
/** A layer the pane draws: a binding's (`params` null, read off `<chart>/indicators`) or a lease's. */
type Source = Leased & { shader?: string; name?: string };

const NONE_LEASED: Leased[] = [];

/**
 * The shown answer's lease layers on chart pane `paneId`, each `answer:<pane>:<k>`, read on the chart's `own` symbol; none where
 * the lease names another chart or another symbol (its figures are at that symbol's prices), and none for a layer no plugin declares (its `read` null).
 */
export function leasedOf(node: LayoutNode | undefined, paneId: number, own: string | null): Leased[] {
  const shown = node?.answers?.find((one) => one.pane_id === node.shown);
  const lease = shown?.lease;
  if (!lease || lease.chart !== paneId || !own || (lease.symbol && lease.symbol !== own)) return NONE_LEASED;
  return lease.layers.flatMap((layer, k) =>
    layer.read
      ? [{ id: `answer:${shown!.pane_id}:${k}`, definition: layer.definition, params: layer.params as Record<string, unknown> | null, read: { product: layer.read.product, query: `symbols=${encodeURIComponent(own)}${layer.read.query && `&${layer.read.query}`}` } }]
      : [],
  );
}

/**
 * The pane's layer bindings (`meta.reads`) and the shown answer's `leased` layers, streamed, built (stock or sandboxed custom) and
 * uploaded to `engine` with their optional WGSL shaders. `frame` is the visible view in UTC ms and price and its LOD, null while the pane draws nothing;
 * `times` the bars' UTC seconds; `price` prints a price, as a box label's text. `canvas` holds `data-shader-ms`; `lost` bumps on GPU device loss. A camera frame rebuilds
 * only a stale layer.
 */
export function useLayers(p: {
  chart: string;
  engine: Renderer | null;
  canvas: RefObject<HTMLCanvasElement | null>;
  lost: number;
  indicators: Indicator[];
  leased: Leased[];
  hidden: ReadonlySet<string>;
  times: number[];
  timeframe: string;
  session: string | null;
  mode: Mode;
  flip: boolean;
  palette: Palette;
  camera: Signal;
  frame: () => Frame | null;
  price: (v: number) => string;
  /** Called with the largest texel-row height in price among the drawn raster layers when it changes; null when none draws. */
  onRasterStep: (step: number | null) => void;
  /** Called when whether a layer draws in the price area (`overPrice`) changes. */
  onOverPrice: (over: boolean) => void;
  /** The shown `foot` layers' bands (`footBands`): a foot layer draws in its own, none before it has one. */
  foot: FootBands;
}): Drawn[] {
  const phone = onPhone();
  const bound = useMemo((): Source[] => {
    const seen = new Set<string>();
    const own = p.indicators.filter((one) => one.meta?.reads?.length && !seen.has(one.id) && seen.add(one.id));
    return [...own.map((one) => ({ id: one.id, definition: one.meta!.definition, params: null, read: one.meta!.reads![0]!, shader: one.meta!.shader, name: one.meta!.name })), ...p.leased];
  }, [p.indicators, p.leased]);
  const any = bound.length > 0;
  const plugins = useNode<PluginRow[]>(any ? "plugins" : null).data;
  const params = useNode<{ id: string; definition: { params?: Record<string, unknown> | null } }[]>(any ? `${p.chart}/indicators` : null).data;
  const symbol = useNode<{ symbol?: string | null }>(any ? `${p.chart}/view` : null).data?.symbol;
  const version = useSyncExternalStore(hearLayers, layersVersion, layersVersion);
  const zone = useDisplayTz();
  const tokens = useMemo(() => tokensOf({ ...p.palette, muted: getComputedStyle(document.documentElement).getPropertyValue("--ink-3") }), [p.palette]);

  const alive = useRef(true);
  const builds = useRef(new Map<string, Built>());
  const pending = useRef(new Map<string, PendingBuild>());
  const seq = useRef(0);
  const buildErrors = useRef(new Map<string, string>());
  const slow = useRef(new Map<string, string>());
  const dropped = useRef(new Map<string, number>());
  const drawnQuads = useRef(new Map<string, RasterQuads>());
  const frames = useRef(new Map<string, { version: string; handle: ReturnType<typeof frameBuilder> }>());
  /** The layers whose build failed while their plugin was stopped: built afresh once it is revived. */
  const stopped = useRef(new Set<string>());
  const judges = useRef(new Map<string, { version: string; judge: Judge }>());
  const medians = useRef(new Map<string, number>());
  const windows = useRef(new Map<string, Windowed>());
  const cuts = useRef(new Map<string, Cut>());
  /** Each raster's drawn share (`shareOf`), for `data-layer-shapes`, with the texels it was counted on. */
  const shares = useRef(new Map<string, { value: Float32Array; share: number }>());
  /** Each layer's box texts drawn, as the renderer last said (`onTexts`), and the draws and view `data-layer-shapes` was last written for. */
  const texts = useRef(new Map<string, number>());
  const shaped = useRef<{ draws: Bound[]; view: View | undefined }>({ draws: [], view: undefined });
  /** The dock layers whose feed is shut: a dock draws the book as it stands, so nothing until the next row. */
  const shut = useRef(new Set<string>());
  const lastLost = useRef(p.lost);
  const rasterStep = useRef<number | null>(null);
  const over = useRef(false);
  const [, bump] = useReducer((n: number) => n + 1, 0);

  const layers = useMemo(() => {
    let docks = 0;
    return bound.flatMap((one): LayerEntry[] => {
      const definition = one.definition;
      const plugin = pluginOf(definition);
      const row = plugins?.find((each) => each.id === plugin);
      const decl = row?.layers?.find((layer) => layer.id === definition);
      if (!decl) return [];
      const product = row!.products?.find((each) => each.product === decl.product);
      const cols: Cols = { units: {}, estimated: new Set(), names: product?.columns.map((column) => column.name) ?? [], shape: product?.shape ?? null };
      for (const column of product?.columns ?? []) {
        if (column.unit) cols.units[column.name] = column.unit;
        if (column.estimated) cols.estimated.add(column.name);
      }
      const band: [number, number] | null = decl.slot === "dock" ? [docks++ * (DOCK + DOCK_GAP), DOCK] : null;
      const style = styleOf(decl, one.params ?? params?.find((each) => each.id === one.id)?.definition.params);
      return [
        {
          id: one.id,
          name: one.name ?? decl.label,
          decl,
          plugin,
          version: row?.version ?? "",
          metaShader: one.shader,
          custom: customName(decl.renderer),
          read: one.read,
          kind: product?.shape ? { shape: product.shape, columns: product.columns.map((column) => column.name), streams: decl.streams, span: spanOf(product.words), row: rowOf(product.words), piece: product.piece_s ?? undefined } : null,
          model: product?.model ?? null,
          cols,
          built: null,
          band,
          dropped: 0,
          error: null,
          style,
          rows: decl.slot === "foot" ? (STOCK[decl.renderer]?.footRows?.(style) ?? []) : [],
        },
      ];
    });
  }, [bound, plugins, params]);

  const layersNow = useRef(layers);
  layersNow.current = layers;

  // A layer already off for its own reason frees its place under the cap.
  const offOf = useCallback(
    (one: LayerEntry): ShaderOff | null => ownOff(one) ?? overShaderCap(layersNow.current.filter((each) => each.metaShader && !ownOff(each)).map((each) => each.id)).get(one.id) ?? null,
    [],
  );

  const syncShaderMs = () => {
    const canvas = p.canvas.current;
    if (!canvas) return;
    const parts = layersNow.current.flatMap((one) => {
      const ms = medians.current.get(one.id);
      return ms === undefined ? [] : [`${one.id}:${ms.toFixed(1)}`];
    });
    if (parts.length > 0) canvas.dataset.shaderMs = parts.join(" ");
    else delete canvas.dataset.shaderMs;
  };
  /** `data-layer-shapes`, what `taji plugin check`'s `draw` judges: `<binding>:raster:<w>x<h>:<share of texels drawn>`, `<binding>:circles:<n>`, the circles in view, `<binding>:rects:<n>`, the rects built, `<binding>:texts:<n>`, the box texts drawn. */
  const syncShapes = (draws: Bound[], view: View | undefined) => {
    shaped.current = { draws, view };
    const canvas = p.canvas.current;
    if (!canvas) return;
    const parts = draws.flatMap((one) => {
      const said: string[] = [];
      if (one.raster) {
        // Counted again only for a new raster or an append: an upload for another layer's build leaves this one's as it was.
        said.push(`${one.id}:raster:${one.raster.w}x${one.raster.h}:${shareOf(shares.current, one.id, one.raster.value).toFixed(4)}`);
      }
      const built = builds.current.get(one.id)!;
      if (built.shapes.circles) said.push(`${one.id}:circles:${circlesIn(built.shapes.circles, view ?? built.view)}`);
      if (built.shapes.rects) said.push(`${one.id}:rects:${built.shapes.rects.x0.length}`);
      if (one.texts?.length) said.push(`${one.id}:texts:${texts.current.get(one.id) ?? 0}`);
      return said;
    });
    if (parts.length > 0) canvas.dataset.layerShapes = parts.join(" ");
    else delete canvas.dataset.layerShapes;
    flag(canvas, "data-raster", draws.some((one) => one.raster));
  };
  const syncShapesNow = useRef(() => syncShapes(shaped.current.draws, shaped.current.view));
  syncShapesNow.current = () => syncShapes(shaped.current.draws, shaped.current.view);
  const syncShaderMsNow = useRef(syncShaderMs);
  syncShaderMsNow.current = syncShaderMs;

  /** Takes `one`'s cut-offs on `r` over `frame`, its style's `lower` and `upper` above 0 standing in and `lower_percentile` and `upper_percentile` where stated, and sets them. */
  const cutNow = (one: LayerEntry, r: Raster, frame: Frame) => {
    const [lowPct, highPct] = [one.style.lower_percentile, one.style.upper_percentile].map((v) => (typeof v === "number" ? v : undefined));
    const auto = cutoffs(r, frame.view, lowPct, highPct);
    const [lower, upper] = [Number(one.style.lower ?? 0), Number(one.style.upper ?? 0)];
    const [lo, hi] = [lower > 0 ? lower : auto.lo, upper > 0 ? upper : auto.hi];
    const cut = { lo, hi, top: Math.max(auto.top, hi), raster: r, view: frame.view, lod: frame.lod, at: performance.now() };
    cuts.current.set(one.id, cut);
    p.engine?.setRasterCut(one.id, cut.lo, cut.hi, cut.top);
  };
  /** Takes `one`'s cut-offs again where its raster's last cut is due (`recut`); whether it did. */
  const recutDue = (one: LayerEntry, frame: Frame, appended: boolean) => {
    const r = builds.current.get(one.id)?.shapes.raster;
    const c = cuts.current.get(one.id);
    if (!r || !c || c.raster !== r || !recut(c, frame.view, frame.lod, performance.now(), appended)) return false;
    cutNow(one, r, frame);
    return true;
  };

  const uploadNow = useRef(() => {});
  const hooksRef = useRef<LayerHooks>({
    onShaderTime(id, ms) {
      if (!alive.current) return;
      const one = layersNow.current.find((layer) => layer.id === id);
      if (!one || !wantsShader(one.metaShader, offOf(one), "webgpu")) return;
      const prev = judges.current.get(id);
      const current = prev && prev.version === one.version ? prev.judge : fresh();
      const judged = judgeSample(current, ms);
      judges.current.set(id, { version: one.version, judge: judged.next });
      if (judged.median !== null) {
        medians.current.set(id, judged.median);
        syncShaderMsNow.current();
      }
      if (judged.off) {
        windowShaderOff.set(id, { ...judged.off, version: one.version });
        uploadNow.current();
        bump();
      }
    },
    onTexts(id, n) {
      texts.current.set(id, n);
      // Deferred as `onShaderError` is: a bake reports mid-`setLayers`, before the upload has its draws.
      queueMicrotask(() => alive.current && syncShapesNow.current());
    },
    onShaderError(id, message) {
      if (!alive.current) return;
      const one = layersNow.current.find((layer) => layer.id === id);
      if (!one || offOf(one)) return;
      windowShaderOff.set(id, { why: "invalid", detail: cutDetail(message), version: one.version });
      // Deferred to a microtask: `render.ts` may fire `onShaderError` synchronously mid-`setLayers`.
      queueMicrotask(() => {
        if (!alive.current) return;
        uploadNow.current();
        bump();
      });
    },
  });

  const uploadLayers = () => {
    if (!p.engine) return;
    const backend = p.engine.backend();
    const step = stepOf(p.times);
    const space = drawer(p.mode, p.flip);
    const draws: Bound[] = [];
    const rastered: [LayerEntry, Built][] = [];
    drawnQuads.current.clear();
    const shown = layers.flatMap((one) => {
      const built = builds.current.get(one.id);
      const foot = p.foot.bands.get(one.id);
      return built && !p.hidden.has(one.id) && !shut.current.has(one.id) && (one.decl.slot !== "foot" || foot) ? [{ ...one, built, foot }] : [];
    });
    const glows = levelGlows(shown);
    for (const one of shown) {
      const { built } = one;
      // A foot layer's y is 0..1 of its band, never a price on the axis's scale: the whole foot's 0..1 is the renderer's.
      const { foot } = one;
      const project = (shapes: Shapes) => projected(shapes, one.band ? null : { times: p.times, step }, foot ? (v) => foot[0] + foot[1] * v : space);
      const out = project(built.shapes);
      const glow = glows.get(one.id);
      dropped.current.set(one.id, out.dropped);
      if (out.quads) drawnQuads.current.set(one.id, out.quads);
      const cached = one.metaShader ? cachedShader(shaderCacheKey(one.plugin, one.version, layerWord(one.decl.id))) : undefined;
      const module = cached?.ok ? cached.module : null;
      const shader = layerShader(one.metaShader, offOf(one), module, out.shapes.rects, built.rows, one.style, backend);
      const r = built.shapes.raster;
      const ramp = (one.style.ramp as Ramp | undefined) ?? "thermal";
      const luts = lutsOf.get(tokens) ?? lutsOf.set(tokens, new Map()).get(tokens)!;
      const raster = r && out.quads && { value: r.value, w: r.w, h: r.h, quads: out.quads, lut: luts.get(ramp) ?? luts.set(ramp, lut(ramp, tokens)).get(ramp)!, scale: (one.style.scale as Scale | undefined) ?? "log", opacity: (one.style.opacity as number | undefined) ?? 1 };
      const texts = boxTexts(out.shapes.labels, built.rows, one.cols.units, p.price);
      draws.push({ id: one.id, slot: one.decl.slot as LayerDraw["slot"], band: one.band, shapes: out.shapes, shader, ...(raster && { raster }), ...(texts.length > 0 && { texts }), ...(glow && { glows: project({ segments: glow }).shapes.segments }) });
      if (raster) rastered.push([one, built]);
    }
    p.engine.setFoot(p.foot.total);
    p.engine.setLayers(draws, hooksRef.current);
    p.engine.setBodyShare(bodyShare(draws));
    const rowHeights = rastered.map(([, built]) => (built.shapes.raster!.y1 - built.shapes.raster!.y0) / built.shapes.raster!.h);
    const rowHeight = rowHeights.length > 0 ? Math.max(...rowHeights) : null;
    if (rowHeight !== rasterStep.current) p.onRasterStep((rasterStep.current = rowHeight));
    if (overPrice(draws) !== over.current) p.onOverPrice((over.current = !over.current));
    // A raster the renderer holds anew starts uncut; a whole build is a new raster, cut over the visible view (the built one before a frame).
    const frame = p.frame();
    for (const [one, built] of rastered) {
      const c = cuts.current.get(one.id);
      if (c && c.raster === built.shapes.raster) p.engine.setRasterCut(one.id, c.lo, c.hi, c.top);
      else cutNow(one, built.shapes.raster!, frame ?? { view: built.view, lod: built.lod });
    }
    syncShapes(draws, frame?.view);
  };
  uploadNow.current = uploadLayers;

  /** Builds what is stale; uploads every shown layer when one was built, or always under `upload`. */
  const refresh = (upload: boolean) => {
    const frame = p.frame();
    if (!frame) return false;
    let built = false;
    let errorChanged = false;
    let cutChanged = false;
    let shutChanged = false;
    let appended = false;
    const first = p.times[0];
    for (const one of layers) {
      // Held until the catalogue names the product's shape: a `marks` row merges as an event, not as its instant.
      if (!one.kind || first === undefined) continue;
      // An `onBars` layer's read folds onto the chart's intraday bars; off them it reads and draws nothing.
      const bars = onBars(one.decl) ? barsOf(p.timeframe, p.session) : undefined;
      if (bars === null) {
        const held = windows.current.get(one.id);
        if (held) unwindowed(held);
        if (builds.current.delete(one.id)) built = true;
        continue;
      }
      // To now, not the last bar's end: a feed's rows after the session's last bar draw in the right margin; a `future` layer's, to the view's edge.
      const w = windows.current.get(one.id) ?? { drawn: null, want: null, fine: null };
      windows.current.set(one.id, w);
      const read = windowed(w, one.read, one.kind, frame.view, frame.lod, boundsOf(one.decl, first, Date.now()), bars, shapedBy(STOCK[one.decl.renderer], one.style, frame.lod, one.read), p.session);
      if (!read) continue;
      const data = layerData(read);
      if (!data.columns) continue;
      const isShut = Boolean(one.band && data.shut);
      if (isShut !== shut.current.has(one.id)) {
        shut.current[isShut ? "add" : "delete"](one.id);
        shutChanged = true;
      }
      if (one.custom && phone) continue;
      const frameHandle = one.custom ? frames.current.get(pluginUrl(`/plugin/${one.plugin}/layer/${one.custom}`))?.handle : undefined;
      const builder = frameHandle ?? STOCK[one.decl.renderer];
      if (!builder) continue;
      if (frameHandle && !frameHandle.gone && stopped.current.delete(one.id)) builds.current.delete(one.id);
      const style = JSON.stringify([one.style, tokens, zone, one.decl.marks]);
      const was = builds.current.get(one.id) ?? null;
      const inFlight = pending.current.get(one.id) ?? null;
      if (!inFlight && was && appendable(was, data as typeof data & { columns: Built["rows"] }, read, builder, style, frame.view, frame.lod)) {
        const input = { rows: data.columns, units: one.cols.units, view: was.view, lod: was.lod, style: one.style, tokens, zone, read: data.read, name: one.decl.label };
        const wrote = builder.append!(was.shapes, input as never, was.rows.length);
        if (wrote) {
          builds.current.set(one.id, { ...was, rows: data.columns });
          p.engine?.writeRaster(one.id, wrote.first, wrote.last);
          shares.current.delete(one.id);
          appended = true;
          cutChanged = recutDue(one, frame, true) || cutChanged;
          continue;
        }
      }
      const basis = inFlight ? { ...inFlight, shapes: was?.shapes ?? {}, source: read, epoch: data.epoch, read: data.read } : was;
      if (!stale(basis, data.columns, style, frame.view, frame.lod)) {
        cutChanged = recutDue(one, frame, false) || cutChanged;
        continue;
      }
      const from = { source: read, epoch: data.epoch, read: data.read };
      const view = widened(frame.view);
      const input = { rows: data.columns, units: one.cols.units, view, lod: frame.lod, style: one.style, tokens, zone, read: data.read, name: one.decl.label, marks: one.decl.marks };
      const started = performance.now();
      const prevErr = buildErrors.current.get(one.id) ?? null;
      const prevSlow = slow.current.get(one.id) ?? null;
      try {
        const result = builder.build(input as never);
        if (result instanceof Promise) {
          if (inFlight) clearTimeout(inFlight.timer);
          const id = one.id;
          const mySeq = ++seq.current;
          const rows = data.columns;
          const lod = frame.lod;
          const timer = setTimeout(() => {
            const cur = pending.current.get(id);
            if (!alive.current || !cur || cur.seq !== mySeq) return;
            slow.current.set(id, slowBuildText(Math.max(BUILD_CAP_MS + 1, Math.round(performance.now() - started))));
            bump();
          }, BUILD_CAP_MS + 1);
          pending.current.set(id, { rows, style, view, lod, seq: mySeq, started, timer });
          void result.then(
            (shapes) => {
              const cur = pending.current.get(id);
              if (!alive.current || !cur || cur.seq !== mySeq) return;
              clearTimeout(cur.timer);
              pending.current.delete(id);
              const ms = frameHandle ? frameHandle.lastMs : performance.now() - started;
              if (ms > BUILD_CAP_MS) slow.current.set(id, slowBuildText(Math.max(BUILD_CAP_MS + 1, Math.round(ms))));
              else slow.current.delete(id);
              builds.current.set(id, { rows, style, view, lod, shapes, ...from });
              buildErrors.current.delete(id);
              uploadNow.current();
              bump();
            },
            (e: unknown) => {
              const cur = pending.current.get(id);
              if (!alive.current || !cur || cur.seq !== mySeq) return;
              clearTimeout(cur.timer);
              pending.current.delete(id);
              const prev = builds.current.get(id);
              builds.current.set(id, { rows, style, view, lod, shapes: prev?.shapes ?? {}, ...from });
              buildErrors.current.set(id, e instanceof Error ? e.message : String(e));
              if (frameHandle?.gone) stopped.current.add(id);
              slow.current.delete(id);
              bump();
            },
          );
        } else {
          if (inFlight) {
            clearTimeout(inFlight.timer);
            pending.current.delete(one.id);
          }
          const ms = performance.now() - started;
          if (ms > BUILD_CAP_MS) slow.current.set(one.id, slowBuildText(Math.max(BUILD_CAP_MS + 1, Math.round(ms))));
          else slow.current.delete(one.id);
          builds.current.set(one.id, { rows: data.columns, style, view, lod: frame.lod, shapes: result, ...from });
          buildErrors.current.delete(one.id);
          built = true;
        }
      } catch (e) {
        if (inFlight) {
          clearTimeout(inFlight.timer);
          pending.current.delete(one.id);
        }
        // The last shapes stay; the legend says why.
        builds.current.set(one.id, { rows: data.columns, style, view, lod: frame.lod, shapes: was?.shapes ?? {}, ...from });
        buildErrors.current.set(one.id, e instanceof Error ? e.message : String(e));
        slow.current.delete(one.id);
        built = true;
      }
      if ((buildErrors.current.get(one.id) ?? null) !== prevErr || (slow.current.get(one.id) ?? null) !== prevSlow) errorChanged = true;
    }
    if ((built || upload || shutChanged) && p.engine) uploadLayers();
    else if (appended) syncShapes(shaped.current.draws, shaped.current.view);
    if (!upload && (errorChanged || cutChanged || shutChanged)) bump();
    return built;
  };
  const now = useRef(refresh);
  now.current = refresh;

  // Pane unmount: clear in-flight timers and dispose every custom builder handle.
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      for (const item of pending.current.values()) clearTimeout(item.timer);
      pending.current.clear();
      for (const entry of frames.current.values()) entry.handle.dispose();
      frames.current.clear();
      for (const w of windows.current.values()) unwindowed(w);
      windows.current.clear();
    };
  }, []);

  // Keep one `frameBuilder` handle per custom layer URL needed by this pane; none on the phone.
  const customKey = phone
    ? ""
    : layers
        .filter((one) => one.custom)
        .map((one) => `${pluginUrl(`/plugin/${one.plugin}/layer/${one.custom}`)}\0${one.version}\0${one.plugin}`)
        .join("|");
  const customNeeded = useMemo(() => new Map(customKey ? customKey.split("|").map((each) => each.split("\0")).map(([src, ver, plugin]) => [src!, { ver: ver!, plugin: plugin! }]) : []), [customKey]);
  const pluginRows = useRef(plugins);
  pluginRows.current = plugins;
  useEffect(() => {
    for (const [src, entry] of frames.current) {
      const want = customNeeded.get(src);
      if (want === undefined || want.ver !== entry.version) {
        entry.handle.dispose();
        frames.current.delete(src);
      }
    }
    for (const [src, { ver, plugin }] of customNeeded) {
      // Its row names it in a stop's sentence and says whether that stop faults its health.
      const row = pluginRows.current?.find((each) => each.id === plugin);
      if (!frames.current.has(src)) frames.current.set(src, { version: ver, handle: frameBuilder(src, { name: row?.name ?? plugin, written: row?.source === "written" }) });
    }
  }, [customNeeded]);

  // Drop per-binding state for layers unbound from this pane.
  useEffect(() => {
    const ids = new Set(layers.map((one) => one.id));
    for (const [id, item] of pending.current) {
      if (ids.has(id)) continue;
      clearTimeout(item.timer);
      pending.current.delete(id);
    }
    for (const [id, w] of windows.current) {
      if (ids.has(id)) continue;
      unwindowed(w);
      windows.current.delete(id);
    }
    for (const map of [builds.current, buildErrors.current, slow.current, dropped.current, judges.current, medians.current, cuts.current, shut.current, texts.current, stopped.current]) {
      for (const id of map.keys()) if (!ids.has(id)) map.delete(id);
    }
    syncShaderMsNow.current();
  }, [layers]);

  // Device loss (`Pane.tsx` `onLost` bumps `generation`): turn every shader layer on this chart off (`lost`).
  useEffect(() => {
    if (p.lost === lastLost.current) return;
    lastLost.current = p.lost;
    let changed = false;
    for (const one of layersNow.current) {
      if (one.metaShader && !ownOff(one)) {
        windowShaderOff.set(one.id, { why: "lost", detail: "", version: one.version });
        changed = true;
      }
    }
    if (changed) bump();
  }, [p.lost]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new engine or a device loss replaces the canvas `data-shader-ms` sits on; the sync reads the live canvas through its ref
  useEffect(() => syncShaderMsNow.current(), [p.engine, p.lost]);

  // Fetch each shader layer's module once per plugin version on WebGPU.
  const backend = p.engine?.backend() ?? null;
  const shaderAskKey =
    backend !== "webgpu"
      ? ""
      : layers
          .filter((one) => wantsShader(one.metaShader, offOf(one), "webgpu"))
          .map((one) => `${one.id}\0${one.plugin}\0${one.version}\0${layerWord(one.decl.id)}`)
          .join("|");
  useEffect(() => {
    if (!shaderAskKey || !p.engine || p.engine.backend() !== "webgpu") return;
    let active = true;
    for (const one of layersNow.current) {
      if (!wantsShader(one.metaShader, offOf(one), "webgpu")) continue;
      const word = layerWord(one.decl.id);
      if (cachedShader(shaderCacheKey(one.plugin, one.version, word))) continue;
      void loadShader(one.plugin, one.version, word).then((result) => {
        if (!active || !alive.current) return;
        if (!result.ok && result.off) windowShaderOff.set(one.id, { ...result.off, version: one.version });
        uploadNow.current();
        bump();
      });
    }
    return () => {
      active = false;
    };
  }, [shaderAskKey, p.engine, offOf]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the listed inputs are the rebuild's triggers; the build reads their current values through `now`
  useEffect(() => {
    if (!p.engine) return;
    now.current(true);
    // With no layer bound the list is empty whatever the upload did: no render, which a quiet pane's every new renderer or bar would cost.
    if (layers.length > 0) bump();
  }, [p.engine, layers, p.times, p.times.length, p.timeframe, p.session, p.mode, p.flip, p.hidden, p.foot, tokens, zone, phone]);
  // New rows build or append what they reach; an append writes its raster's columns and uploads nothing else.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` is the layer store's tick; the build reads the store's rows through `now`
  useEffect(() => {
    if (!p.engine || layers.length === 0) return;
    now.current(false);
    bump();
  }, [p.engine, version]);
  useEffect(() => p.camera.subscribe(() => void now.current(false)), [p.camera]);
  useEffect(
    () => () => {
      p.engine?.setLayers([]);
      p.engine?.setFoot(0);
      p.engine?.setBodyShare(null);
    },
    [p.engine],
  );

  return layers.map((one): Drawn => {
    // A layer's binding read is never held itself: before a windowed read is drawn, the one asked says that it waits.
    const w = windows.current.get(one.id);
    const read = (w?.drawn ?? w?.want)?.read ?? one.read;
    const data = layerData(read);
    const build =
      one.custom && phone
        ? PHONE_CUSTOM_REASON
        : !one.custom && !STOCK[one.decl.renderer]
          ? `${one.decl.renderer} is not drawn by this window yet`
          : (buildErrors.current.get(one.id) ?? null);
    const shown = shut.current.has(one.id) ? null : (builds.current.get(one.id) ?? null);
    const handle = one.custom && !phone ? frames.current.get(pluginUrl(`/plugin/${one.plugin}/layer/${one.custom}`))?.handle : undefined;
    const r = shown?.shapes.raster;
    const cut = cuts.current.get(one.id);
    const ready = symbol ? readyOn(one.decl.readiness, classOf(symbol)) : null;
    return {
      id: one.id,
      name: one.name,
      decl: one.decl,
      plugin: one.plugin,
      model: one.model,
      cols: one.cols,
      built: shown,
      note: onBars(one.decl) && !barsOf(p.timeframe, p.session) ? INTRADAY_NOTE : data.waiting ? readingText(ready?.sentence) : (shown?.shapes.note ?? null),
      raster: r && cut ? { spanMs: (r.x1 - r.x0) / r.w, lo: cut.lo, hi: cut.hi, unit: one.cols.units.value, ramp: gradient((one.style.ramp as Ramp | undefined) ?? "thermal", tokens) } : null,
      quads: drawnQuads.current.get(one.id) ?? null,
      band: one.band,
      foot: p.foot.bands.get(one.id) ?? null,
      rows: one.rows,
      dropped: dropped.current.get(one.id) ?? 0,
      delay: data.delay,
      tape: data.tape,
      sampled: data.sampled,
      newest: one.kind ? newestKnowable(data, one.kind, read) : null,
      pace: data.pace,
      error: layerError({ refused: data.refused, build, slow: slow.current.get(one.id) ?? null, shaderOff: offOf(one) ?? shaderUnused(one.metaShader, shown?.shapes) }),
      restart: handle?.gone ? () => (handle.restart(), revive()) : null,
      need: ready?.state === "link" ? ready.sentence : null,
    };
  });
}

/** Where a layer's data point lands in plot px: a time through its bar index and `x`, a dock's 0..1 across its band, a foot's 0..1 up its band of the whole foot (`foot`); `drawn` its raster's quads (x a bar index). */
function placer(one: Drawn, times: number[], plotW: number, x: (i: number) => number, price: (price: number) => number, foot: (v: number) => number): Omit<Placed, "shapes"> {
  const [base, share] = one.foot ?? [0, 1];
  const y = one.decl.slot === "foot" ? (v: number) => foot(base + share * v) : price;
  if (one.band) {
    const [right, w] = one.band;
    const left = plotW - right - w;
    const toPx = (at: number, price: number): [number, number] => [left + at * w, y(price)];
    return { toPx, ...(one.quads && { drawn: { quads: one.quads, toPx } }) };
  }
  const step = stepOf(times);
  return { toPx: (at, price) => [x(barIndex(times, step, at)), y(price)], ...(one.quads && { drawn: { quads: one.quads, toPx: (i, price) => [x(i), y(price)] } }) };
}

/** The segment a label ends: the one at its row and price, the emphasised (wider) one where levels coincide, a segment naming no column. */
function lineAt(shapes: Shapes, row: number, price: number): { set: NonNullable<Shapes["segments"]>[number]; i: number } | undefined {
  let found: { set: NonNullable<Shapes["segments"]>[number]; i: number } | undefined;
  for (const set of shapes.segments ?? []) for (let i = 0; i < set.row.length; i++) if (set.row[i] === row && set.y1[i] === price && set.widthPx > (found?.set.widthPx ?? 0)) found = { set, i };
  return found;
}

/** The plot's px its docks leave free: labels are held left of it. */
export const dockLeft = (layers: Drawn[], plotW: number) => plotW - dockEdge(layers);

type Scales = { times: number[]; plotW: number; edges: [number, number]; x: (i: number) => number; y: (price: number) => number; foot: (v: number) => number; inPrice: (py: number) => boolean; price: (v: number) => string };

/** `items` by `at` (px, top down), each held at least `TAG` below the one above it: levels at nearby prices stay apart. */
function spread<T extends { at: number }>(items: T[]): T[] {
  const sorted = items.toSorted((a, b) => a.at - b.at);
  for (let k = 1; k < sorted.length; k++) sorted[k] = { ...sorted[k]!, at: Math.max(sorted[k]!.at, sorted[k - 1]!.at + TAG) };
  return sorted;
}

/** A level's edge label as `LayerLabels` and `layerTags` read it: its words (`name`, else its column's), its layer's name and its served cell. */
type Level = { key: string; column: string; words: string; layer: string; price: number; unit: Unit | undefined; color: string | undefined; suffix: string; px: number; py: number; from: number | undefined; value: number | undefined };

type Labelled = { id: string; decl: LayerDecl; built: Pick<Built, "shapes"> | null };
/** An edge label in data space: its layer, its set, its index there, its price and its line (`lineAt`). */
type Edge<T> = { one: T; set: NonNullable<Shapes["labels"]>[number]; i: number; price: number; line: ReturnType<typeof lineAt> };

/** The edge labels of `layers`, in layer order then each layer's label order, grouped by what merges: every `taji.levels` layer's together, any other layer's alone. */
function edgesOf<T extends Labelled>(layers: T[]): Edge<T>[][] {
  const groups = new Map<string, Edge<T>[]>();
  for (const one of layers) {
    const shapes = one.built?.shapes;
    if (!shapes?.labels) continue;
    const group = one.decl.renderer === "taji.levels" ? "" : one.id;
    // A box label (`x1`, `y1`) is the renderer's text in data space, not a label at the plot's edge.
    for (const set of shapes.labels.filter((set) => !set.x1))
      set.y.forEach((price, i) => groups.set(group, [...(groups.get(group) ?? []), { one, set, i, price, line: lineAt(shapes, set.row[i]!, price) }]));
  }
  return [...groups.values()];
}

/** `edgesOf` placed on the plot as `LayerLabels` and `layerTags` read them. */
function levelsOf(layers: Drawn[], s: Scales): Level[][] {
  return edgesOf(layers).map((group) =>
    group.map(({ one, set, i, price, line }) => {
      const [px, py] = placer(one, s.times, s.plotW, s.x, s.y, s.foot).toPx(set.x[i]!, price);
      const rows = one.built!.rows as unknown as Record<string, Float64Array>;
      // Only a `future` layer's line starts inside the plot, where a label wider than it crosses its neighbours.
      const from = one.decl.future && line ? placer(one, s.times, s.plotW, s.x, s.y, s.foot).toPx(Math.min(...line.set.x0), price)[0] : undefined;
      return { key: `${one.id}:${set.column}:${i}`, column: set.column, words: set.name ?? wordsOf(set.column), layer: one.name, price, unit: one.cols.units[set.column], color: line && cssOf(line.set.rgba[line.i]!), suffix: set.suffix ?? "", px, py, from, value: rows[set.column]?.[set.row[i]!] };
    }),
  );
}

/** The segments at each price two or more `taji.levels` layers share, by the layer of its first level (`mergedLabels`): the widest agreeing line's at that price, which the renderer haloes (`LayerDraw.glows`). */
export function levelGlows(layers: Labelled[]): Map<string, NonNullable<Shapes["segments"]>> {
  const [group = []] = edgesOf(layers.filter((one) => one.decl.renderer === "taji.levels"));
  const glows = new Map<string, NonNullable<Shapes["segments"]>>();
  for (const { price, levels, first } of mergedLabels(group)) {
    const lines = levels.flatMap((level) => level.line ?? []);
    if (new Set(levels.map((level) => level.one.id)).size < 2 || lines.length === 0) continue;
    const { set } = lines.reduce((a, b) => (b.set.widthPx > a.set.widthPx ? b : a));
    const at = [...set.x0.keys()].filter((k) => set.y0[k] === price && set.y1[k] === price);
    const f = (column: Float64Array) => Float64Array.from(at, (k) => column[k]!);
    const u = (column: Uint32Array) => Uint32Array.from(at, (k) => column[k]!);
    (glows.get(first.one.id) ?? glows.set(first.one.id, []).get(first.one.id)!).push({ x0: f(set.x0), x1: f(set.x1), y0: f(set.y0), y1: f(set.y1), rgba: u(set.rgba), row: u(set.row), widthPx: set.widthPx });
  }
  return glows;
}

/** Each in-plot circle of a layer that draws box labels (a labeled disc, `Absorption 890`), joined with its row's text boxes, in plot px: what a level's label ends left of. */
export function labeledDiscs(layers: Drawn[], s: Scales): Box[] {
  return layers.flatMap((one) => {
    const shapes = one.built?.shapes;
    const boxes = shapes?.labels?.filter((set) => set.x1 && set.y1) ?? [];
    const c = shapes?.circles;
    if (!c || boxes.length === 0) return [];
    const { toPx } = placer(one, s.times, s.plotW, s.x, s.y, s.foot);
    const discs: Box[] = [];
    for (let i = 0; i < c.x.length; i++) {
      const [px, py] = toPx(c.x[i]!, c.y[i]!);
      if (!(px >= 0 && px <= s.plotW && s.inPrice(py))) continue;
      const r = c.rPx[i]!;
      const box = { left: px - r, right: px + r, top: py - r, bottom: py + r };
      for (const set of boxes)
        set.row.forEach((row, k) => {
          if (row !== c.row[i]) return;
          const [[x0, y0], [x1, y1]] = [toPx(set.x[k]!, set.y[k]!), toPx(set.x1![k]!, set.y1![k]!)];
          [box.left, box.right] = [Math.min(box.left, x0, x1), Math.max(box.right, x0, x1)];
          [box.top, box.bottom] = [Math.min(box.top, y0, y1), Math.max(box.bottom, y0, y1)];
        });
      discs.push(box);
    }
    return discs;
  });
}

/** Levels at one served price are one label, `Call wall · Magnet 6,000`, across every `taji.levels` layer: the words in layer order, the cell printed once by the first's unit, at its line's end, held left of the docks; inside the plot's OnCamera. A label whose text band (`TEXT_BAND`) an order's pill (`pills`), the legend (`legend`) or a labeled disc (`discs`, `labeledDiscs`) meets ends left of it, cut to its words or dropped where it would cross the plot's left edge (the axis tag keeps the price); a `future` layer's, where its line is narrower than the label, is cut to its words and dropped where they do not fit (`width` measures text in px). */
export function LayerLabels({ layers, s, width, pills, legend, discs = [] }: { layers: Drawn[]; s: Scales; width: (text: string) => number; pills: Box[]; legend: Box | null; discs?: Box[] }) {
  const edge = dockLeft(layers, s.plotW) - EDGE;
  const marks = [...pills, ...(legend ? [legend] : []), ...discs];
  const labels = levelsOf(layers, s).flatMap((group) =>
    mergedLabels(group.filter((level) => Number.isFinite(level.px) && s.inPrice(level.py) && level.value !== undefined), s.price).map(({ levels, first }) => {
      const words = levels.map((level) => level.words).join(" · ");
      return { key: first.key, left: Math.min(first.px, edge), at: Math.round(first.py), color: first.color, from: first.from, words, text: `${words} ${cellText(first.value!, first.unit, s.price)}${first.suffix}` };
    }),
  );
  return spread(labels).flatMap(({ from, words, text, ...label }) => {
    const [top, bottom] = [label.at - TEXT_BAND.top, label.at - TEXT_BAND.bottom];
    const meets = (left: number) => marks.find((mark) => mark.top < bottom && mark.bottom > top && mark.left < left && mark.right > left - width(text) - LABEL_PAD);
    let left = label.left;
    for (let mark = meets(left); mark; mark = meets(left)) left = mark.left - EDGE;
    // Moved, a label stops at the plot's left edge too: past it the clip would cut its words.
    const floor = left < label.left ? Math.max(from ?? 0, 0) : from;
    const room = floor === undefined ? Infinity : left - floor;
    const fits = [text, words].find((one) => width(one) + LABEL_PAD <= room);
    return fits === undefined
      ? []
      : [
          <span className="layer-label" key={label.key} data-eid="pane.layer.label" style={{ ...LABEL_STYLE, left, top: label.at, color: label.color }}>
            {fits}
          </span>,
        ];
  });
}

/** The `taji.levels` layers' price-axis tags, one for the levels at one price across them: a lone level's `FL 5,985.5`, several's the price alone (`6,000`) with a pip a level (the line's label names them, and two codes overflow the axis), and each level's words and layer for the card. A level off the drawn range is pinned at the nearest edge, its text led by `↑` or `↓`. The pane's tag stack moves `tagAt`. */
export function layerTags(layers: Drawn[], s: Scales) {
  const [group = []] = levelsOf(
    layers.filter((one) => one.decl.renderer === "taji.levels"),
    s,
  );
  const [top, bottom] = s.edges;
  return mergedLabels(group, s.price).map(({ price, levels, first }) => {
    const raw = s.y(price);
    const off = s.inPrice(raw) ? "" : raw < top ? "↑ " : "↓ ";
    const at = Math.min(Math.max(raw, top), bottom);
    const text = `${off}${levels.length > 1 ? "" : `${codeOf(first.column)} `}${cellText(price, first.unit, s.price)}`;
    return { id: levels.map((level) => level.key).join("+"), at, tagAt: at, text, colour: first.color, levels: levels.map(({ words, layer }) => ({ words, layer })) };
  });
}

/** The tags `layerTags` built, each at its stacked `tagAt`; a merged one's card, its levels and their layers, opens left of it while hovered. Inside the axis's OnCamera. */
export function LayerTags({ tags }: { tags: ReturnType<typeof layerTags> }) {
  const [open, setOpen] = useState<string | null>(null);
  return tags.map((tag) => {
    const merged = tag.levels.length > 1;
    return (
      <span
        className="lasttag layer-tag"
        key={tag.id}
        data-eid="pane.layer.tag"
        aria-hidden
        style={{ top: Math.round(tag.tagAt), background: tag.colour }}
        onPointerEnter={merged ? () => setOpen(tag.id) : undefined}
        onPointerLeave={merged ? () => setOpen(null) : undefined}
      >
        {merged && (
          <i className="pips">
            {tag.levels.map((_, k) => (
              <b key={k} />
            ))}
          </i>
        )}
        {tag.text}
        {merged && open === tag.id && <Agree tag={tag} />}
      </span>
    );
  });
}

/** A merged tag's open card; while it shows, its chart carries `data-agree`, which hides the crosshair's axis tags and the unit picker. */
function Agree({ tag }: { tag: ReturnType<typeof layerTags>[number] }) {
  const card = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const chart = card.current?.closest(".chart");
    if (!chart) return;
    flag(chart, "data-agree", true);
    return () => flag(chart, "data-agree", false);
  }, []);
  return (
    <span ref={card} className="layer-agree glass-hud" data-eid="pane.layer.agree">
      <b>{`${tag.levels.length} levels at ${tag.text}`}</b>
      {tag.levels.map((level, k) => (
        <span key={k}>
          {level.words}
          <i>{level.layer}</i>
        </span>
      ))}
    </span>
  );
}

/** The tooltip of the layer instance under the pointer: its served row's columns by unit, `est.` on an estimated one. */
export function LayerTip({ layers, s, cursor, aim }: { layers: Drawn[]; s: Scales; cursor: Signal; aim: () => { px: number; py: number } | null }) {
  const [hit, setHit] = useState<ReturnType<typeof pickAt>>(null);
  const box = useRef<HTMLDivElement>(null);
  const hold = useTipHold(box, hit !== null);
  const { move, leave } = hold;
  const pointer = useRef({ px: 0, py: 0 });
  const shown = useRef({ layers, s, aim });
  shown.current = { layers, s, aim };
  useEffect(
    () =>
      cursor.subscribe(() => {
        const { layers, s, aim } = shown.current;
        const at = aim();
        const placed = layers.map((one): Placed => ({ shapes: one.built?.shapes ?? {}, ...placer(one, s.times, s.plotW, s.x, s.y, s.foot) }));
        const next = at && s.inPrice(at.py) ? pickAt(placed, at.px, at.py) : null;
        if (!at) leave();
        else if (move(next && `${next.layer},${next.row},${next.y},${next.cell}`, { x: at.px, y: at.py })) return;
        setHit((was) => (was?.layer === next?.layer && was?.row === next?.row && was?.y === next?.y && was?.cell === next?.cell ? was : next));
        if (at) pointer.current = at;
        if (at && box.current) Object.assign(box.current.style, { left: `${at.px}px`, top: `${at.py}px` });
      }),
    [cursor, move, leave],
  );
  const one = hit && layers[hit.layer];
  if (!hit || !one?.built || hold.hidden) return null;
  const lines = tipLines(one.built.rows, hit.row, hit.y, one.cols, s.price, hit.cell, hit.outside);
  return (
    <div className={hold.pinned ? "values-tip glass-hud layer-tip pinned" : "values-tip glass-hud layer-tip"} data-eid="pane.layer.tip" ref={box} role="tooltip" style={{ left: pointer.current.px, top: pointer.current.py }}>
      <b>{one.decl.label}</b>
      {lines.map((line) => (
        <span key={line.name}>
          {line.name} {line.text}
          {line.est && <i> est.</i>}
        </span>
      ))}
    </div>
  );
}
