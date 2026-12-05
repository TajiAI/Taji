// The chart's plugin layers in the pane (`layers.ts`): their builds handed to the renderer, their labels at the plot's edge,
// a `taji.levels` line's price-axis tag, and the tooltip of the instance under the pointer.
import { useCallback, useEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { useDisplayTz, useNode, type LinkNode } from "@taji/plugin";
import { needSentence, readyOn, turnedOff } from "@taji/kit/connections/readiness";
import { classOf } from "@taji/kit/state/item";
import { cellText, type Cols, cssOf, frameBuilder, fresh, onPhone, pluginUrl, tipLines, tokensOf, useTipHold, wordsOf, type Judge, type Shapes, type Unit } from "@taji/plugin/layer";
import { lut, STOCK, type Ramp, type Scale } from "@taji/plugin/layer/stock";
import type { Indicator } from "./marks";
import type { LayerDraw, LayerHooks, Renderer } from "./draw";
import type { Signal } from "./frames";
import type { Palette } from "./palette";
import type { Mode } from "@taji/kit/chart/view";
import { drawer } from "./scale";
import { cutoffs, recut } from "./cut";
import {
  BUILD_CAP_MS,
  PHONE_CUSTOM_REASON,
  appendable,
  barIndex,
  barsOf,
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
  mergedLabels,
  newestKnowable,
  overShaderCap,
  pickAt,
  pluginOf,
  projected,
  shaderCacheKey,
  shaderUnused,
  slowBuildText,
  stale,
  stepOf,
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
/** A `main` layer's legend note off an intraday timeframe. */
const INTRADAY_NOTE = "Draws on intraday charts";

/** Window-held shader off state per binding id, cleared if the plugin reseats at a new version. */
const windowShaderOff = new Map<string, ShaderOff & { version: string }>();

/** One lookup a ramp while a token set stands: the renderer keeps a raster's ramp texture while its array is the same. */
const lutsOf = new WeakMap<ReturnType<typeof tokensOf>, Map<Ramp, Uint8Array>>();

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
  decl: LayerDecl;
  plugin: string;
  model: string | null;
  cols: Cols;
  built: Built | null;
  /** A dock layer's band: its right edge's px from the plot's right, and its width. */
  band: [number, number] | null;
  dropped: number;
  error: string | null;
  /** What a link would ready it with on the chart's class (`readiness`), said in place of its read's refusal; null when nothing would or none is missing. */
  need: string | null;
  /** Seconds its stream's status said it runs late, null where live. */
  delay: number | null;
  /** The newest `knowable_utc` its staleness is judged by (`newestKnowable`), UTC s. */
  newest: number | null;
  /** A raster layer's legend key: its column span (ms), its cut-offs and its `value` column's unit. */
  raster: { spanMs: number; lo: number; hi: number; unit: Unit | undefined } | null;
  /** The builder's one-line `note`, the legend's after the name. */
  note: string | null;
  /** The quads its raster was last uploaded as (`projected`), what a pick reads. */
  quads: RasterQuads | null;
};

type Raster = NonNullable<Shapes["raster"]>;
/** A layer's draw under its binding's id. */
type Bound = LayerDraw & { id: string };
/** A raster layer's cut-offs, the raster they were taken on and the visible view, LOD and time they were taken at. */
type Cut = { lo: number; hi: number; raster: Raster; view: View; lod: Lod; at: number };
type Frame = { view: View; lod: Lod };
/** `kind` null until the catalogue names the product's shape. */
type LayerEntry = Omit<Drawn, "raster" | "note" | "quads" | "delay" | "newest" | "need"> & { version: string; metaShader: string | undefined; custom: string | null; read: LayerRead; kind: Kind | null; style: Style };
type PendingBuild = { rows: Built["rows"]; style: string; view: View; lod: Lod; seq: number; started: number; timer: ReturnType<typeof setTimeout> };

/**
 * The pane's layer bindings (`meta.reads`), streamed, built (stock or sandboxed custom) and uploaded to `engine` with their
 * optional WGSL shaders. `frame` is the visible view in UTC ms and price and its LOD, null while the pane draws nothing;
 * `times` the bars' UTC seconds; `price` prints a price, as a box label's text. `canvas` holds `data-shader-ms`; `lost` bumps on GPU device loss. A camera frame rebuilds
 * only a stale layer.
 */
export function useLayers(p: {
  chart: string;
  engine: Renderer | null;
  canvas: RefObject<HTMLCanvasElement | null>;
  lost: number;
  indicators: Indicator[];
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
}): Drawn[] {
  const phone = onPhone();
  const bound = useMemo(() => {
    const seen = new Set<string>();
    return p.indicators.filter((one) => one.meta?.reads?.length && !seen.has(one.id) && seen.add(one.id));
  }, [p.indicators]);
  const any = bound.length > 0;
  const plugins = useNode<PluginRow[]>(any ? "plugins" : null).data;
  const params = useNode<{ id: string; definition: { params?: Record<string, unknown> | null } }[]>(any ? `${p.chart}/indicators` : null).data;
  const symbol = useNode<{ symbol?: string | null }>(any ? `${p.chart}/view` : null).data?.symbol;
  const link = useNode<LinkNode>(any ? "link" : null).data;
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
  const judges = useRef(new Map<string, { version: string; judge: Judge }>());
  const medians = useRef(new Map<string, number>());
  const windows = useRef(new Map<string, Windowed>());
  const cuts = useRef(new Map<string, Cut>());
  /** Each raster's share of texels over its lower cut-off, for `data-layer-shapes`, with the texels and cut-off it was counted on. */
  const shares = useRef(new Map<string, { value: Float32Array; lo: number; share: number }>());
  /** Each layer's box texts drawn, as the renderer last said (`onTexts`), and the draws and view `data-layer-shapes` was last written for. */
  const texts = useRef(new Map<string, number>());
  const shaped = useRef<{ draws: Bound[]; view: View | undefined }>({ draws: [], view: undefined });
  /** The dock layers whose feed is shut: a dock draws the book as it stands, so nothing until the next row. */
  const shut = useRef(new Set<string>());
  const lastLost = useRef(p.lost);
  const [, bump] = useReducer((n: number) => n + 1, 0);

  const layers = useMemo(() => {
    let docks = 0;
    return bound.flatMap((one): LayerEntry[] => {
      const definition = one.meta!.definition;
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
      const style = styleOf(decl, params?.find((each) => each.id === one.id)?.definition.params);
      return [
        {
          id: one.id,
          decl,
          plugin,
          version: row?.version ?? "",
          metaShader: one.meta?.shader,
          custom: customName(decl.renderer),
          read: one.meta!.reads![0]!,
          kind: product?.shape ? { shape: product.shape, columns: product.columns.map((column) => column.name) } : null,
          model: product?.model ?? null,
          cols,
          built: null,
          band,
          dropped: 0,
          error: null,
          style,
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
  /** `data-layer-shapes`, what `taji plugin check`'s `draw` judges: `<binding>:raster:<w>x<h>:<share of texels over the lower cut-off>`, `<binding>:circles:<n>`, the circles in view, `<binding>:rects:<n>`, the rects built, `<binding>:texts:<n>`, the box texts drawn. */
  const syncShapes = (draws: Bound[], view: View | undefined) => {
    shaped.current = { draws, view };
    const canvas = p.canvas.current;
    if (!canvas) return;
    const parts = draws.flatMap((one) => {
      const said: string[] = [];
      if (one.raster) {
        const lo = cuts.current.get(one.id)!.lo;
        // Counted again only for a new raster or cut-off: an upload for another layer's build leaves this one's as it was.
        let held = shares.current.get(one.id);
        if (held?.value !== one.raster.value || held.lo !== lo) {
          let drawn = 0;
          for (const v of one.raster.value) if (v > lo) drawn++;
          shares.current.set(one.id, (held = { value: one.raster.value, lo, share: drawn / one.raster.value.length }));
        }
        said.push(`${one.id}:raster:${one.raster.w}x${one.raster.h}:${held.share.toFixed(4)}`);
      }
      const built = builds.current.get(one.id)!;
      if (built.shapes.circles) said.push(`${one.id}:circles:${circlesIn(built.shapes.circles, view ?? built.view)}`);
      if (built.shapes.rects) said.push(`${one.id}:rects:${built.shapes.rects.x0.length}`);
      if (one.texts?.length) said.push(`${one.id}:texts:${texts.current.get(one.id) ?? 0}`);
      return said;
    });
    if (parts.length > 0) canvas.dataset.layerShapes = parts.join(" ");
    else delete canvas.dataset.layerShapes;
  };
  const syncShapesNow = useRef(() => syncShapes(shaped.current.draws, shaped.current.view));
  syncShapesNow.current = () => syncShapes(shaped.current.draws, shaped.current.view);
  const syncShaderMsNow = useRef(syncShaderMs);
  syncShaderMsNow.current = syncShaderMs;

  /** Takes `one`'s cut-offs on `r` over `frame`, its style's `lower` and `upper` above 0 standing in, and sets them. */
  const cutNow = (one: LayerEntry, r: Raster, frame: Frame) => {
    const auto = cutoffs(r, frame.view);
    const [lower, upper] = [Number(one.style.lower ?? 0), Number(one.style.upper ?? 0)];
    const cut = { lo: lower > 0 ? lower : auto.lo, hi: upper > 0 ? upper : auto.hi, raster: r, view: frame.view, lod: frame.lod, at: performance.now() };
    cuts.current.set(one.id, cut);
    p.engine?.setRasterCut(one.id, cut.lo, cut.hi);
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
    for (const one of layers) {
      const built = builds.current.get(one.id);
      if (!built || p.hidden.has(one.id) || shut.current.has(one.id)) continue;
      const out = projected(built.shapes, one.band ? null : { times: p.times, step }, space);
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
      draws.push({ id: one.id, slot: one.decl.slot as LayerDraw["slot"], band: one.band, shapes: out.shapes, shader, ...(raster && { raster }), ...(texts.length > 0 && { texts }) });
      if (raster) rastered.push([one, built]);
    }
    p.engine.setLayers(draws, hooksRef.current);
    // A footprint candle: a thin body between a `main` layer's two halves of each bar.
    p.engine.setBodyShare(draws.some((one) => one.slot === "main") ? 0.08 : null);
    // A raster the renderer holds anew starts uncut; a whole build is a new raster, cut over the visible view (the built one before a frame).
    const frame = p.frame();
    for (const [one, built] of rastered) {
      const c = cuts.current.get(one.id);
      if (c && c.raster === built.shapes.raster) p.engine.setRasterCut(one.id, c.lo, c.hi);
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
    const first = p.times[0];
    for (const one of layers) {
      // Held until the catalogue names the product's shape: a `marks` row merges as an event, not as its instant.
      if (!one.kind || first === undefined) continue;
      // A `main` layer's read folds onto the chart's intraday bars; off them it reads and draws nothing.
      const bars = one.decl.slot === "main" ? barsOf(p.timeframe, p.session) : undefined;
      if (bars === null) {
        const held = windows.current.get(one.id);
        if (held) unwindowed(held);
        if (builds.current.delete(one.id)) built = true;
        continue;
      }
      // To now, not the last bar's end: a feed's rows after the session's last bar draw in the right margin.
      const w = windows.current.get(one.id) ?? { drawn: null, want: null };
      windows.current.set(one.id, w);
      const read = windowed(w, one.read, one.kind, frame.view, frame.lod, { from: first, to: Math.floor(Date.now() / 1000) + 1 }, bars);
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
      const style = JSON.stringify([one.style, tokens, zone]);
      const was = builds.current.get(one.id) ?? null;
      const inFlight = pending.current.get(one.id) ?? null;
      if (!inFlight && was && appendable(was, data as typeof data & { columns: Built["rows"] }, read, builder, style, frame.view, frame.lod)) {
        const input = { rows: data.columns, units: one.cols.units, view: was.view, lod: was.lod, style: one.style, tokens, zone, read: data.read };
        const wrote = builder.append!(was.shapes, input as never, was.rows.length);
        if (wrote) {
          builds.current.set(one.id, { ...was, rows: data.columns });
          p.engine?.writeRaster(one.id, wrote.first, wrote.last);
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
      const input = { rows: data.columns, units: one.cols.units, view, lod: frame.lod, style: one.style, tokens, zone, read: data.read };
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
        .map((one) => `${pluginUrl(`/plugin/${one.plugin}/layer/${one.custom}`)}\0${one.version}`)
        .join("|");
  const customNeeded = useMemo(() => new Map(customKey ? customKey.split("|").map((each) => each.split("\0") as [string, string]) : []), [customKey]);
  useEffect(() => {
    for (const [src, entry] of frames.current) {
      const want = customNeeded.get(src);
      if (want === undefined || want !== entry.version) {
        entry.handle.dispose();
        frames.current.delete(src);
      }
    }
    for (const [src, ver] of customNeeded) {
      if (!frames.current.has(src)) frames.current.set(src, { version: ver, handle: frameBuilder(src) });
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
    for (const map of [builds.current, buildErrors.current, slow.current, dropped.current, judges.current, medians.current, cuts.current, shut.current, texts.current]) {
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
    bump();
  }, [p.engine, layers, p.times, p.times.length, p.timeframe, p.session, p.mode, p.flip, p.hidden, tokens, zone, phone]);
  // New rows build or append what they reach; an append writes its raster's columns and uploads nothing else.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` is the layer store's tick; the build reads the store's rows through `now`
  useEffect(() => {
    if (!p.engine) return;
    now.current(false);
    bump();
  }, [p.engine, version]);
  useEffect(() => p.camera.subscribe(() => void now.current(false)), [p.camera]);
  useEffect(
    () => () => {
      p.engine?.setLayers([]);
      p.engine?.setBodyShare(null);
    },
    [p.engine],
  );

  return layers.map((one): Drawn => {
    // A layer's binding read is never held itself: before a windowed read answers, its data is none.
    const read = windows.current.get(one.id)?.drawn?.read ?? one.read;
    const data = layerData(read);
    const build =
      one.custom && phone
        ? PHONE_CUSTOM_REASON
        : !one.custom && !STOCK[one.decl.renderer]
          ? `${one.decl.renderer} is not drawn by this window yet`
          : (buildErrors.current.get(one.id) ?? null);
    const shown = shut.current.has(one.id) ? null : (builds.current.get(one.id) ?? null);
    const r = shown?.shapes.raster;
    const cut = cuts.current.get(one.id);
    const ready = symbol ? readyOn(one.decl.readiness, classOf(symbol)) : null;
    return {
      id: one.id,
      decl: one.decl,
      plugin: one.plugin,
      model: one.model,
      cols: one.cols,
      built: shown,
      note: one.decl.slot === "main" && !barsOf(p.timeframe, p.session) ? INTRADAY_NOTE : (shown?.shapes.note ?? null),
      raster: r && cut ? { spanMs: (r.x1 - r.x0) / r.w, lo: cut.lo, hi: cut.hi, unit: one.cols.units.value } : null,
      quads: drawnQuads.current.get(one.id) ?? null,
      band: one.band,
      dropped: dropped.current.get(one.id) ?? 0,
      delay: data.delay,
      newest: one.kind ? newestKnowable(data, one.kind, read) : null,
      error: layerError({ refused: data.refused, build, slow: slow.current.get(one.id) ?? null, shaderOff: offOf(one) ?? shaderUnused(one.metaShader, shown?.shapes) }),
      need: ready?.state === "link" ? needSentence(ready.missing, turnedOff(link)) : null,
    };
  });
}

/** Where a layer's data point lands in plot px: a time through its bar index and `x`, a dock's 0..1 across its band; `drawn` its raster's quads (x a bar index). */
function placer(one: Drawn, times: number[], plotW: number, x: (i: number) => number, y: (price: number) => number): Omit<Placed, "shapes"> {
  if (one.band) {
    const [right, w] = one.band;
    const left = plotW - right - w;
    const toPx = (at: number, price: number): [number, number] => [left + at * w, y(price)];
    return { toPx, ...(one.quads && { drawn: { quads: one.quads, toPx } }) };
  }
  const step = stepOf(times);
  return { toPx: (at, price) => [x(barIndex(times, step, at)), y(price)], ...(one.quads && { drawn: { quads: one.quads, toPx: (i, price) => [x(i), y(price)] } }) };
}

/** The colour of the segment a label ends: the one at its row and price, the emphasised (wider) one where levels coincide, a segment naming no column. */
function colourAt(shapes: Shapes, row: number, price: number): string | undefined {
  let found: { color: string; width: number } | undefined;
  for (const set of shapes.segments ?? []) for (let i = 0; i < set.row.length; i++) if (set.row[i] === row && set.y1[i] === price && set.widthPx > (found?.width ?? 0)) found = { color: cssOf(set.rgba[i]!), width: set.widthPx };
  return found?.color;
}

/** The plot's px its docks leave free: labels are held left of it. */
export const dockLeft = (layers: Drawn[], plotW: number) => plotW - Math.max(0, ...layers.map((one) => (one.band ? one.band[0] + one.band[1] : 0)));

type Scales = { times: number[]; plotW: number; x: (i: number) => number; y: (price: number) => number; inPrice: (py: number) => boolean; price: (v: number) => string };

/** `items` by `at` (px, top down), each held at least `TAG` below the one above it: levels at nearby prices stay apart. */
function spread<T extends { at: number }>(items: T[]): T[] {
  const sorted = items.toSorted((a, b) => a.at - b.at);
  for (let k = 1; k < sorted.length; k++) sorted[k] = { ...sorted[k]!, at: Math.max(sorted[k]!.at, sorted[k - 1]!.at + TAG) };
  return sorted;
}

/** A layer's labels at one served price are one label, `Call wall · Magnet 6,000`: the names in the layer's order, the cell printed once by the first's unit, at its line's end, held left of the docks; inside the plot's OnCamera. */
export function LayerLabels({ layers, s }: { layers: Drawn[]; s: Scales }) {
  const edge = dockLeft(layers, s.plotW) - EDGE;
  const labels = layers.flatMap((one) => {
    const shapes = one.built?.shapes;
    if (!shapes?.labels) return [];
    const { toPx } = placer(one, s.times, s.plotW, s.x, s.y);
    const rows = one.built!.rows as unknown as Record<string, Float64Array>;
    // A box label (`x1`, `y1`) is the renderer's text in data space, not a label at the plot's edge.
    const levels = shapes.labels.filter((set) => !set.x1).flatMap((set) =>
      Array.from(set.x, (x, i) => {
        const [px, py] = toPx(x, set.y[i]!);
        const value = rows[set.column]?.[set.row[i]!];
        if (!Number.isFinite(px) || !s.inPrice(py) || value === undefined) return [];
        return [{ key: `${one.id}:${set.column}:${i}`, column: set.column, price: set.y[i]!, color: colourAt(shapes, set.row[i]!, set.y[i]!), left: Math.min(px, edge), at: Math.round(py), value }];
      }).flat(),
    );
    return mergedLabels(levels).map(({ columns, first }) => ({ key: first.key, left: first.left, at: first.at, color: first.color, text: `${columns.map(wordsOf).join(" · ")} ${cellText(first.value, one.cols.units[first.column], s.price)}` }));
  });
  return spread(labels).map((label) => (
    <span className="layer-label" key={label.key} data-eid="pane.layer.label" style={{ left: label.left, top: label.at, color: label.color }}>
      {label.text}
    </span>
  ));
}

/** A `taji.levels` layer's price-axis tags, `FL 5,985.5`, one for the levels at one price, the price alone (`6,000`; the line's label names them, and two codes overflow the axis). The pane's tag stack moves `tagAt`. */
export function layerTags(layers: Drawn[], s: Scales) {
  return layers
    .filter((one) => one.decl.renderer === "taji.levels" && one.built?.shapes.labels)
    .flatMap((one) => {
      const shapes = one.built!.shapes;
      const levels = shapes.labels!.map((set) => ({ column: set.column, price: set.y[0]!, color: colourAt(shapes, set.row[0]!, set.y[0]!) }));
      return mergedLabels(levels).map(({ price, columns, first }) => {
        const at = s.y(price);
        return { id: `${one.id}:${columns.join("+")}`, at, tagAt: at, text: `${columns.length > 1 ? "" : `${codeOf(first.column)} `}${cellText(price, one.cols.units[first.column], s.price)}`, colour: first.color as string | undefined };
      });
    })
    .filter((tag) => s.inPrice(tag.at));
}

/** The tags `layerTags` built, each at its stacked `tagAt`; inside the axis's OnCamera. */
export function LayerTags({ tags }: { tags: ReturnType<typeof layerTags> }) {
  return tags.map((tag) => (
    <span className="lasttag layer-tag" key={tag.id} data-eid="pane.layer.tag" aria-hidden style={{ top: Math.round(tag.tagAt), background: tag.colour }}>
      {tag.text}
    </span>
  ));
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
        const placed = layers.map((one): Placed => ({ shapes: one.built?.shapes ?? {}, ...placer(one, s.times, s.plotW, s.x, s.y) }));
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
