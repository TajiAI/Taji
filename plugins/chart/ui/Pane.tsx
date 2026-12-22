// One pane of the active desk: marks on its own canvas, axes, crosshair, tags,
// trade marks and the legend in the DOM above them. Every number came from the
// kernel — the page computes the axes and nothing else. A live tick writes one
// instance; only the queried nodes ever rebuild the scene.
import { keepPreviousData, useQueries, useQuery } from "@tanstack/react-query";
import { Menu } from "@base-ui/react/menu";
import { ArrowDown, ArrowUp, Check, ChevronsDownUp, ChevronsRight, ChevronsUpDown, Copy as CloneIcon, Ellipsis, Layers as LayersIcon } from "lucide-react";
import { AnimatePresence, useMotionValue } from "motion/react";
import { Fragment, useCallback, useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type CSSProperties } from "react";
import { items, useTradingSettings, setView, type ViewPatch, DIVIDENDS, invalidate, onFrame, QUOTED, read, Refused, rereadWhere, subscribeBars, PaneSource, SourceRefused, useBarsEach, useChartBars, useDisplayTz, useStyledBars, useNode, useQuote, useQuotes, verb, wantsWebGL, usePaneShown, type BarFrame, type BarRow, type Row, run, act as actOn } from "@taji/plugin";
import { setDisplayTz, useBookAccount, useUndoNote, openPane, send, type Post, queryClient } from "@taji/plugin/window";
import { itemOf, type Session, textOf } from "@taji/kit/state/item";
import { useNow } from "@taji/kit/state/time";
import { addDrawing, addFib, addHorizontal, addPosition, addRectangle, addText, addTrendline, deleteObject, eraseRuns, pauseAlert, regroup, removeAlert, linkStep, removeIndicator, updateIndicator, repricePosition, restartAlert, setAnchors, setCursor, setTimeframe, barsSource, type Anchors, type Extra, type Style, type TimePrice } from "./acts";
import type { Plot } from "@taji/kit/chart/alerts";
import { useIndicatorValues } from "./indicators";
import { Alert as AlertGlyph, Gear, type Style as ChartStyle } from "@taji/kit/shell/tbglyphs";
import { AxisGear, BuyRow, EyeOff as EyeOffGlyph, Lock as LockGlyph, MaximizePane, OrderAdd, ResetView, SellRow, Trash as TrashGlyph, Unlock as UnlockGlyph } from "@taji/kit/ui/glyphs";
import Float from "@taji/kit/ui/Float";
import Said, { useSaid } from "@taji/kit/ui/Said";
import LeftStrip, { toolNamed } from "./LeftStrip";
import Sides from "./Sides";
import type { Compact } from "@taji/kit/shell/compact";
import { hasSession, holdWarm, nextSession, sessionRefusal, useSession } from "./data";
import { zonesFor } from "@taji/kit/shell/zones";
import { enter, fullscreen, typeToChange } from "@taji/kit/shell/keys";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";
import { refusalLine } from "@taji/kit/trade/refusal";
import { sidePrice } from "@taji/kit/trade/rules";
import { feedLines } from "@taji/kit/chart/feed";
import { faced, TICKET, type DraftNode, type TicketNode, type TicketRead } from "@taji/kit/trade/ticket";
import { aligned, rebased } from "./compare";
import { AXIS_START, axisWidth, boldTicks, clearOfTags, columns, AxisHold, edgeClose, hiLo, isDaily, lightFill, stackTags, stampOf, tagSpan, stepOf, textWidth, thirtySecondsStep, thirtySecondsTicks, timeTicks } from "./axes";
import { collapsible, layoutPanes, move, moveTo, resolve, SEPARATOR, stripsOf, toggleCollapse, toggleMaximize } from "./panes";
import PaneSash from "./PaneSash";
import type { StackPane, Mode, ChartSettings as ChartSettingsLook } from "@taji/kit/chart/view";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { closesAt, intraday, sessionDay, streams, timeLeft } from "./countdown";
import { drawnView, fitted, fromSpace, MARGIN_TOP, lockedWindow, loggedStrips, panned, priceScale, ratioOf, rebasing, scaleBold, scaleFormat, scaleTicks, spaced, spacedCandle, spacedSeries, spacedValues, stripFitted, toSpace, type PriceScale } from "./scale";
import { flag } from "./flag";
import ScaleFoot from "./ScaleFoot";
import UnitLabel, { unitOf } from "./UnitLabel";
import NavBar, { navShown } from "./NavBar";
import { unstrand } from "./RangeBar";
import Alerts, { alertShape, formOf, noDrawingAlert } from "./alerts";
import type { Watch } from "@taji/kit/chart/alerts";
import { offersOf, openAlert, sameStudy, type AlertAsk, type Bound } from "./AlertDialog";
import AxisMenu, { hold, limitAt, orderPrice, plusAt, useChartOrders, type Follow, type Held } from "./AxisMenu";
import { Item, Sep, Sub, Template } from "@taji/kit/chart/ctxmenu";
import AgentPoint, { levelsOf, usePoint, type TakeawayNode } from "./AgentPoint";
import "./chart.css";
import Legend, { compareKey } from "./Legend";
import { Lost, useLoss } from "./Lost";
import ScriptBars, { panelFit, panelsOf, panelTick } from "./ScriptBars";
import { openSettings } from "./ChartSettings";
import { PlotRows } from "./Head";
import { groundAt, lookStyle, useChartSettings } from "./settings";
import { brickAt, figureStrokes, type Column, kagiStrokes } from "./bricks";
import { glider, keptOnReread, releaseSpeed, sampled, type Sample } from "./kinetic";
import { COMPUTED, figureReads, fitOfValue, numberedDrawings, numberedProfile, profileSpan, valuesById, type DrawingsRead, type ProfileNodeRead } from "./figures";
import { applyBar, bandIds, boxMethod, BRICKED, brickKey, byBinding, priceLike, styleWords, toMarks, toSeries, unblended, unitFormat, valueColour, volume, withValues, type BoxMethod, type HLine, type Indicator, type ValuesRead } from "./marks";
import { axisTick, fmtPrice, groupText, grouped, legWords, named, orderTick, orderedItem, precision, spell, spreadOf, units, type KernelInstrument, specOf } from "@taji/kit/chart/instrument";
import { asking, atOrAfter, carryOf, covers, echoOf, heldAt, indexOf, keyedIndex, keyedOf, rangePost, timeAt, type Keyed, type RangeAsk } from "./frame";
import { AUTO_REST_MS, autoStep, burst, detent, holdsOld, landOn, lives, rungRatio, seriesOf, switchedTo, warmRungs, type Switch } from "./autozoom";
import AutoGate, { type Gate, GATE_HOLD_MS, haptic } from "./AutoGate";
import { DEFAULT_SPACING, rangeFrame, TimeScale } from "./timescale";
import { minMax, shownSpan, widened } from "./minmax";
import { OnCamera, OnSignal, signal } from "./frames";
import { stepped } from "./cut";
import { DOCK_GAP, dockLeft, type Drawn, labeledDiscs, LayerLabels, layerTags, LayerTags, LayerTip, leasedOf, useLayers } from "./PluginLayers";
import Drawing, { SaveTemplate, VISUAL, visualOrder, type Ask } from "./Drawing";
import { applyChartPost, chartTemplateOf, droppedChart, useChartTemplates, writeChartTemplates } from "./chartTemplates";
import { kept as keptTemplate } from "./templates";
import { barSpan, follow, peerIndex, pointerNow, publish, publishSpan, subscribePointer, subscribeSpan, together } from "./sync";
import { publishPrices } from "@taji/kit/chart/prices";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { axisWheelZoom, editAct, erased, holdAlt, intervalWords, keyAct, locked, paced, magnet, noteKey, nudgeOf, pointerOf, pressAct, resting, scaleAbout, slop, snap45, squared, wheelAct, wheelZoom, ZOOM_STEP } from "./gesture";
import "./gesture.css";
import { axisDrag, fingers, longPress, pinched, taps, track, type Press } from "./press";
import {
  annotations,
  barTime,
  drawnObjects,
  grabAt,
  handlesOf,
  hitObject,
  indexAt as timeIndexAt,
  levelPrice,
  moved,
  overObject,
  paintedObjects,
  postedStyle,
  reorder,
  reshaped,
  type DrawnObject,
  type ObjectBody,
  type ObjectRow,
  type Point,
} from "./objects";
import Ghost, { type GhostView } from "./Ghost";
import { acked, deleteDrawing, moveDrawing, onAck, placeDrawing, relabelDrawing, restyleDrawing, seated, seqOf, stillOwed, type Pending } from "./drawact";
import Orders, { type TagMark } from "./orders";
import { barsOf, footBands, footLabels, holdsFoot, type Box, type FootBands } from "./layers";
import Events from "./events";
import { drawingOf, drawnOf, hideDrawings, setStrip, toolDone, toolOfObject, useStrip, useTool, ZOOM_OUT, type ToolId } from "./tool";
import { pickAt, promptOf, usePicking } from "./pick";
import { admits, defaultLevels, FIB_LEVELS, HUE_TOKENS, huesFor, LABELLED, notePoints, rangeReadout, screenAngle, tagsOf, TOOL_HUE, visibleOn, type DrawingTool, type Edge } from "./drawings";
import DrawTag from "./DrawTag";
import { toggleOwn, useOwn } from "./own";
import { setRemovable } from "./removable";
import { looksOf, panelTitle, titleOf } from "./looks";
import { served, useListing } from "./listing";
import { intervalWord, DIGIT } from "@taji/kit/chart/interval";
import { barWords, setFocused, stacked, useWanted, wantSelected, type Focused, type TreeRow } from "./focus";
import { documentPalette, type Palette } from "./palette";
import { bandOf, bandTop, lastTags, volumeBand, type Candle, type Marks, type Renderer, type View } from "./draw";
import type { Output } from "@taji/kit/chart/buffer";
import { aheadPath, calendarPath, closePath, extendedAt, extendedTagged, sessionBands, sessionBreaks, type CalendarNode } from "./sessions";
import { useMarket } from "./Status";

/** The axes the CSS reserves: `--axis-time`, and `--axis-price` at its floor (the pane measures its own, `priceW`). */
const PAD = { left: 0, top: 0, right: AXIS_START, bottom: 28 };
/** A gesture is over when it has been still this long; then the range commits. */
const SETTLE = 250;
/** The pane's size before its first measure. */
const UNMEASURED = { w: 1, h: 1 };
/** How often a pan posts its range on the way. */
const EDGE_MS = 150;
/** How long the loading cue stands after the last chunk of older history landed. */
const LOAD_CAP = 12_000;

/** How long a series may hold no rows before the plot says it is loading. */
const LOADING_MS = 100;

/** How long the undo note stands. */
const NOTE_MS = 4000;
/** How long a computed drawing's drag rests before the kernel's figures at its anchors are read. */
const ASK_MS = 50;

/** A drawing being drawn: its tool, the points landed and the pointer's last; `held` once its first click landed without a drag; `free` a brush's stroke, a point per move. */
type Draft = { tool: ToolId; points: Point[]; held: boolean; from: { x: number; y: number }; free?: boolean };
/**
 * A handle being dragged (`k`), or the whole drawing (`k` null) from the plot point `from`: the drawing as it would be,
 * drawn in place of the old until the kernel answers.
 */
type Reshape = {
  k: number | null;
  base: DrawnObject;
  shape: DrawnObject;
  from: { x: number; y: number };
  /** Cmd/Ctrl at the press: the release adds a copy where it lands. */
  clone: boolean;
};
/** Shift+click's measure, the page's alone: `done` once its second point lands. */
type Measure = { a: Point; b: Point; done: boolean; from: { x: number; y: number } };
/**
 * The gesture under way as the pointer last moved it, written in place per move and fired through the pane's `stroke`
 * signal: only what draws it re-renders, never the pane, which renders where one starts, lands a point or ends. `hline`
 * a horizontal line's drag; `box` the pane's client rect, read once a render (a layout change renders the pane).
 */
type Gesture = { draft: Draft | null; reshape: Reshape | null; measure: Measure | null; hline: { id: string; price: number } | null; box: DOMRect | null };
/** The tools Shift keeps square on screen: a rectangle's sides, a Gann box's, an ellipse's axes (a circle). */
const SQUARES = new Set<ToolId>(["rect", "gann_box", "ellipse"]);
/** The tools whose second point Shift snaps to 45° off the first. */
const SNAPS = new Set<ToolId>(["trend", "ray", "extended", "info", "angle", "channel", "flat", "disjoint", "regression", "fibext", "fibchannel"]);
/** A weak magnet takes the bar's nearest O/H/L/C only within this many px of the pointer; a strong one always. */
const WEAK_PX = 20;
/** A fib level tag's height over its level, in px (`.fib-tag`). */
const FIB_TAG_H = 20;
/** A position tag's height beyond its zone, in px (`.pos-tag`). */
const POS_TAG_H = 20;
/** A placed position's span in bars, and its stop's distance as a share of the visible prices (the target's is twice it). */
const POS_BARS = 20;
const POS_RISK = 0.05;
/** A cursor held still this long on the plot shows the bar's values (a long press). */
const LONG_PRESS = 500;
/** The pane's own controls over the plot: a press there is theirs. */
const CHROME = ".jump-live, .axis-foot, .axis-unit, .pane-nav, .source-refused";
/** A refusal's tags for a provider the kernel holds no session on. */
const UNREACHED = new Set(["not_linked", "vault_locked"]);
/** What neither pans nor zooms the chart under it. */
const UNZOOMED = `.pane-hud, .pane-btns, .pane-sep, .orders .ol, .orders .add, .axcross, .orderline, .alertline, .handle, .text-note, ${CHROME}`;
/** At this plot width and under, the pane buttons fold into one Manage panes menu. */
const MANAGE_PANES_W = 665;
/** The pane buttons' fade, in and out. */
const FADE_MS = 400;
/** The pane buttons' inset under their pane's top: `.pane-btns`' margin-top. */
const BUTTONS_INSET = 4;
const MANAGE_ORDER = ["maximize", "collapse", "restore", "up", "down", "close"];
/** A collapsed pane's Restore takes Collapse's slot and hint. */
const MANAGE_HINT: Record<string, { keys: ShortcutId }> = { maximize: { keys: "maximizeDouble" }, collapse: { keys: "collapseDouble" }, restore: { keys: "collapseDouble" } };

/** How long a legend title click waits for its pane's focus to land. */
const TITLE_LAPSE_MS = 1000;

/** React bubbles a portal's events (a dialog, a menu, the selected drawing's bar) through its owner; the pane takes only its own DOM's. */
const mine =
  <E extends React.SyntheticEvent>(on: (event: E) => void) =>
  (event: E) => {
    if (event.currentTarget.contains(event.target as Node)) on(event);
  };

/** A drawing as Cmd+C took it, in time and price, so any pane pastes it. */
type Copied = { anchors: Anchors; style: Style; extra: Extra };
/** The plot menu's rows that come and go: Reset chart view, the alert and order rows, Remove drawings, Remove indicators. */
type PlotMenuRows = { reset: boolean; trade: boolean; drawings: boolean; indicators: boolean };
/** The page's clipboard of drawings: in-page, never the system's. */
let copied: Copied[] = [];
/** The last new drawing's client id: a ghost's key until the reply names it. */
let ghostSeq = 0;

/** What a frame draws through: the window, its price scale, each strip's scale. */
type Camera = { visible: View; y: PriceScale; stripYs: PriceScale[] };
type Aim = { i: number; px: number; py: number; keyed?: Keyed };

/** Whether two fits frame the same window: a tick that leaves it so moves nothing placed by the camera alone. */
const sameView = (a: View, b: View) =>
  a.i0 === b.i0 && a.i1 === b.i1 && a.p0 === b.p0 && a.p1 === b.p1 && a.priceTop === b.priceTop && a.priceH === b.priceH && a.strips.length === b.strips.length && a.strips.every((one, k) => one.top === b.strips[k]!.top && one.h === b.strips[k]!.h && one.p0 === b.strips[k]!.p0 && one.p1 === b.strips[k]!.p1);

/** Percent's zero: the first visible bar, whose close is the main series' base. */
const zeroOf = (rows: Row[], i0: number) => Math.min(Math.max(Math.ceil(i0), 0), rows.length - 1);

const EMPTY: Row[] = [];
const NO_LEGS: NonNullable<ReturnType<typeof spreadOf>>["legs"] = [];
/** The bodies' data in the objects' order, one array while none changes (`useQueries`' `combine`). */
const dataOf = (bodies: { data: ObjectBody | undefined }[]) => bodies.map((one) => one.data);
/** Joined ids back to their list. */
const idsOf = (joined: string) => (joined === "" ? [] : joined.split("\n"));
/** A computed drawing a reshape moved, whose figures the kernel previews; null for any other. */
const computedOf = (r: Reshape | null) => (r && r.shape !== r.base && r.shape.kind === "drawing" && COMPUTED.has(r.shape.tool) ? r.shape : null);
/** The preview read of the reshape on `chart`'s `rows`; null where it needs none. */
function askOf(r: Reshape | null, chart: string, rows: Row[]): string | null {
  const dragged = computedOf(r);
  return dragged ? `${chart}/drawings/values?${r!.clone ? `tool=${dragged.tool}` : `id=${encodeURIComponent(dragged.id)}`}&anchors=${dragged.points.map((p) => barTime(rows, p.i)).join(",")}` : null;
}
/**
 * The drawings painted with the reshape's in its place, in its own style and extends, never twice: a computed drawing
 * wears the kernel's figures once `preview`, the answer at `previewPath`, is the one for its very anchors.
 */
function paintedIn(objects: DrawnObject[], r: Reshape | null, chart: string, rows: Row[], indexAt: (rows: Row[], t: number) => number, previewPath: string | null, preview: DrawingsRead | undefined) {
  if (!r) return paintedObjects(objects, null);
  const dragged = computedOf(r);
  if (!dragged || previewPath !== askOf(r, chart, rows)) return paintedObjects(objects, r);
  const at = dragged.points.map((p) => barTime(rows, p.i));
  const value = numberedDrawings(preview)?.drawings.find((one) => one.id === (r.clone ? null : dragged.id) && one.from === Math.min(...at));
  return paintedObjects(objects, { ...r, shape: value ? { ...dragged, ...fitOfValue(value, (t) => indexAt(rows, t)) } : dragged });
}
/** The drawings in the renderer's space. */
const objectsIn = (objects: DrawnObject[], style: Marks["style"], mode: Mode, flip: boolean) => spaced({ candles: [], series: [], objects, style, last: null }, mode, flip).objects;
/** The settings the renderer draws the bars by (`Renderer.setLook`). */
const STYLE_LOOK = [
  "body_up", "body_down", "border_up", "border_down", "wick_up", "wick_down", "body", "border", "wick", "prev_close_colors", "last_line", "background",
  "bar_up", "bar_down", "hlc_bars", "line_color", "area_line", "hlc_high", "hlc_low", "hlc_close", "baseline_top", "baseline_bottom", "baseline_level",
  "column_up", "column_down", "column_prev_close", "high_low_color", "brick_up", "brick_down",
] as const satisfies readonly (keyof ChartSettingsLook)[];
const EMPTY_INDICATORS: Indicator[] = [];
/** No foot layer shown: one object, so a pane without one never re-renders or uploads for its foot. */
const NO_FOOT: FootBands = { bands: new Map(), total: 0 };
const EMPTY_SYMBOLS: string[] = [];
const EMPTY_PANES: StackPane[] = [];

type ViewNode = {
  symbol: string | null;
  timeframe: string | null;
  visible_range: { start_utc: number; end_utc: number } | null;
  scale: Mode;
  style: ChartStyle;
  /** The renko/range box; null takes the ATR's. */
  box: number | null;
  /** The box the brick styles draw with, the kernel's, as a decimal string; null off them or with no bars. */
  box_size?: string | null;
  box_method?: BoxMethod | null;
  compare: string[];
  profile: boolean;
  /** A spread pane draws its legs. */
  legs?: boolean;
  /** The pane stack; empty is the default. */
  panes?: StackPane[];
  /** The price axis drawn top to bottom. */
  invert?: boolean;
  /** Price units per bar width while the price is locked to the bars; null unlocked. */
  ratio?: number | null;
  axis?: "right" | "left";
  settings?: Partial<ChartSettingsLook>;
  /** ADJ: the pane's bars on the dividend basis. */
  adjust_dividends?: boolean;
  /** The bars' session; absent, the kernel's own. */
  session?: Session;
  /** The provider the pane is pinned to (`chart/set_provider`); null the hub's ranking. */
  pin?: string | null;
  /** An older day's frozen span, whose rows never move; null on a streamed pane. */
  window?: { from: number; to: number } | null;
};
/** The view as the pane renders it: the window the kernel holds is followed off the cache (`followRange`), so its echo of a settled gesture renders nothing. */
type Unranged = Omit<ViewNode, "visible_range">;
const unranged = ({ visible_range: _, ...rest }: ViewNode): Unranged => rest;
type Extent = { first_utc: number; last_utc: number };
/** `value` once it has held still for `ms`; null at once. */
function useSettled<T>(value: T | null, ms: number): T | null {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    if (value === null) return setSettled(null);
    const at = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(at);
  }, [value]);
  return value === null ? null : settled;
}
/** A refusal's words as the pane says them, a sentence. */
const sentence = (words: string) => words.charAt(0).toUpperCase() + words.slice(1);
/** `values` aligned to `rows`: they may land before or after the rows they were read against. */
const fits = (values: ValuesRead, rows: Row[]) => values.count === rows.length && values.last_utc === (rows.at(-1)?.t ?? null);
type Fill = { id: string | null; execution_id: string; at: number; instrument: KernelInstrument; side: string; qty: string; price: string };

type PaneProps = {
  deskId: string;
  paneId: number;
  /** The focused pane: the one an undo note shows on and the drawing strip draws in. */
  active?: boolean;
  /** The chart the window watches (the focused chart, or the last one focused while another kind's pane is): its state is
   *  what sibling panes read. */
  watched?: boolean;
  /** Hands the head and the bottom bar this pane's acts; null on unmount. */
  register?: (paneId: number, api: PaneApi | null) => void;
  /** A letter typed on the pane: the toolbar's symbol search opens holding it. */
  onSymbolKey?: (key: string) => void;
  /** On the phone: Sell | Buy under the legend and no drawing strip (the chip row's Draw has it); on its side the plot alone. */
  compact?: Compact;
};

/** The px the docks and their gap cover at the plot's right, which the time scale keeps the newest bar's slot clear of; a pan may still move bars under them. */
export const dockPad = (shown: Drawn[], plotW: number) => (shown.some((one) => one.band) ? plotW - dockLeft(shown, plotW) + DOCK_GAP : 0);

/** What the window's bars drive on a pane, for the pane they follow. */
export type PaneApi = {
  style: ChartStyle;
  setStyle: (style: ChartStyle) => void;
  /** The view moved to `t`; the reason it cannot, else null. */
  goTo: (t: number) => string | null;
  /** A range's answer and the start it posted: 202 while older history loads. */
  onRange: (status: number, from: number) => void;
  /** The first drawn bar's time; null with no bars. The node's window lags a pan, which posts nothing. */
  start: () => number | null;
  /** The Create alert dialog at the last price. */
  alert: () => void;
};

/** A daily bar's session date: its stamp is that date's UTC midnight (axes.ts `DAY_ZONE`). */
const SESSION_DATE = new Intl.DateTimeFormat("en-CA", { timeZone: "UTC" });
/** The drawing menu's Clone and Visual order glyphs, in a context-menu row's icon cell. */
const CloneGlyph = () => <CloneIcon strokeWidth={1.5} />;
const LayersGlyph = () => <LayersIcon strokeWidth={1.5} />;
/** The arrow keys' pace window. */
const ARROW_MS = 100;
/** The extended-session tag's word. */
const EXT_WORD = { pre: "Pre", post: "Post", overnight: "Overnight" } as const;

export default function Pane({ deskId, paneId, active = false, watched = false, register, onSymbolKey, compact = null }: PaneProps) {
  useKeymap();
  const chart = `desk/${deskId}/chart/${paneId}`;
  const canvas = useRef<HTMLCanvasElement | null>(null);
  /** The canvas mounted now: a new one per chart and per lost device (`generation`), which gets its own renderer. */
  const [drawnOn, setDrawnOn] = useState<HTMLCanvasElement | null>(null);
  const holdCanvas = useCallback((el: HTMLCanvasElement | null) => {
    canvas.current = el;
    setDrawnOn(el);
  }, []);
  const overlay = useRef<HTMLDivElement>(null);
  /** The pane's own React renders, which `Pane.ticks.dom.test.tsx` reads. */
  const renders = useRef(0);
  useLayoutEffect(() => {
    if (overlay.current) overlay.current.dataset.renders = String(++renders.current);
  });

  const [engine, setEngine] = useState<Renderer | null>(null);
  const [backend, setBackend] = useState("…");
  const [output, setOutput] = useState<Output>();
  const [size, setSize] = useState(UNMEASURED);
  /** The price axis's width, measured off its labels; `--axis-price` on the pane. */
  const [priceW, setPriceW] = useState(AXIS_START);
  /** Whether the price axis grew since the camera last moved (`AxisHold`). */
  const [axisHold] = useState(() => new AxisHold());
  const [dragging, setDragging] = useState<string | null>(null);
  /** A dragged horizontal line where it was let go; `was` its body when posted, the price shown until the cache's moves past it. */
  const [preview, setPreview] = useState<(HLine & { posted?: { was: ObjectBody | undefined } }) | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** The crosshair's bar, the pointer's x it was read at, and y, written on a frame (`paintCursor`), never React state;
   *  `keyed` the keyboard's (⇧←/⇧→, Home, End), at the bar's close, held by the bar's time on its series. */
  const aimed = useRef<Aim | null>(null);
  /** The + held (`hold`) at the pointer last on it or its tag, where the + rides. */
  const axisHeld = useRef<Held | null>(null);
  /** An order line is being dragged: the crosshair hides and the legend holds the row it read. */
  const [ordering, setOrdering] = useState<number | null | false>(false);
  /** Where the order and position tags draw (`orders.tsx`), whose rows hide the tick labels under them. */
  const [orderTags, setOrderTags] = useState<TagMark[]>([]);
  /** Where its pill groups draw, for the level labels to stand clear of. */
  const [orderPills, setOrderPills] = useState<Box[]>([]);
  const layerLabelsEl = useRef<HTMLDivElement>(null);
  /** The legend's box in the level labels' px, for them to stand clear of as of the pills. */
  const [legendBox, setLegendBox] = useState<Box | null>(null);
  const [rangeStatus, setRangeStatus] = useState<number | null>(null);
  /** The start the pane's own 202 asked for, and when it or the last chunk of older history landed. */
  const [loading, setLoading] = useState<{ from: number; at: number } | null>(null);
  const executionLabels = useTradingSettings().execution_labels;
  const [, setRev] = useState(0);
  /** A render for a live frame gone in among the tail's rows, which then is a new array: the marks rebuild off it. */
  const [, setRegrown] = useState(0);
  /** The tokens' colours for the stamped look; a switch hands the renderer the new one (`setPalette`). */
  const palette = documentPalette();
  // Filled on every render, not only in the renderer's effect: a remount
  // (a page, then Chart) draws the legend's cached indicators before it, and an
  // empty list made their colour undefined and blanked the page.
  const colours = useRef<string[] | null>(null);
  colours.current = palette.series;
  const [tool, setTool] = useTool();
  const strip = useStrip();
  /** An indicator's `confirm` inputs being picked on this chart: a click fills them, Escape adds nothing. */
  const picking = usePicking();
  const pickHere = picking?.chart === chart ? picking : null;
  /** The legend rows the eye hides: this window's alone, never posted. */
  const [eyes, setHidden] = useState<ReadonlySet<string>>(() => new Set());
  /** The legend's symbol or interval word clicked: its search or Change interval box opens once this pane is focused,
   *  as a click focuses the pane first; the box opens on the comma's terms, the interval selected. */
  const [titled, setTitled] = useState<"symbol" | "interval" | null>(null);
  useEffect(() => {
    if (!titled) return undefined;
    if (!active) {
      // A refused or lost focus_pane never focuses it: the click lapses, never opening anything unasked later.
      const lapse = setTimeout(() => setTitled(null), TITLE_LAPSE_MS);
      return () => clearTimeout(lapse);
    }
    setTitled(null);
    if (titled === "symbol") onSymbolKey?.("");
    else document.querySelector(`[data-eid="w.${paneId}.interval"]`)?.dispatchEvent(new CustomEvent(DIGIT, { detail: "," }));
    return undefined;
  }, [titled, active]);
  /** The picked drawings, the last one primary (its bar, box and handles); Cmd+click adds or drops one. */
  const [selection, setSelection] = useState<string[]>([]);
  const pick = (id: string | null) => setSelection(id ? [id] : []);
  /** The selected drawing's box, which its bar is anchored to. */
  const [selBox, setSelBox] = useState<HTMLElement | null>(null);
  /** The gesture as it stands, one object written in place: a handler or a signal's render reads it live. */
  const g = useRef<Gesture>({ draft: null, reshape: null, measure: null, hline: null, box: null }).current;
  g.box = null;
  /** Each move of a gesture: what draws it listens (`OnSignal`, `Ghost`). */
  const [stroke] = useState(signal);
  /** A gesture's start, a point landed, its end: the pane renders. */
  const [, landed] = useReducer((n: number) => n + 1, 0);
  const setDraft = (next: Draft | null) => {
    g.draft = next;
    landed();
  };
  /** Drawings acted on that the cache does not draw yet: a new one until its reply and body land, a moved one until its patch renders. */
  const [pending, setPending] = useState<Pending[]>([]);
  /** A text being typed at `at`: a new one, or the drawing `id`'s content; `tool` a text drawing's, posted on `points`. */
  const [noting, setNoting] = useState<{ at: Point; id: string | null; text: string; tool?: DrawingTool; points?: Point[] } | null>(null);
  /** Whether its editor is yet to end: ending moves the focus, whose blur would end it again. */
  const editing = useRef(false);
  editing.current = noting !== null;
  /** Alt held while a tool draws: the demonstration cursor over the plot. Its keys, never a pointer move. */
  const [alt, setAlt] = useState(false);
  useEffect(() => holdAlt(window, setAlt), []);
  /** The long press's values: the bar under the pointer while the cursor is held still. */
  const [valuesAt, setValuesAt] = useState<{ i: number; x: number; y: number } | null>(null);
  const holding = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** The press a second finger ends: a pan's, or the price axis's drag. */
  const pressing = useRef<(() => void) | null>(null);
  /** On the phone, a finger's long press waiting to open the menu its right click would. */
  const holdOff = useRef<(() => void) | null>(null);
  const axisTaps = useState(taps)[0];
  /** On the phone: a second finger ends the press and pinches time about the pair's centre; the one left pans on. */
  const pinchOn = useRef<Parameters<typeof fingers>[0]>(null!);
  const finger = useState(() => fingers({ stop: () => pinchOn.current.stop(), pinch: (was, now) => pinchOn.current.pinch(was, now), pan: (at) => pinchOn.current.pan(at) }))[0];
  const owned = useOwn();
  const setReshape = (next: Reshape | null) => {
    g.reshape = next;
    if (!next) askAt(null);
    landed();
  };
  const setMeasure = (next: Measure | null) => {
    g.measure = next;
    landed();
  };
  /** The plot menu: where it opened and on what; `rows` its rows that come and go, fixed at its open so none moves under the pointer while it is open (the menu's foot is clamped to the window's, so a row added grows it upward). */
  const [menu, setMenu] = useState<{ x: number; y: number; id: string | null; price: number; i: number; rows: PlotMenuRows } | null>(null);
  /** Lock vertical cursor line by time: the crosshair's vertical stays at this bar time, the window's alone. */
  const [lockedT, setLockedT] = useState<number | null>(null);
  /** The price axis's right-click menu, at the click. */
  const [axisMenu, setAxisMenu] = useState<{ x: number; y: number } | null>(null);
  const [alertMenu, setAlertMenu] = useState<{ x: number; y: number; watch: Watch } | null>(null);
  const [timeMenu, setTimeMenu] = useState<{ x: number; y: number } | null>(null);
  const nav = useRef<HTMLDivElement>(null);
  /** The price window the axis was dragged to, in price; null while it fits the bars. Written on a frame; `auto` its React face. */
  const manual = useRef<[number, number] | null>(null);
  /** Each indicator pane's values held by its `A` turned off, keyed by its indicators; absent, it fits its series. */
  const [stripHolds, setStripHolds] = useState<Record<string, [number, number]>>({});
  const [auto, setAuto] = useState(true);
  /** A render: what no camera frame redraws (the profile, a percent scale's new zero) asked for one. */
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const undone = useUndoNote();
  const [note, setNote] = useState(false);
  useEffect(() => {
    if (!undone || !active) return;
    setNote(true);
    const hide = setTimeout(() => setNote(false), NOTE_MS);
    return () => clearTimeout(hide);
  }, [undone?.n]);

  // ── the reads ────────────────────────────────────────────────────────────
  const viewPath = `${chart}/view`;
  const view = useNode<ViewNode, Unranged>(viewPath, unranged);
  // The pane's view picks are the kernel's, which the agent sets too; a pick here posts and the frame redraws it.
  /** The scale picked; comparing shows percent over it. */
  const scalePick = view.data?.scale ?? "linear";
  const flip = view.data?.invert ?? false;
  const ratio = view.data?.ratio ?? null;
  const side = view.data?.axis ?? "right";
  const compared = view.data?.compare ?? EMPTY_SYMBOLS;
  // A compared symbol removed (the legend's ✕, Compare's, the agent's) drops its eye: compared again, it shows.
  useEffect(() => {
    setHidden((was) => {
      const kept = [...was].filter((key) => !key.startsWith(compareKey("")) || compared.some((one) => compareKey(one) === key));
      return kept.length === was.size ? was : new Set(kept);
    });
  }, [compared]);
  const spread = useMemo(() => spreadOf(textOf(view.data?.symbol ?? "")), [view.data?.symbol]);
  // A spread's bars are flat, which candles draw as dashes: its default is a line.
  const kernelStyle = view.data?.style ?? "candles";
  const style = spread && kernelStyle === "candles" ? "line" : kernelStyle;
  const profiling = view.data?.profile ?? false;
  const styled = useRef(style);
  styled.current = style;
  const pickView = (patch: ViewPatch) => void send(setView(chart, patch));
  const look = useChartSettings(chart);
  const chartTemplates = useChartTemplates();
  const [namingChart, setNamingChart] = useState(false);
  const bars = useChartBars(chart);
  const values = useIndicatorValues(chart, bars.data?.rows);
  const objects = useNode<ObjectRow[]>(`${chart}/objects`);
  const arranged = useNode<LayoutNode>(`desk/${deskId}/layout`).data;
  const sync = arranged?.sync;
  const crossSync = sync?.crosshair ?? false;
  const syncing = useRef(crossSync);
  syncing.current = crossSync;
  /** Time and Date range: the layout's, applied by the window across its charts. */
  const beside = useRef(arranged?.panes);
  beside.current = arranged?.panes;
  const spanSync = useRef({ time: false, date_range: false });
  spanSync.current = { time: sync?.time ?? false, date_range: sync?.date_range ?? false };

  const entries = useMemo(() => annotations(objects.data ?? []), [objects.data]);
  // The bodies are read one node at a time: the drawn set changes on what has actually landed, never on a new array of the same.
  const bodies = useQueries({
    queries: entries.map((o) => ({
      queryKey: ["read", `${chart}/objects/${o.id}`],
      queryFn: ({ signal }) => read(`${chart}/objects/${o.id}`, signal) as Promise<ObjectBody>,
    })),
    combine: dataOf,
  });

  // ── a switch: the auto timeframe's, or a change of session or interval (`autozoom.ts`) ──
  const viewIdentity = seriesOf(view.data?.symbol ?? "", view.data?.timeframe ?? "", view.data?.session ?? "");
  const liveBase = bars.data?.rows ?? EMPTY;
  // The camera: the time scale (`timescale.ts`), which every gesture moves
  // outside React, then the price fit over what it shows. `x` and `y` read it
  // live, so a handler made on an older render still lands where the pointer is.
  const [time] = useState(() => new TimeScale());
  const tail = useRef<Row[]>(EMPTY);
  const held = useRef<Row[] | null>(null);
  /** The rows the pane draws, for the callbacks that outlive a render. */
  const drawnRows = useRef<Row[]>(EMPTY);
  /** A switch in flight (`Switch`); it ends on its landing, its refusal, a symbol change, auto turned off on an auto one, or the pane's unmount. */
  const switched = useRef<Switch | null>(null);
  const seen = useRef(viewIdentity);
  if (seen.current !== viewIdentity) {
    switched.current = switchedTo(switched.current, seen.current, viewIdentity, held.current ?? EMPTY, drawnRows.current, time);
    seen.current = viewIdentity;
  }
  if (switched.current && !lives(switched.current, viewIdentity, look.auto_timeframe)) switched.current = null;
  if (switched.current?.from === viewIdentity) switched.current.rows = liveBase;
  useEffect(() => () => void (switched.current = null), []);
  const inFlight = switched.current;
  const holdingOld = holdsOld(inFlight, viewIdentity, liveBase, bars.data?.whole ?? false, view.data?.timeframe ?? "");
  /** The series the pane draws: the view's, but the old one while a switch holds its rows. */
  const identity = holdingOld ? inFlight.from : viewIdentity;

  // ── the tail, which the live stream writes in place ──────────────────────
  const base = holdingOld ? inFlight.rows : liveBase;
  /** The rows last drawn of a left series (`BarsNode.kept`), which a switch may hold on after its bars are another's. */
  const keptRows = useRef<Row[] | null>(null);
  if (bars.data?.kept) keptRows.current = liveBase;
  const kept = base === keptRows.current;
  if (held.current !== base) {
    held.current = base;
    tail.current = base.slice();
  }
  const timeRows = tail.current;
  const spec = useMemo(() => specOf(bars.data?.instrument), [bars.data?.instrument]);
  const cls = spec.class;
  /** The picked box, which the kernel drops on a symbol or timeframe change. */
  const boxPick = view.data?.box ?? null;
  // The box the brick styles draw with is the kernel's (`view.box_size`, `box_method`): the pick, the Percentage LTP or the ATR.
  const box = view.data?.box_size != null ? Number(view.data.box_size) : 0;
  const method = boxMethod(view.data?.box_method ?? null, look.box_percent);
  // Heikin Ashi and the brick styles are the kernel's rows (`/ws/market`'s styled stream, a frozen span's styled `get`).
  const words = useMemo(
    () => styleWords(style, view.data?.box_size ?? null, look.line_break_lines, look.pnf_reversal, look.pnf_one_step_back),
    [style, view.data?.box_size, look.line_break_lines, look.pnf_reversal, look.pnf_one_step_back],
  );
  const styledLive = useStyledBars(chart, words);
  // A box the kernel sizes anew (ATR's drifting on a reread) is another subscription, empty until its first frame: the
  // bricks of this symbol and style already shown stay meanwhile, so the pane never empties and frames again.
  const styledKept = useRef<{ key: string; node: NonNullable<typeof styledLive> } | null>(null);
  // A refused box keeps nothing: its refusal shows at once, and a later box never stands the refused node in meanwhile.
  if (styledLive) styledKept.current = styledLive.refused === null ? { key: `${identity}|${style}`, node: styledLive } : null;
  const styledBars = styledLive ?? (words !== null && styledKept.current?.key === `${identity}|${style}` ? styledKept.current.node : undefined);
  /** Heikin Ashi's bars aligned to the time rows by bucket, a bar the kernel has not styled yet drawn as it is. */
  // Rebuilt on a new epoch of the kernel's rows (a history frame), a history load or a regrown tail, never on a tick: the
  // kernel's in-place frames are written to the renderer as they land (`drawStyled` below).
  const haEpoch = style === "heikin" ? (styledBars?.epoch ?? 0) : 0;
  const styledNow = useRef(styledBars);
  styledNow.current = styledBars;
  const haHeld = useRef<{ epoch: number; rows: Row[]; candles: Candle[] } | null>(null);
  if (style !== "heikin") haHeld.current = null;
  else if (haHeld.current?.epoch !== haEpoch || haHeld.current.rows !== timeRows) {
    const by = new Map((styledBars?.rows ?? []).map((one) => [one.t, one]));
    haHeld.current = { epoch: haEpoch, rows: timeRows, candles: toMarks({ rows: timeRows.map((one) => by.get(one.t) ?? one) }, []).candles };
  }
  const haRows = haHeld.current?.candles ?? null;
  /** How many Heikin Ashi candles the renderer holds, and the epoch they were drawn on. */
  const haCount = useRef(0);
  const haDrawn = useRef(-1);
  /** The kernel's Heikin Ashi bar at time `t` as the candle at index `i`; null until its frame lands. */
  const haBar = useRef((t: number, i: number): Candle | null => {
    const rows = styledNow.current?.rows ?? [];
    for (let k = rows.length - 1; k >= 0 && rows[k]!.t >= t; k--) if (rows[k]!.t === t) return toMarks({ rows: [rows[k]!] }, []).candles.map((one) => ({ ...one, i }))[0]!;
    return null;
  });
  /** The kernel's refusal to style the bars (`too_many_rows`): the pane draws none and says why. */
  const refused = BRICKED.has(style) ? (styledBars?.refused ?? null) : null;
  // The brick styles change the bar count, so in them the bricks stand in for the rows everywhere an index is a bar.
  const bricks = BRICKED.has(style) ? ((styledBars?.rows ?? EMPTY) as Column[]) : null;
  /** Kagi's and point & figure's lines, in price: they draw in place of the bricks' candles. */
  const strokes = useMemo(
    () => (style === "kagi" && bricks ? kagiStrokes(bricks) : style === "point_figure" && bricks ? figureStrokes(bricks, box) : undefined),
    [bricks],
  );
  const bricked = bricks !== null;
  const rows = bricks ?? timeRows;
  const indexAt = bricked ? brickAt : timeIndexAt;
  drawnRows.current = rows;
  /** The rows as of the last bar in: a new array when one is appended or goes in, the same across a tick's in-place write. */
  const count = rows.length;
  const rowsNow = useMemo(() => rows.slice(0, count), [rows, count]);
  const valued = useRef<ValuesRead | null>(null);
  if (values && fits(values, base)) valued.current = values;
  const fitting = valued.current && fits(valued.current, base) ? valued.current.indicators : EMPTY_INDICATORS;
  // An output with no value in the range (an option switched off) is neither drawn nor listed.
  const boundIndicators = useMemo(() => withValues(fitting), [fitting]);
  // Indicators read time bars, so bricks draw none.
  const indicators = bricked ? EMPTY_INDICATORS : boundIndicators;
  /** What draws nothing: the legend's eyes, and every indicator while the strip hides them. */
  const hidden = useMemo(
    () => (strip.hide.indicators ? new Set([...eyes, ...indicators.map((one) => one.id)]) : eyes),
    [eyes, indicators, strip.hide.indicators],
  );
  /** Hides the main series: its marks, last-price tags and high and low labels draw nothing. */
  const seriesHidden = eyes.has("series");
  /** Each output's look (`looks.ts`), its colour where none was picked. */
  const looks = useMemo(() => looksOf(indicators, palette), [indicators, palette]);
  const listing = useListing(view.data?.symbol ?? null, cls, served(bars.data?.source));
  // A tick rewrites the last row in place: its decimals join the loaded rows' (`precision` is their maximum).
  const loadedDigits = useMemo(() => precision(base, spec), [base, spec]);
  const lastRow = base.at(-1);
  const digits = lastRow ? Math.max(loadedDigits, precision([lastRow], spec)) : loadedDigits;
  /** What the scale and legend print: Settings' Precision, else the instrument's. Orders keep `digits`. */
  const shownDigits = look.precision ?? digits;
  const fmt = (price: number) => fmtPrice(price, spec, shownDigits);
  const stored = view.data?.panes ?? EMPTY_PANES;
  /** The stack a separator's drag in hand makes, drawn until its release posts it. */
  const [dragStack, setDragStack] = useState<StackPane[] | null>(null);
  const resolved = useMemo(() => resolve(stored, indicators), [stored, indicators]);
  const plotId = useId();
  const stack = dragStack ?? resolved;
  const strips = useMemo(() => stripsOf(stack, indicators), [stack, indicators]);
  const mainAt = stack.findIndex((one) => one.main);
  /** Each strip's pane in the stack, and whether it is on its own log scale. */
  const stripPanes = useMemo(() => stack.filter((one) => !one.main), [stack]);
  const stripLogs = useMemo(() => stripPanes.map((one) => one.log === true), [stripPanes]);
  const stripLogKey = stripLogs.join();
  const bindings = useNode<Bound[]>(`${chart}/indicators`).data;
  /** Whether `plot` is drawn in strip `k`: its indicator bound to this chart, that output in that strip. */
  const inStrip = (plot: Plot, k: number) =>
    offersOf(bindings ?? []).some((offer) => sameStudy(plot, offer) && indicators.some((one, n) => one.id === offer.id && one.name === plot.plot && strips[n] === k));

  // The kernel's figures (drawings/values, profile) are off its bars, which move on every tick: they are reread on a
  // history load and a bar's close, at most once a second, never on a tick of the forming bar.
  const figuresAt = useRef(0);
  const figuresDue = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refigure = useRef(() => {});
  refigure.current = () => {
    if (figuresDue.current) return;
    const run = () => {
      figuresDue.current = null;
      figuresAt.current = Date.now();
      // A read in flight lands, then rereads, never cancelled (`state/store.ts` `reread`).
      void rereadWhere(figureReads(chart));
    };
    const wait = figuresAt.current + 1000 - Date.now();
    if (wait <= 0) run();
    else figuresDue.current = setTimeout(run, wait);
  };
  useEffect(() => () => void (figuresDue.current && clearTimeout(figuresDue.current)), []);
  const loaded = useRef(base);
  useEffect(() => {
    if (loaded.current !== base && base.length > 0) refigure.current();
    loaded.current = base;
  }, [base]);
  // A regression's, a VWAP's and a volume profile's figures are the kernel's, off its bars.
  const computedRead = useNode<DrawingsRead>(entries.some((one) => one.kind === "drawing") ? `${chart}/drawings/values` : null).data;
  const computedValues = useMemo(() => numberedDrawings(computedRead), [computedRead]);
  // A new bar (appended or gone in) re-places the drawings whose times it now holds.
  const every = useMemo(
    () => drawnObjects(rowsNow, entries, bodies, palette, indexAt, valuesById(computedValues)),
    [rowsNow, entries, bodies, palette, indexAt, computedValues],
  );
  // A note or callout kept off this interval (its Visibility tab) is not drawn.
  const drawn = useMemo(
    () => (strip.hide.drawings ? { objects: [], unknown: 0 } : { ...every, objects: every.objects.filter((o) => visibleOn(o.text?.visibility, view.data?.timeframe)) }),
    [every, strip.hide.drawings, view.data?.timeframe],
  );
  // The drag preview is the DOM's and the renderer's own (`setHLine`), never
  // the marks': a drag must not rebuild the scene.
  const shown = useMemo(() => {
    const kept = owned.hidden.size ? drawn.objects.filter((o) => !owned.hidden.has(o.id)) : drawn.objects;
    return preview ? kept.map((o) => (o.kind === "horizontal" && o.id === preview.id ? { ...o, price: preview.price } : o)) : kept;
  }, [drawn, preview, owned.hidden]);
  /** A drawing neither moves nor reshapes: the strip's Lock, or its own. */
  const stuck = (id: string) => strip.lock || owned.locked.has(id);
  // A drawing an import ref asked for: this pane selects it when it holds it, and the ask is spent.
  const wanted = useWanted();
  useEffect(() => {
    if (wanted === null || !every.objects.some((object) => object.id === wanted)) return;
    setSelection([wanted]);
    wantSelected(null);
  }, [wanted, every]);
  const chosen = selection.filter((id) => shown.some((object) => object.id === id));
  const selected = chosen.at(-1) ?? null;
  const picked = selected ? shown.find((object) => object.id === selected) : undefined;
  const hlines: HLine[] = shown.flatMap((o) => (o.kind === "horizontal" ? [{ id: o.id, price: o.price }] : []));

  const account = useBookAccount();

  // ── the renderer, one GPU device per pane ────────────────────────────────
  const screen = useScreen();

  // A lost GPU device or context: `useLoss` remounts a fresh canvas and renderer, or, on a second loss soon after, says so.
  const [generation, setGeneration] = useState(0);
  const loss = useLoss(() => {
    // The plot keeps the focus across the remount; its keyed crosshair goes, unsaid.
    if (aimed.current?.keyed) aim(null);
    setGeneration((g) => g + 1);
  });
  /** The palette a new renderer is made with, read through a ref so a switch recolours it instead of remaking it. */
  const paletteNow = useRef(palette);
  paletteNow.current = palette;
  const madeWith = useRef<Palette | null>(null);

  // A window dragged onto a screen of the other gamut or range gets a renderer in that screen's space and format.
  useEffect(() => {
    const box = overlay.current;
    if (!drawnOn || !box) return;
    let alive = true;
    let made: Renderer | null = null;
    const palette = paletteNow.current;
    madeWith.current = palette;
    const onLost = () => alive && loss.lost();
    loss.clear();
    // three arrives with the first chart that draws, not with the page.
    void import("./render")
      .then(({ createRenderer }) => createRenderer(drawnOn, { forceWebGL: wantsWebGL(), palette, p3: screen.p3, hdr: screen.hdr, onLost }))
      .then((renderer) => {
        if (!alive) return renderer.dispose();
        made = renderer;
        setEngine(renderer);
        setBackend(renderer.backend());
        setOutput(renderer.output());
      })
      .catch((e: unknown) => setProblem(String(e)));
    return () => {
      alive = false;
      made?.dispose();
      setEngine(null);
    };
  }, [drawnOn, screen.p3, screen.hdr]);

  useEffect(() => {
    if (!engine || palette === madeWith.current) return;
    madeWith.current = palette;
    engine.setPalette(palette);
  }, [engine, palette]);

  useEffect(() => {
    const box = overlay.current;
    if (!box) return;
    setSize({ w: box.clientWidth, h: box.clientHeight });
    const observer = new ResizeObserver(() => {
      setSize({ w: box.clientWidth, h: box.clientHeight });
    });
    observer.observe(box);
    return () => observer.disconnect();
  }, []);

  // ── the axes, which are also the page's own pan and zoom ─────────────────
  const across = columns(side, size.w, priceW);
  const plot = {
    w: across.plot.w,
    h: Math.max(1, size.h - PAD.top - PAD.bottom),
  };
  /** Where the plot sits in the pane: past the price axis when it is on the left. */
  const inset = { ...PAD, left: across.plot.x };
  const paneBands = useMemo(() => layoutPanes(stack, plot.h), [stack, plot.h]);
  const layout = useMemo(() => ({ price: paneBands[mainAt]!, strips: paneBands.filter((_, k) => k !== mainAt) }), [paneBands, mainAt]);
  /** Whether a plot y is in the price's pane. */
  const inPrice = (py: number) => layout.price.h > 0 && py >= layout.price.top && py <= layout.price.top + layout.price.h;
  /** The price pane's rect as a clip on a layer over the whole plot: a drawing paints in its pane alone. */
  const priceClip = `inset(${layout.price.top}px 0 ${Math.max(plot.h - layout.price.top - layout.price.h, 0)}px 0)`;
  /** The pane a plot y is in, else null (a separator, or a pane 0 tall). */
  const paneAt = (py: number) => {
    const k = paneBands.findIndex((band) => band.h > 0 && py >= band.top && py < band.top + band.h);
    return k < 0 ? null : k;
  };
  /** The stack posted whole, as the kernel keeps it; drawn at once. */
  const postPanes = (next: StackPane[]) => void send(setView(chart, { panes: next }));

  // New bars of the same series carry the view by time (`TimeScale.size`, `carryOf`): a drag held across the history's
  // older piece, which the re-frame below leaves alone, keeps its window and its start instead of landing among the
  // oldest bars. Another symbol or interval carries nothing (the re-frame frames it); bricks share times, so keep the index.
  const sized = useRef(rows);
  const sizedIdentity = useRef(identity);
  const [was, same] = [sized.current, sizedIdentity.current === identity];
  sized.current = rows;
  sizedIdentity.current = identity;
  // Bars held from before are here ahead of the pane's measure: framed on it, they would keep its 1 px plot's bar width.
  if (size !== UNMEASURED) time.size(plot.w, rows.length, bricked ? undefined : carryOf(was, rows, same));
  const x = useMemo(() => Object.assign((i: number) => time.x(i), { invert: (px: number) => time.index(px) }), [time]);
  /** Frames that moved the camera, which the marks placed in React re-render on; those and the frames after a tick rewrote the
   *  last bar, which what shows that bar's price (the axis' tags, the high, low and extended lines) re-renders on; every
   *  frame, which the legend and the axis + repaint on. */
  const [camera] = useState(signal);
  const [retouched] = useState(signal);
  const [cursor] = useState(signal);

  // ── the compared symbols: each a line off `get/bars` over the loaded bars ──
  const own = view.data?.symbol ?? null;
  const comparing = useMemo(() => (bricked ? EMPTY_SYMBOLS : compared.filter((one) => one !== own)), [bricked, compared, own]);
  // `to` is the last bar's end: the kernel folds a bar from the minutes before `to`.
  const readTo = barSpan(base, base.length - 1, view.data?.timeframe ?? null)?.[1];
  const reads = useBarsEach(
    view.data?.timeframe && readTo !== undefined
      ? comparing.map((one) => ({ item: one, timeframe: view.data!.timeframe!, from: base[0]!.t, to: readTo }))
      : [],
  );
  const mode: Mode = comparing.length > 0 && scalePick !== "indexed" ? "percent" : scalePick;
  const zeroAt = zeroOf(rows, time.index(0));
  const zero = rows[zeroAt]?.c ?? 0;
  // ── a spread's legs: each its own closes in dollars, on the price scale ──
  const legs = spread && view.data?.legs && !bricked ? spread.legs : NO_LEGS;
  const legReads = useBarsEach(
    view.data?.timeframe && readTo !== undefined
      ? legs.map((leg) => ({ item: itemOf("option", leg.contract), timeframe: view.data!.timeframe!, from: base[0]!.t, to: readTo }))
      : [],
  );
  const { lines, legLines } = useMemo(() => {
    const series = palette.series;
    const used = indicators.map((indicator, n) => indicator.color ?? series[n % series.length]);
    const free = series.filter((colour) => !used.includes(colour));
    const pool = free.length > 0 ? free : series;
    const times = base.map((row) => row.t);
    const closesOf = (answer: { data: BarRow[] | undefined; error: Error | null } | undefined) => {
      const { data, error } = answer ?? { data: undefined, error: null };
      const refused = error ? (error instanceof Refused ? refusalLine(error.status, error.body) : error.message) : null;
      return { refused, closes: data && !refused ? aligned(times, data) : null };
    };
    const lines = comparing.map((one, k) => {
      const { refused, closes } = closesOf(reads[k]);
      return { item: one, symbol: textOf(one), color: pool[k % pool.length]!, refused, closes, values: closes ? rebased(closes, zeroAt, zero) : null };
    });
    // The net's line is the first series colour, so a leg never takes it.
    const legPool = pool.length > 1 ? pool.filter((colour) => colour !== series[0]) : pool;
    const legLines = legs.map((leg, k) => {
      const { refused, closes } = closesOf(legReads[k]);
      return { id: `leg:${leg.contract}`, words: legWords(leg), color: legPool[(comparing.length + k) % legPool.length]!, refused, closes, values: closes };
    });
    return { lines, legLines };
  }, [comparing, legs, base, indicators, zeroAt, zero, reads, legReads, palette]);
  /** The lines drawn over the bars: the compared, and the legs the eye leaves shown. */
  const drawnLines = useMemo(() => [...lines.filter((line) => !hidden.has(compareKey(line.item))), ...legLines.filter((leg) => !hidden.has(leg.id))], [lines, legLines, hidden]);

  /** The drawn heatmaps' row height in price (`useLayers`' `onRasterStep`): a change renders, so the fit takes it. */
  const [rasterStep, setRasterStep] = useState<number | null>(null);
  /** Whether a layer draws in the price area (`useLayers`' `onOverPrice`): the volume columns shrink under it. */
  const [layerOver, setLayerOver] = useState(false);
  // The foot layers' bands (`footBands`), whose total the price's fit keeps clear of the bars (`fitted`); known once the layers are.
  const [foot, setFoot] = useState<FootBands>(NO_FOOT);
  /** The strip the volume band draws in, -1 the price's: a foot layer draws there too (`render.ts` `footCamera`). */
  const volStrip = useMemo(() => bandOf(toSeries(indicators, hidden, strips))?.strip ?? -1, [indicators, hidden, strips]);
  /** The px from the price area's top to 8 px under the legend drawn over it: the fit keeps its high below. */
  const [legendReserve, setLegendReserve] = useState(0);
  /** The price fit over the window the time scale shows, read from these refs: a camera frame moves only the camera. */
  const fitOn = useRef({ rows, haRows, drawnLines, indicators, looks, strips, layout, mode, flip, ratio, plotW: plot.w, priceOnly: look.scale_price_only, stripPanes, stripHolds, hidden, rasterStep, legendReserve, foot, volStrip });
  fitOn.current = { rows, haRows, drawnLines, indicators, looks, strips, layout, mode, flip, ratio, plotW: plot.w, priceOnly: look.scale_price_only, stripPanes, stripHolds, hidden, rasterStep, legendReserve, foot, volStrip };
  useEffect(() => {
    const [box, legend] = [overlay.current, overlay.current?.querySelector(".pane-hud > .legend")];
    if (!box || !legend) return;
    // The legend moves with the price area's top, so its reserve changes only with its own size.
    const measure = () => {
      setLegendReserve(legend.getBoundingClientRect().bottom - box.getBoundingClientRect().top - PAD.top - fitOn.current.layout.price.top + 8);
      placeLegend.current();
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(legend);
    return () => observer.disconnect();
  }, []);
  // The legend moves without resizing when the price area's top does: placed again after each render too.
  const placeLegend = useRef(() => {});
  placeLegend.current = () => {
    const [legend, labels] = [overlay.current?.querySelector(".pane-hud > .legend")?.getBoundingClientRect(), layerLabelsEl.current?.getBoundingClientRect()];
    const next = legend?.width && labels ? { left: legend.left - labels.left, right: legend.right - labels.left, top: legend.top - labels.top, bottom: legend.bottom - labels.top } : null;
    setLegendBox((was) => (JSON.stringify(was) === JSON.stringify(next) ? was : next));
  };
  useLayoutEffect(() => placeLegend.current());
  const fit = useCallback((): Camera => {
    const { rows, haRows, drawnLines, indicators, looks, strips, layout, mode, flip, ratio, plotW, priceOnly, stripPanes, stripHolds, hidden, rasterStep, legendReserve, foot, volStrip } = fitOn.current;
    const [i0, i1] = time.window();
    const value = (v: number | null | undefined) => (typeof v === "number" ? v : null);
    // The fit holds the candles drawn (Heikin Ashi's beside the time bars, whose live tick they trail) and every drawn
    // line's shown points, but under Scale price chart only.
    const lines = priceOnly ? [] : drawnLines.flatMap((line) => (line.values ? [line.values] : []));
    let span = shownSpan(haRows ? [rows, haRows] : [rows], lines, i0, i1);
    // The price pane's indicators too, as it does off Scale price chart only: a settings draft moves them, so
    // the axis follows the line before Ok. The volume band has its own scale at the pane's foot.
    const volumeBands = bandIds(indicators);
    for (const [n, indicator] of span && !priceOnly ? indicators.entries() : []) {
      if (volumeBands.has(indicator.id) || strips[n] !== -1 || hidden.has(indicator.id) || indicator.meta?.show.interval === false || !priceLike(indicator.style)) continue;
      const more = minMax(indicator.v, i0, i1, value);
      if (more) span = [Math.min(span![0], more[0]), Math.max(span![1], more[1])];
    }
    // A heatmap's rows past the bars, where the book rests.
    if (span && !priceOnly) span = widened(span, rasterStep);
    const [lo, hi] = span ?? [0, 1];
    const shown = manual.current;
    // A legend reaching past half the price area keeps the 10%, so it never squeezes the plot.
    const share = legendReserve / layout.price.h;
    const top = share > MARGIN_TOP && share <= 0.5 ? share : MARGIN_TOP;
    let [p0, p1] = shown ? [toSpace(mode, shown[0]), toSpace(mode, shown[1])] : fitted(mode, lo, hi, flip, { top, foot: volStrip < 0 ? foot.total : 0 });
    // Locked to the bars, the price spans what the ratio gives the bars shown, about the held centre.
    if (ratio !== null) [p0, p1] = lockedWindow(ratio, (p0 + p1) / 2, i0, i1, plotW, layout.price.h);
    // Each strip fits its own series and their levels over the same bars, unless its A is off (`stripFitted`). On its
    // own log scale it fits ln of the values over 0. A bars panel's strip fits its snapshot instead.
    const panels = panelsOf(indicators, strips, hidden);
    const fit = layout.strips.map((band, k) => {
      const log = stripPanes[k]?.log === true;
      const space = (v: number) => toSpace(log ? "log" : "linear", v);
      const held = stripPanes[k] && stripHolds[stripPanes[k]!.indicators.join()];
      if (held) return { ...band, p0: space(held[0]), p1: space(held[1]) };
      const panel = panels.find((one) => one.k === k);
      if (panel) {
        const [p0, p1] = panelFit(panel.bars, band.h);
        return { ...band, p0, p1 };
      }
      const positive = (v: number | null | undefined) => (typeof v === "number" && v > 0 ? v : null);
      let [lo, hi] = [Infinity, -Infinity];
      let columns = false;
      const levels: number[] = [];
      indicators.forEach((indicator, n) => {
        const one = strips[n] === k && priceLike(indicator.style) ? minMax(indicator.v, i0, i1, log ? positive : value) : null;
        if (one) [lo, hi] = [Math.min(lo, one[0]), Math.max(hi, one[1])];
        if (one && indicator.kind === "histogram") columns = true;
        if (one && looks[n]?.output === 0) levels.push(...(looks[n]!.study?.levels ?? []).map((level) => level.value));
      });
      if (lo > hi) [lo, hi] = log ? [1, 10] : [0, 1];
      const [p0, p1] = stripFitted(lo, hi, levels, log, columns);
      return { ...band, p0, p1 };
    });
    const visible = { i0, i1, p0, p1, priceTop: layout.price.top, priceH: layout.price.h, strips: fit };
    return {
      visible,
      y: priceScale(mode, [p0, p1], layout.price.h, layout.price.top, flip),
      stripYs: fit.map((s, k) => priceScale(stripPanes[k]?.log ? "log" : "linear", [s.p0, s.p1], s.h, s.top)),
    };
  }, [time]);
  const cam = useRef<Camera>(null as unknown as Camera);
  cam.current = fit();
  const visible = cam.current.visible;
  const y = useMemo(() => {
    const live = ((price: number) => cam.current.y(price)) as PriceScale;
    live.invert = (px) => cam.current.y.invert(px);
    Object.defineProperty(live, "lin", { get: () => cam.current.y.lin });
    Object.defineProperty(live, "mode", { get: () => cam.current.y.mode });
    return live;
  }, []);

  // The price pane's window and client rect, for a pane of this symbol to map prices on (`@taji/kit/chart/prices`).
  const plotBox = useRef<HTMLDivElement>(null);
  const publishWindow = useEffectEvent(() => {
    const { top, h } = layout.price;
    const box = plotBox.current?.getBoundingClientRect();
    if (!own || !box || h <= 0) return;
    publishPrices(own, { p0: y.invert(top + h), p1: y.invert(top), top: box.top + top, bottom: box.top + top + h });
  });
  useLayoutEffect(() => publishWindow());
  useEffect(() => camera.subscribe(() => publishWindow()), [camera]);
  useEffect(() => {
    if (!own) return;
    return () => publishPrices(own, null);
  }, [own]);

  // ── the plugin layers (`Layers.tsx`): built on the view in UTC ms and price, again only past a 2x LOD bucket ──
  const barTimes = useMemo(() => rowsNow.map((row) => row.t), [rowsNow]);
  const leased = useMemo(() => leasedOf(arranged, paneId, own), [arranged, paneId, own]);
  const layers = useLayers({
    chart,
    engine,
    canvas,
    lost: generation,
    indicators,
    leased,
    hidden,
    times: barTimes,
    timeframe: view.data?.timeframe ?? "",
    session: bars.data?.session ?? null,
    mode,
    flip,
    palette,
    camera,
    frame: () => {
      const { i0, i1 } = cam.current.visible;
      const { top, h } = layout.price;
      if (rows.length === 0 || h <= 0) return null;
      // A layer's time runs across its bar's slot, from half a slot before its candle (`barIndex`).
      const [x0, x1] = [barTime(rows, i0 + 0.5) * 1000, barTime(rows, i1 + 0.5) * 1000];
      const [a, b] = [y.invert(top), y.invert(top + h)];
      const [y0, y1] = [Math.min(a, b), Math.max(a, b)];
      return { view: { x0, x1, y0, y1 }, lod: { msPerPx: (x1 - x0) / plot.w, pricePerPx: (y1 - y0) / h } };
    },
    price: fmt,
    onRasterStep: setRasterStep,
    onOverPrice: setLayerOver,
    foot,
  });
  const shownLayers = layers.filter((one) => !hidden.has(one.id));
  /** ⌥⇧↑/↓: the last shown binding drawn by `taji.heatmap` that declares `upper_percentile`, that word stepped (`stepped`); at its bound, nothing. */
  const heatStep = (dir: 1 | -1) => {
    const heat = shownLayers.findLast((one) => one.decl.renderer === "taji.heatmap" && one.decl.style?.some((word) => word.name === "upper_percentile") && bindings?.some((b) => b.id === one.id));
    const k = heat ? bindings!.findIndex((one) => one.id === heat.id) : -1;
    if (!heat || k < 0) return;
    const params = bindings![k]!.definition.params ?? {};
    const next = stepped((params.style ?? {}) as Parameters<typeof stepped>[0], heat.decl.style!.find((word) => word.name === "upper_percentile"), dir);
    if (!next) return;
    const now = { ...params, style: next };
    const post = updateIndicator(chart, heat.id, { params: now });
    void actOn(post.path, post.body, [
      {
        key: `${chart}/indicators`,
        field: [String(k), "definition", "params"],
        apply: (prior) => {
          const rows = prior as Bound[] | undefined;
          const row = rows?.[k];
          return row?.id === heat.id ? rows!.with(k, { ...row, definition: { ...row.definition, params: now } }) : prior;
        },
      },
    ]);
  };
  const padTime = useEffectEvent((pad: number) => {
    if (time.pad(pad)) cameraMove(false);
  });
  const padPx = dockPad(shownLayers, plot.w);
  useLayoutEffect(() => padTime(padPx), [padPx]);
  const ownFoot = volStrip >= 0 ? visible.strips[volStrip] : undefined;
  // Over the shown foot layers that hold a band (`holdsFoot`), the pending first build's included so the price fits once; with none, one `NO_FOOT` whatever the size, so a resize uploads nothing.
  const onIntraday = barsOf(view.data?.timeframe ?? "", bars.data?.session ?? null) !== null;
  const feet = shownLayers.filter((one) => holdsFoot(one, onIntraday));
  // The candles' own volume, and its axis tag, return once no held foot layer is built.
  const footing = feet.some((one) => one.built !== null);
  const footKey = feet.map((one) => `${one.id}:${one.decl.height ?? ""}:${one.rows.length}`).join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `footKey` is the shown foot layers' ids, heights and row counts, all `footBands` reads of them
  const footNow = useMemo(() => (feet.length > 0 ? footBands(feet, layout.price.h, ownFoot?.h ?? null, volumeBand(layerOver)) : NO_FOOT), [footKey, layout.price.h, ownFoot?.h, layerOver]);
  useLayoutEffect(() => setFoot(footNow), [footNow]);
  /** The whole foot's 0..1 up in px: the volume band's own strip whole, or its share of the price's foot. */
  const footY = (v: number) => (ownFoot ? ownFoot.top + ownFoot.h * (1 - v) : layout.price.top + layout.price.h * (1 - footNow.total * v));
  const layerScales = { times: barTimes, plotW: plot.w, edges: [layout.price.top, layout.price.top + layout.price.h] as [number, number], x, y, foot: footY, inPrice, price: fmt };

  /** The renderer the last rebuild drew on and the view it drew: a frame's `setView` is only ever a change on it. */
  const viewed = useRef<{ engine: Renderer | null; key: string }>({ engine: null, key: "" });
  /** The series the last rebuild drew, so the series-only one does not draw them again. */
  const seriesDrawn = useRef<unknown[]>([]);

  // A computed drawing moved or reshaped previews the kernel's figures at the dragged anchors (`drawings/values?anchors=`),
  // read once the drag rests `ASK_MS` on them; until an answer for those very anchors lands it draws as before.
  const [previewPath, setPreviewPath] = useState<string | null>(null);
  const [askRest] = useState(() => resting(ASK_MS, setPreviewPath));
  /** The reshape's ask, read once a move leaves it `ASK_MS` unchanged: the pane renders when it is read, never per move. */
  const askAt = (r: Reshape | null) => askRest(askOf(r, chart, rows));
  const previewed = useQuery({ queryKey: ["read", previewPath], queryFn: ({ signal }) => read(previewPath!, signal) as Promise<DrawingsRead>, enabled: previewPath !== null, placeholderData: keepPreviousData });
  /** What the canvas paints: a reshaped drawing where the reshape has it, in its own style and extends, never twice. */
  const paintedNow = () => paintedIn(drawn.objects, g.reshape, chart, rows, indexAt, previewPath, previewed.data);
  const reshape = g.reshape;
  const painted = useMemo(
    () => paintedIn(drawn.objects, reshape, chart, rows, indexAt, previewPath, previewed.data),
    [drawn, reshape, chart, rows, indexAt, previewPath, previewed.data],
  );
  // Before the rebuild: a new renderer's first marks are written in the look, not written again in it.
  useEffect(() => {
    engine?.setLook({
      bodyUp: look.body_up,
      bodyDown: look.body_down,
      borderUp: look.border_up,
      borderDown: look.border_down,
      wickUp: look.wick_up,
      wickDown: look.wick_down,
      body: look.body,
      border: look.border,
      wick: look.wick,
      prevClose: look.prev_close_colors,
      lastLine: look.last_line,
      ground: look.background,
      barUp: look.bar_up,
      barDown: look.bar_down,
      hlcBars: look.hlc_bars,
      line: look.line_color,
      area: look.area_line,
      hlcHigh: look.hlc_high,
      hlcLow: look.hlc_low,
      hlcClose: look.hlc_close,
      baselineTop: look.baseline_top,
      baselineBottom: look.baseline_bottom,
      baselineLevel: look.baseline_level,
      columnUp: look.column_up,
      columnDown: look.column_down,
      columnPrevClose: look.column_prev_close,
      highLow: look.high_low_color,
      brickUp: look.brick_up,
      brickDown: look.brick_down,
    });
  }, [engine, ...STYLE_LOOK.map((key) => look[key])]);

  // The full rebuild, and the only one: a tick or an indicator change never lands here.
  useEffect(() => {
    if (!engine) return;
    seriesDrawn.current = [indicators, hidden, mode, flip, strips, looks, stripLogKey];
    let marks = toMarks({ rows, indicators }, painted, hidden, strips, looks);
    marks.series = loggedStrips(marks.series, stripLogs);
    if (haRows) marks = { ...marks, candles: haRows };
    haCount.current = marks.candles.length;
    haDrawn.current = haEpoch;
    objectsDrawn.current = painted;
    // On bricks the last line stays at the vendor's close.
    marks.style = style;
    marks.strokes = strokes;
    if (bricked) marks.last = tail.current.at(-1)?.c ?? null;
    engine.setMarks(spaced(marks, mode, flip));
    engine.setView(drawnView(cam.current.visible, flip));
    viewed.current = { engine, key: JSON.stringify(cam.current.visible) };
    const el = canvas.current;
    if (el) el.dataset.rebuilds = String(Number(el.dataset.rebuilds ?? 0) + 1);
    // The view is not a dependency: it moves on every pan, and a camera frame applies it with `setView` alone, without this rebuild.
  }, [engine, rows, haRows, mode, flip, style, stripLogKey]);

  // A drawing added, moved, picked up or let go by a reshape, or its kernel figures reread: the objects alone, never the candles.
  const objectsDrawn = useRef<unknown>(null);
  useEffect(() => {
    if (!engine || objectsDrawn.current === painted) return;
    objectsDrawn.current = painted;
    engine.setObjects(objectsIn(painted, style, mode, flip));
  }, [engine, painted, style, mode, flip]);

  // The kernel's in-place Heikin Ashi frames (a tick of the forming bar, a late close's re-fold): each changed bar the
  // renderer holds is written where it is; a new bar's instance is the time bar's append (`onBar`).
  useEffect(() => {
    if (!engine || style !== "heikin" || !styledBars || styledBars.epoch !== haDrawn.current) return;
    const { mode, flip } = scaled.current;
    const rows = styledBars.rows;
    const vendor = tail.current.at(-1)?.c ?? 0;
    for (let k = styledBars.from; k < rows.length; k++) {
      const i = tail.current.findLastIndex((one) => one.t === rows[k]!.t);
      if (i < 0 || i >= haCount.current) continue;
      const one = haBar.current(rows[k]!.t, i)!;
      if (i === haCount.current - 1) engine.setLast(spacedCandle(one, mode, flip), false, (flip ? -1 : 1) * toSpace(mode, vendor));
      else engine.setAt(spacedCandle(one, mode, flip));
    }
  }, [engine, styledBars]);

  // An indicator added, removed, hidden or moved to another pane: its lines (and the volume band) without the candles.
  useEffect(() => {
    const now = [indicators, hidden, mode, flip, strips, looks, stripLogKey];
    if (!engine || now.every((one, k) => one === seriesDrawn.current[k])) return;
    seriesDrawn.current = now;
    engine.setSeries(loggedStrips(spacedSeries(toSeries(indicators, hidden, strips, looks), mode, flip), stripLogs));
  }, [engine, indicators, hidden, mode, flip, strips, looks, stripLogKey]);

  useEffect(() => {
    engine?.setSeriesHidden(seriesHidden);
  }, [engine, seriesHidden]);

  // Under a page the renderer queues no frame; back on screen it draws what changed before the page paints.
  const onScreen = usePaneShown();
  useLayoutEffect(() => {
    engine?.setHidden(!onScreen);
  }, [engine, onScreen]);

  useEffect(() => {
    engine?.setCompare(drawnLines.flatMap((line) => (line.values ? [{ values: spacedValues(line.values, mode, flip), color: line.color }] : [])));
  }, [engine, drawnLines, mode, flip]);

  // The canvas's box as Chromium snaps it to device px, which the drawing buffer matches one to one (`draw.ts` `backing`).
  // Safari, where the page also opens, measures no device box and throws on the option: there the rounded size stands.
  // Only the renderer reads it, so a new box resizes the renderer and renders no pane.
  const device = useRef<[number, number] | null>(null);
  const resizeDevice = useEffectEvent(() => engine?.resize(plot.w, plot.h, screen.dpr, device.current));
  useEffect(() => {
    const el = drawnOn;
    if (!el || !("devicePixelContentBoxSize" in ResizeObserverEntry.prototype)) return;
    const observer = new ResizeObserver(([entry]) => {
      const [box] = entry!.devicePixelContentBoxSize;
      const was = device.current;
      if (was?.[0] === box!.inlineSize && was[1] === box!.blockSize) return;
      device.current = [box!.inlineSize, box!.blockSize];
      resizeDevice();
    });
    observer.observe(el, { box: "device-pixel-content-box" });
    return () => observer.disconnect();
  }, [drawnOn]);

  // A passive effect, after the rebuild's: its same-task redraw (`render.ts` `resize`) draws the marks, series and
  // compared lines this render set. A layout effect would draw before they are set, and an empty line's shader fails
  // to compile (agent-desk-switch).
  useEffect(() => {
    engine?.resize(plot.w, plot.h, screen.dpr, device.current);
  }, [engine, plot.w, plot.h, screen.dpr]);

  // ── the range the kernel holds, committed once a gesture settles ─────────
  /** The space the live wire writes candles in, read without re-subscribing. */
  const scaled = useRef({ mode, flip });
  scaled.current = { mode, flip };
  const extent = useRef<Extent | null>(null);
  extent.current = bars.data?.extent ?? null;
  /** The sources hold no bars before the first: a pan past it asks for none. */
  const atStart = useRef(false);
  atStart.current = bars.data?.older === "none";
  const settle = useRef<ReturnType<typeof setTimeout> | null>(null);
  const shows = useRef(identity);
  shows.current = identity;
  // A dragged price window is this symbol's: another fits its own bars. The mode stays.
  const rescaledFor = useRef<string | null>(null);
  useEffect(() => {
    if (rescaledFor.current === identity) return;
    rescaledFor.current = identity;
    rescale(null);
    axisHold.moved();
  }, [identity]);
  /**
   * The window the user's own gesture or the kernel's range settled on, in
   * time: a reread re-frames to its end at the bar's width it had rather than to
   * the default, and the kernel's echo of it is never followed back. A new
   * symbol or timeframe drops it. `range` is the kernel's range while the loaded bars start after it: the bars still to
   * land are framed on it, as the window drawn meanwhile is cut at the ones there are.
   */
  const pinned = useRef<{ identity: string; t0: number; t1: number; range?: { start_utc: number; end_utc: number } } | null>(null);
  /** The windows this page posted and the kernel has not answered (`echoOf`): its answer inside one is the page's own frame. */
  const asked = useRef<RangeAsk[]>([]);
  /** Whether the user's last move was a pan, which the committed range says ([`rangePost`]). */
  const lastPan = useRef(false);
  // The kernel sizes this pane's loads by its plot (`set_width`): told once measured, again once a resize settles.
  const plotW = Math.round(plot.w);
  useEffect(() => {
    if (plotW <= 1) return;
    const told = setTimeout(() => void verb(`${chart}/set_width`, { width: plotW, spacing: DEFAULT_SPACING }), SETTLE);
    return () => clearTimeout(told);
  }, [chart, plotW]);
  /** The newest bar the frame has scrolled for, by time: a reread scrolls only for the bars after it. */
  const newest = useRef(0);
  /** Unmounted: a pan's edge post (`paced`) still owed then would commit a gone pane's range. */
  const gone = useRef(false);

  const commit = useCallback(async () => {
    const loaded = drawnRows.current;
    // A switch in flight commits on the new rows, once framed on them.
    if (gone.current || loaded.length < 2 || switched.current) return;
    const { i0, i1 } = cam.current.visible;
    pinned.current = { identity: shows.current, t0: timeAt(loaded, i0), t1: timeAt(loaded, i1) };
    const older = i0 < 0 && extent.current !== null && !atStart.current;
    const post = rangePost(loaded, i0, i1, { older, pan: lastPan.current });
    if (!post) return;
    asked.current = asking(asked.current, { start: post.from, end: post.to }, shows.current, Date.now());
    const answer = await verb(`${chart}/set_visible_range`, { pane_id: paneId, ...post });
    setRangeStatus(answer.status);
    if (older && post.pan && answer.status === 202) setLoading({ from: post.from, at: Date.now() });
  }, [chart, paneId]);

  // ── one frame per animation frame: the crosshair always repaints, the camera's work only when it moved ──
  const cameraMoved = useRef(false);
  /** A tick rewrote the last row: the next frame refits, repaints what shows it and tells the watchers of this chart's rows (`refocus`). */
  const ticked = useRef(false);
  const refocus = useRef<(() => void) | null>(null);
  const raf = useRef(0);
  /** The latest render's frame painter: it reads the camera and the crosshair off refs. */
  const painter = useRef<(moved: boolean) => void>(() => {});
  const touch = useCallback((moved: boolean) => {
    cameraMoved.current ||= moved;
    if (raf.current) return;
    raf.current = requestAnimationFrame(() => {
      raf.current = 0;
      const moved = cameraMoved.current;
      cameraMoved.current = false;
      painter.current(moved);
    });
  }, []);
  // The price axis measured its labels in a fallback while the font loaded (`textWidth`): a loaded font measures them again.
  useEffect(() => {
    const again = () => touch(true);
    document.fonts.addEventListener("loadingdone", again);
    return () => document.fonts.removeEventListener("loadingdone", again);
  }, [touch]);
  // Zeroed too: a cancelled frame left set would hold off every later one.
  useEffect(() => {
    // StrictMode mounts twice on the same refs.
    gone.current = false;
    return () => {
      gone.current = true;
      cancelAnimationFrame(raf.current);
      raf.current = 0;
      // A settle owed past unmount would commit a gone pane's range.
      if (settle.current) clearTimeout(settle.current);
      if (priceWheel.current) clearTimeout(priceWheel.current);
      if (glide.current) cancelAnimationFrame(glide.current.raf);
      glide.current = null;
    };
  }, []);

  /** A settle's commit waits for the axis to measure the still camera (`paintCamera`): a narrower axis re-frames the plot first. */
  const owed = useRef(false);
  /** The range committed once the camera has been still `SETTLE`. */
  const settleCommit = () => {
    // The window is the user's from here, no longer the kernel's range.
    if (pinned.current) pinned.current = { ...pinned.current, range: undefined };
    if (settle.current) clearTimeout(settle.current);
    owed.current = false;
    settle.current = setTimeout(() => {
      settle.current = null;
      autoRefused.current.clear();
      owed.current = true;
      // The price axis held its width while the camera moved; settled, it measures again and may narrow.
      axisHold.moved();
      touch(true);
    }, SETTLE);
  };
  /** A drag on the price axis, and the wheel over it until it has been still `SETTLE`: the axis holds its width as a pan's does. */
  const priceDrag = useRef(false);
  const priceWheel = useRef<ReturnType<typeof setTimeout> | null>(null);
  const holdPrice = () => {
    if (priceWheel.current) clearTimeout(priceWheel.current);
    priceWheel.current = setTimeout(() => {
      priceWheel.current = null;
      axisHold.moved();
      touch(true);
    }, SETTLE);
  };
  /** A pan that never pauses tells the kernel what it shows on the way: the kernel reads on near the oldest bar. */
  const edgePace = useRef(paced(EDGE_MS));
  const panning = () => {
    lastPan.current = true;
    if (extent.current !== null && !atStart.current) edgePace.current(() => void commit());
  };
  /** The glide after a pan let go with speed (`kinetic.ts`), while it runs: its frame and the px it has moved the bars. */
  const glide = useRef<{ raf: number; moved: number } | null>(null);
  /**
   * The glide stopped where it is: a press, the wheel, a key, or the window framed from elsewhere. `settled` holds the
   * window it stopped on, so a reread framing again keeps it, and commits it once still.
   */
  const stopGlide = (settled: boolean) => {
    const on = glide.current;
    if (!on) return;
    cancelAnimationFrame(on.raf);
    glide.current = null;
    if (!settled) return;
    const loaded = drawnRows.current;
    const [i0, i1] = time.window();
    if (loaded.length > 1) pinned.current = { identity: shows.current, t0: timeAt(loaded, i0), t1: timeAt(loaded, i1) };
    settleCommit();
  };
  /** The kinetic scroll: the bars glide on from a release at `speed` px a ms and slow to a stop, which then settles. */
  const startGlide = (speed: number) => {
    // The settle waits for the glide's end: what it measures and commits is where the glide stopped.
    if (settle.current) clearTimeout(settle.current);
    settle.current = null;
    const at = glider(speed);
    const t0 = performance.now();
    const step = () => {
      const on = glide.current;
      if (!on) return;
      const { moved, done } = at(performance.now() - t0);
      const [was] = time.window();
      time.scroll(moved - on.moved);
      on.moved = moved;
      touch(true);
      tellSpan(false);
      panning();
      // Against the pan's limits the window stops before the curve does.
      if (done || time.window()[0] === was) {
        glide.current = null;
        return settleCommit();
      }
      on.raf = requestAnimationFrame(step);
    };
    glide.current = { raf: requestAnimationFrame(step), moved: 0 };
  };
  /** The window told to the layout's other charts: a zoom (or preset) for Date range, any move for Time. */
  const tellSpan = (zoom: boolean) => {
    const loaded = drawnRows.current;
    if (loaded.length < 2) return;
    const [i0, i1] = time.window();
    const last = loaded.length - 1;
    const past = i1 > last ? i1 - last : null;
    publishSpan({ from: paneId, t0: timeAt(loaded, i0), t1: past === null ? timeAt(loaded, i1) : loaded[last]!.t, past, zoom });
  };
  const arrowPace = useRef(paced(ARROW_MS));
  /** Whether the user's last zoom went coarser (the bar narrowed), and the bar's width it left: the warm rungs lie that way. */
  const [coarser, setCoarser] = useState(true);
  const zoomedAt = useRef(0);
  /** The camera moved: a camera frame; a move the user made commits its range once it has been still `SETTLE`, and the layout's other charts follow it. */
  const cameraMove = (user: boolean, zoom = false) => {
    // The user's own move takes over from a glide, and settles itself.
    if (user) stopGlide(false);
    touch(true);
    if (!user) return;
    if (zoom && time.spacing !== zoomedAt.current) {
      if (zoomedAt.current > 0) setCoarser(time.spacing < zoomedAt.current);
      zoomedAt.current = time.spacing;
    }
    if (zoom) lastPan.current = false;
    settleCommit();
    if (!zoom) panning();
    tellSpan(zoom);
  };
  useEffect(
    () =>
      subscribeSpan((span) => {
        const rows = drawnRows.current;
        if (span.from === paneId || rows.length < 2 || !together(beside.current, span.from, paneId)) return;
        const next = follow(rows, time.window(), span, spanSync.current, (t) => indexOf(rows, t));
        if (!next) return;
        stopGlide(false);
        time.frame(...next);
        touch(true);
        settleCommit();
      }),
    [time, paneId],
  );

  /** The price window dragged or wheeled to, or null to fit the bars again: a camera frame, a render only when `auto` flips. */
  const rescale = (prices: [number, number] | null) => {
    manual.current = prices;
    setAuto(prices === null);
    touch(true);
  };

  /** Auto's toggle: fit the bars again, or hold the prices now shown. */
  const toggleAuto = () => {
    // Auto fits the bars, which a locked ratio does not: it unlocks, as it does.
    if (ratio !== null) {
      pickView({ ratio: null });
      return rescale(null);
    }
    rescale(manual.current ? null : [fromSpace(mode, cam.current.visible.p0), fromSpace(mode, cam.current.visible.p1)]);
  };
  /** The ratio the axis menu shows beside its lock: the price a bar's spacing spans, to 4 places. */
  const shownRatio = () => {
    const { i0, i1, p0, p1 } = cam.current.visible;
    return (ratio ?? ratioOf(i0, i1, p0, p1, plot.w, layout.price.h)).toFixed(4);
  };
  /** Lock price to bar ratio: the ratio the view shows, its prices held; or unlock. */
  const toggleRatio = () => {
    if (ratio !== null) return pickView({ ratio: null });
    const { i0, i1, p0, p1 } = cam.current.visible;
    rescale([fromSpace(mode, p0), fromSpace(mode, p1)]);
    pickView({ ratio: ratioOf(i0, i1, p0, p1, plot.w, layout.price.h) });
  };

  /** The rungs refused this gesture: skipped until the camera settles. */
  const autoRefused = useRef(new Set<string>());
  /** The drag in hand taken again where the pointer is, when a switch frames other rows under it. */
  const regrip = useRef<(() => void) | null>(null);
  /**
   * After a zoom step about plot x `at`, the point the step kept (the plot's centre for the box zoom, which keeps none),
   * and the bar's width it made (a wheel burst's goes on past the scale's clamp, `burst`): a switch in flight takes the
   * step's anchor; else, with the auto timeframe on, a bar's width past the band moves the pane to the ladder's rung it
   * fits (`autoStep`), the anchor kept across it. Read through a ref, so a drag's handler made before a switch acts on
   * the rows after it.
   */
  const autoZoom = useRef<(at?: number, spacing?: number) => void>(() => {});
  autoZoom.current = (at = plot.w / 2, spacing = time.spacing) => {
    const loaded = drawnRows.current;
    if (loaded.length < 2) return;
    const [i0, i1] = time.window();
    const now = { was: loaded, anchor: { x: at, i: time.index(at), spacing }, w: time.w };
    // The anchor's x and the last bar's, which a landing past the last bar keeps, for the walks.
    const mark = () => {
      if (overlay.current) overlay.current.dataset.anchor = `${at.toFixed(1)} ${time.x(loaded.length - 1).toFixed(1)}`;
    };
    const tf = view.data?.timeframe;
    if (switched.current) {
      Object.assign(switched.current, now);
      return mark();
    }
    if (!look.auto_timeframe || bricked || view.data?.window != null || !tf) return;
    const ratio = (next: string) => rungRatio(loaded, i0, i1, tf, next);
    const to = autoStep(spacing, tf, look.auto_ladder, look.auto_min_px, look.auto_max_px, ratio, autoRefused.current);
    if (!to) return;
    const factor = look.auto_ladder.indexOf(to) > look.auto_ladder.indexOf(tf) ? ratio(to) : 1 / ratio(to);
    const next = { from: identity, to: seriesOf(view.data?.symbol ?? "", to, view.data?.session ?? ""), rows: base, ...now, factor, auto: true };
    switched.current = next;
    mark();
    const post = setTimeframe(chart, to);
    // A switch the wheel's gate did not see cross (a key, the navigation bar, the axis's drag) snaps it there.
    if (gated.current?.phase !== "crossed") gateAt({ to, depth: 1, crossed: true, coarser: factor > 1 });
    void verb(post.path, post.body).then((answer) => {
      if (answer.status === 200 || switched.current !== next) return;
      switched.current = null;
      autoRefused.current.add(to);
      gateRest();
      // The window the refusal left stands and commits as any zoom's.
      settleCommit();
    });
  };

  /** A wheel or pinch burst's switch, once it has rested `AUTO_REST_MS`: a flick posts one, for the rung it ends on. */
  const burstRest = useRef<(spacing: number, at: number) => void>(() => {});
  burstRest.current = (spacing, at) => {
    autoZoom.current(at, spacing);
    gateRest();
  };
  const [wheelBurst] = useState(() => burst(AUTO_REST_MS, (spacing, at) => burstRest.current(spacing, at)));
  useEffect(() => () => wheelBurst.cancel(), [wheelBurst]);

  /**
   * Where a bar `spacing` px wide stands toward a switch: the rung past the nearer band edge (`to`), how deep in its
   * detent (1 once past the edge), whether past the edge (`crossed`), and which way; null outside the detents or with
   * no rung past the edge.
   */
  const nearSwitch = (spacing: number) => {
    const tf = view.data?.timeframe;
    const loaded = drawnRows.current;
    if (!look.auto_timeframe || bricked || view.data?.window != null || !tf || loaded.length < 2) return null;
    const [min, max] = [look.auto_min_px, look.auto_max_px];
    const coarser = spacing < Math.sqrt(min * max);
    const crossed = coarser ? spacing < min : spacing > max;
    const depth = crossed ? 1 : detent(spacing, min, max);
    if (depth === 0) return null;
    const [i0, i1] = time.window();
    const past = crossed ? spacing : coarser ? min * (1 - 1e-9) : max * (1 + 1e-9);
    const to = autoStep(past, tf, look.auto_ladder, min, max, (next) => rungRatio(loaded, i0, i1, tf, next), autoRefused.current);
    return to ? { to, depth, crossed, coarser } : null;
  };
  /** The gate (`AutoGate`) shown, mirrored for the handlers, and the detent's depth its lens leans with. */
  const [gate, setGate] = useState<Gate | null>(null);
  const gated = useRef<Gate | null>(null);
  const gateDepth = useMotionValue(0);
  const gateHide = useRef<ReturnType<typeof setTimeout> | null>(null);
  const putGate = (next: Gate | null) => {
    const was = gated.current;
    gated.current = next;
    if (was?.phase !== next?.phase || was?.to !== next?.to || was?.rungs.join() !== next?.rungs.join()) setGate(next);
  };
  /**
   * The gate after a zoom step: it opens as the zoom enters a detent (the haptic's `level`), stretches with the depth,
   * and crosses past the edge (`alignment`); open, it stays until the zoom rests.
   */
  const gateAt = (near: ReturnType<typeof nearSwitch>) => {
    const was = gated.current;
    if (!near) {
      gateDepth.set(0);
      if (was?.phase === "crossed") putGate({ ...was, phase: "near" });
      return;
    }
    if (gateHide.current) clearTimeout(gateHide.current);
    gateHide.current = null;
    const tf = view.data?.timeframe ?? "";
    const ladder = look.auto_ladder;
    const [at, toAt] = [ladder.indexOf(tf), ladder.indexOf(near.to)];
    // The nearby five, holding the rung past the edge.
    const lo = Math.max(0, Math.min(at - 2, toAt, ladder.length - 5));
    const rungs = was && was.rungs.includes(near.to) && was.rungs[was.from] === tf ? was.rungs : ladder.slice(lo, Math.max(lo + 5, toAt + 1, at + 1));
    if (gateDepth.get() === 0 && !near.crossed) haptic("level");
    if (near.crossed && was?.phase !== "crossed") haptic("alignment");
    gateDepth.set(near.depth);
    putGate({ rungs, from: rungs.indexOf(tf), to: rungs.indexOf(near.to), phase: near.crossed ? "crossed" : "near" });
  };
  /** The gate leaves once its lens has sprung back, or settled where a switch landed. */
  const hideGate = () => {
    if (gateHide.current) clearTimeout(gateHide.current);
    gateHide.current = setTimeout(() => {
      gateHide.current = null;
      gateDepth.set(0);
      putGate(null);
    }, GATE_HOLD_MS);
  };
  /** The zoom at rest: released short of the edge, the lens springs back; past it, it waits for the switch to land. */
  const gateRest = () => {
    const was = gated.current;
    if (!was || (was.phase === "crossed" && switched.current)) return;
    putGate({ ...was, phase: "short" });
    hideGate();
  };
  const gatedFor = useRef(identity);
  useEffect(() => {
    if (gatedFor.current === identity) return;
    gatedFor.current = identity;
    if (gated.current) hideGate();
  }, [identity]);
  useEffect(() => () => void (gateHide.current && clearTimeout(gateHide.current)), []);

  /** The default time frame, committed like a gesture. */
  const resetTime = () => {
    pinned.current = null;
    asked.current = [];
    time.reset();
    cameraMove(true, true);
  };

  // A bare wheel holds the right
  // edge, Cmd/Ctrl (and a pinch) zoom about the cursor, Shift or a sideways
  // swipe pans, and over the price axis it scales price. React's wheel listener
  // is passive, so the browser's own zoom and scroll are refused natively.
  const wheeled = useRef<(e: WheelEvent) => void>(() => {});
  wheeled.current = (e) => {
    stopGlide(true);
    const box = overlay.current;
    const target = e.target as Element;
    const scaling = onScale(target);
    if (!box || dragging || g.draft || g.reshape || menu || ordering !== false || (!scaling && target.closest(UNZOOMED))) {
      if (e.ctrlKey) e.preventDefault();
      return;
    }
    e.preventDefault();
    const at = box.getBoundingClientRect();
    const [px, py] = [e.clientX - at.left - inset.left, e.clientY - at.top - PAD.top];
    if (scaling) {
      if (!inPrice(py)) return;
      const { p0, p1 } = cam.current.visible;
      // A sideways swipe over the axis scales nothing, and leaves Auto on.
      const zoom = axisWheelZoom(e.deltaY, e.deltaMode, e.ctrlKey);
      if (zoom === null) return;
      const [v0, v1] = scaleAbout([p0, p1], y.lin.invert(py), 1 / zoom);
      holdPrice();
      return rescale([fromSpace(mode, v0), fromSpace(mode, v1)]);
    }
    const act = target.closest(".axis-t")
      ? e.deltaY
        ? { zoom: wheelZoom(e.deltaY, e.deltaMode, false), at: plot.w }
        : null
      : wheelAct(e, px, plot.w);
    if (!act) return;
    const before = time.spacing;
    const zoom = "pan" in act ? 1 : act.zoom;
    // A bare zoom stays on this timeframe up to the scale's own clamps: no detent, no burst, no switch. ⌥ zooms across timeframes.
    if (!e.altKey && !("pan" in act)) {
      wheelBurst.cancel();
      time.zoom(zoom, act.at);
      cameraMove(true, true);
      if (switched.current) return autoZoom.current(act.at);
      return gateRest();
    }
    if ("pan" in act) time.scroll(act.pan);
    else time.zoom(zoom, act.at);
    cameraMove(true, !("pan" in act));
    if ("pan" in act || time.gesturing) return;
    // A switch in flight takes each step's anchor at once; else the switch waits for the burst's rest.
    if (switched.current) return autoZoom.current(act.at);
    wheelBurst.step(before, zoom, time.spacing, act.at);
    gateAt(nearSwitch(wheelBurst.spacing ?? time.spacing));
  };
  useEffect(() => {
    const box = overlay.current;
    if (!box) return;
    const on = (e: WheelEvent) => wheeled.current(e);
    box.addEventListener("wheel", on, { passive: false });
    return () => {
      box.removeEventListener("wheel", on);
    };
  }, []);

  // The cue ends on facts: the rows reach the asked start, older history ends, the identity changes or the range
  // fails; else LOAD_CAP after the last chunk landed.
  const firstUtc = bars.data?.extent?.first_utc;
  const older = bars.data?.older;
  const loadedFor = useRef(identity);
  useEffect(() => {
    const renamed = loadedFor.current !== identity;
    loadedFor.current = identity;
    // `settled` (`state/chart.ts`) on the two facts this hears.
    setLoading((was) => (was === null || renamed || older || (firstUtc != null && firstUtc <= was.from) ? null : { ...was, at: Date.now() }));
  }, [firstUtc, older, identity]);
  useEffect(() => {
    if (!loading) return;
    const cap = setTimeout(() => setLoading(null), loading.at + LOAD_CAP - Date.now());
    return () => clearTimeout(cap);
  }, [loading]);
  useEffect(() => {
    const stop = onFrame((event, { path }) => {
      if (event === "failed" && path === `${chart}/view`) setLoading(null);
    });
    return () => {
      stop();
    };
  }, [chart]);

  /** The kernel's range framed on the bars loaded, held as a gesture's window is, so a reread keeps it. */
  const frameRange = useRef((_: { start_utc: number; end_utc: number }) => {});
  frameRange.current = (range) => {
    const last = rows.length - 1;
    const i1 = indexAt(rows, range.end_utc);
    time.frame(...rangeFrame(Math.max(indexAt(rows, range.start_utc), 0), i1, last));
    const [j0, j1] = time.window();
    // One reaching the newest bar goes on to the bars that form while the older ones load.
    const waiting = rows[0]!.t > range.start_utc ? { ...range, end_utc: i1 >= last ? Infinity : range.end_utc } : undefined;
    pinned.current = { identity, t0: timeAt(rows, j0), t1: timeAt(rows, j1), range: waiting };
  };

  // A width change: `time.size` keeps the bar's width and the right edge, bars entering or leaving
  // on the left, so it is only painted. A pane re-frames on its data whenever the loaded window changes: a held
  // window, in time, is framed again at the bar's width it had; anything else (a symbol, a timeframe, a brick style
  // or box picked, whose bars are others) takes the default frame. An identical reread keeps the pan — the key is
  // the window, not the fetch. The kernel's bricks land after the bars they fold, so their first rows frame them again.
  const bricksKey = `${brickKey(style, method, boxPick)}${bricked && rows.length > 0 ? "|in" : ""}`;
  const window_key = `${identity}|${bricksKey}|${base.length}|${base[0]?.t ?? 0}|${base.at(-1)?.t ?? 0}`;
  /** The bars a keyed crosshair was aimed on: another series, or another brick style's, clears it. */
  const keyedSeries = `${identity}|${bricksKey}`;
  const framed = useRef("");
  const framedW = useRef(0);
  const framedBricks = useRef("");
  const framedIdentity = useRef("");
  useLayoutEffect(() => {
    if (size === UNMEASURED || (framed.current === window_key && framedW.current === plot.w)) return;
    framedW.current = plot.w;
    // The render that brought the change painted the old window.
    cameraMove(false);
    if (framed.current === window_key) return;
    framed.current = window_key;
    const rebricked = framedBricks.current !== bricksKey;
    framedBricks.current = bricksKey;
    const swapped = framedIdentity.current !== identity;
    framedIdentity.current = identity;
    // A reread stops a glide: on its own series where it is, which it then frames again; another's from nothing kept.
    stopGlide(keptOnReread(swapped, rebricked));
    const mine = pinned.current?.identity === identity && rows.length > 1 && !rebricked ? pinned.current : null;
    const was = newest.current;
    newest.current = rows.at(-1)?.t ?? 0;
    // A switch lands: the new rows framed off the zoom's anchor, then committed; on fewer than two, the default frame.
    const span = switched.current;
    if (span?.to === identity) switched.current = null;
    if (span?.to === identity && rows.length > 1 && !rebricked && landOn(time, span, rows)) {
      zoomedAt.current = time.spacing;
      const [i0, i1] = time.window();
      pinned.current = { identity, t0: timeAt(rows, i0), t1: timeAt(rows, i1) };
      regrip.current?.();
      return settleCommit();
    }
    // A drag held across new bars of its series keeps the window `TimeScale.size` carried; its own settle commits it.
    if (time.gesturing && !swapped && !rebricked) return;
    if (!mine) {
      pinned.current = null;
      asked.current = [];
      return time.reset();
    }
    if (mine.range) return frameRange.current(mine.range);
    const before = indexOf(rows, was);
    const added = was > 0 ? Math.max(Math.round(rows.length - 1 - before), 0) : 0;
    // Framed over the bars before the new ones, which then append: a window showing the old last bar scrolls with them.
    time.size(plot.w, rows.length - added);
    const window = heldAt(rows, mine.t1, time.w / time.spacing);
    time.frame(...window);
    const short = Math.abs(time.window()[0] - window[0]) > 1e-6;
    time.append(added);
    // A reload's newest bars come first: a window they stop short of stays held as it was, for the older ones to fill.
    if (short) return void (newest.current = was);
    const [i0, i1] = time.window();
    pinned.current = { ...mine, t0: timeAt(rows, i0), t1: timeAt(rows, i1) };
  }, [window_key, plot.w, size]);

  // And it follows the window the KERNEL holds: an agent's `set_visible_range`
  // is how the pane is framed from outside, and after a pan past the data it is
  // the way back. The kernel echoes the user's own window widened by up to a
  // bar an edge and cut at the data, so an echo that close is already on
  // screen. A window reaching the last bar keeps the default margin. The kernel holds a range only once a verb set
  // one, so with none the pane keeps the default frame.
  /** The range last followed, "" once the kernel holds none, null before the view was first read. */
  const followed = useRef<string | null>(null);
  const followRange = useRef(() => {});
  followRange.current = () => {
    const node = queryClient.getQueryData<ViewNode>(["read", viewPath]);
    // A range that came with another interval waits for that interval's bars.
    if (!node || seriesOf(node.symbol ?? "", node.timeframe ?? "", node.session ?? "") !== identity) return;
    const range = node.visible_range;
    if (!range) return void (followed.current = "");
    const key = `${range.start_utc}|${range.end_utc}`;
    // Framed before the pane is measured, the range would keep its 1 px bar width once the plot widens.
    if (size === UNMEASURED || rows.length < 2 || followed.current === key || !covers(rows, range)) return;
    const framedBefore = followed.current !== null;
    followed.current = key;
    const left = echoOf(asked.current, range, identity, Date.now());
    if (left) return void (asked.current = left);
    const last = rows.length - 1;
    const i0 = indexAt(rows, range.start_utc);
    const i1 = indexAt(rows, range.end_utc);
    if (i1 <= i0) return;
    const mine = pinned.current?.identity === identity ? pinned.current : null;
    const cut = (t: number) => Math.min(Math.max(indexOf(rows, t), 0), last);
    if (mine && Math.abs(cut(mine.t0) - i0) <= 1.5 && Math.abs(cut(mine.t1) - i1) <= 1.5) return;
    stopGlide(false);
    frameRange.current(range);
    // The scale is no React state, and a new range renders nothing: the camera frame paints it.
    cameraMove(false);
    // A preset's or the agent's window is a date range the layout's charts take; the one held at mount is not.
    if (framedBefore) tellSpan(true);
  };
  const followedOn = useRef<[Row[], number] | null>(null);
  useLayoutEffect(() => {
    if (followedOn.current?.[0] === base && followedOn.current[1] === plot.w) return;
    followedOn.current = [base, plot.w];
    followRange.current();
  });
  useEffect(
    () =>
      queryClient.getQueryCache().subscribe((event) => {
        if (event.type === "updated" && event.action.type === "success" && event.query.queryKey[0] === "read" && event.query.queryKey[1] === viewPath) followRange.current();
      }),
    [viewPath],
  );

  // ── the live wire ────────────────────────────────────────────────────────
  /** The last row changed in place: the next frame repaints what shows it (`retouched`) and `refocus` runs on it. */
  const retouch = () => {
    ticked.current = true;
    touch(false);
  };
  const onBar = useCallback(
    (bar: BarFrame) => {
      const applied = applyBar(tail.current, {
        t: bar.t,
        o: bar.o,
        h: bar.h,
        l: bar.l,
        c: bar.c,
        v: bar.v,
        closed: bar.closed,
      });
      if (!applied) return;
      // A bar's close (or the next bar's first frame, which closes it) moves the kernel's figures over it.
      if (bar.closed || applied.append) refigure.current();
      // Bricks redraw on the kernel's own frames; the render this asks for moves the last line.
      if (BRICKED.has(styled.current)) return setRev((r) => r + 1);
      const { append, candle, inserted } = applied;
      const heikin = styled.current === "heikin";
      // A close that landed after the next bar formed: a row gone in shifts every index after it, so it rebuilds.
      if (inserted) {
        const [i0] = time.window();
        time.append(1);
        // Held by time as the append's is: a reread frames again on the window shown, not the one before the row went in.
        const [j0, j1] = time.window();
        if (pinned.current && j0 !== i0) pinned.current = { ...pinned.current, t0: timeAt(tail.current, j0), t1: timeAt(tail.current, j1) };
        tail.current = tail.current.slice();
        return setRegrown((r) => r + 1);
      }
      if (candle.i < tail.current.length - 1) {
        // Heikin Ashi's rewritten bars are the kernel's styled frame's (`drawStyled`); a time bar is its instance alone.
        if (heikin) return;
        const { mode, flip } = scaled.current;
        engine?.setAt(spacedCandle(candle, mode, flip));
        const el = canvas.current;
        if (el) el.dataset.rewrites = String(Number(el.dataset.rewrites ?? 0) + 1);
        const [hi, lo] = [toSpace(mode, bar.h), toSpace(mode, bar.l)];
        if (hi > cam.current.visible.p1 || lo < cam.current.visible.p0) setRev((r) => r + 1);
        else retouch();
        return;
      }
      // Heikin Ashi draws the kernel's bar for this one where its frame came first; a new bar's instance goes in either way,
      // its kernel bar written over it when that frame lands.
      const kernelBar = heikin ? haBar.current(bar.t, candle.i) : null;
      if (heikin && append) haCount.current += 1;
      const { mode, flip } = scaled.current;
      // Before its frame, a new Heikin Ashi bar holds the previous one's close, flat, never the raw candle's flash.
      const before = heikin && !kernelBar && append && candle.i > 0 ? haBar.current(tail.current[candle.i - 1]!.t, candle.i - 1) : null;
      const shown = kernelBar ?? (before ? { ...candle, o: before.c, h: before.c, l: before.c, c: before.c } : candle);
      if (!heikin || kernelBar || append) engine?.setLast(spacedCandle(shown, mode, flip), append, (flip ? -1 : 1) * toSpace(mode, candle.c));
      if (append) {
        // A view showing the newest bar scrolls one bar with it (`TimeScale.append`); the
        // reread that brings this bar into `base` then has nothing left to scroll.
        const [i0] = time.window();
        time.append(1);
        newest.current = bar.t;
        const [j0, j1] = time.window();
        if (pinned.current && j0 !== i0) pinned.current = { ...pinned.current, t0: timeAt(tail.current, j0), t1: timeAt(tail.current, j1) };
      }
      const el = canvas.current;
      if (el) el.dataset.ticks = String(Number(el.dataset.ticks ?? 0) + 1);
      // A tick inside the drawn window is one instance write and a repaint of what shows the last bar: no render.
      const [hi, lo] = [toSpace(mode, bar.h), toSpace(mode, bar.l)];
      if (append || hi > cam.current.visible.p1 || lo < cam.current.visible.p0) setRev((r) => r + 1);
      else retouch();
    },
    [engine, time],
  );

  /** The kernel's item, which every read and verb takes back; `symbol` is its text, what the legend, an order and a message say. */
  const item = view.data?.symbol ?? null;
  const symbol = item === null ? null : textOf(item);
  const timeframe = view.data?.timeframe ?? null;
  const interval = useRef(timeframe);
  interval.current = timeframe;
  const adjustment = view.data?.adjust_dividends ? DIVIDENDS : undefined;
  const hours = view.data?.session;
  const pin = view.data?.pin ?? undefined;
  const frozen = view.data?.window != null;
  // A switch holding the old rows hears neither their ticks nor the new interval's.
  useEffect(() => {
    if (!item || !timeframe || frozen || holdingOld) return;
    return subscribeBars(item, timeframe, adjustment, hours, pin, onBar);
  }, [item, timeframe, adjustment, hours, pin, frozen, onBar, holdingOld]);
  // The ladder's rungs ahead of the zoom held warm while the auto timeframe is on, so a switch lands on loaded history;
  // they move with each switch and each turn of the zoom. A rung
  // kept across a move keeps its subscription: dropped and taken again, the kernel would load it afresh.
  const warm = look.auto_timeframe && item && timeframe && !frozen && !bricked ? warmRungs(timeframe, look.auto_ladder, coarser).join() : "";
  const warmHeld = useRef(new Map<string, () => void>());
  useEffect(() => {
    holdWarm(warmHeld.current, item, warm ? warm.split(",") : [], adjustment, hours ?? undefined, pin);
  }, [item, warm, adjustment, hours, pin]);
  useEffect(() => () => warmHeld.current.forEach((stop) => stop()), []);
  useEffect(() => {
    if (item && timeframe) void unstrand(chart, item, cls, timeframe, bars.data?.source);
  }, [chart, item, cls, timeframe, bars.data?.source]);

  // ── the pointer: a drag on a level, else the crosshair ───────────────────
  /** The pane of the stack under the pointer, whose buttons show; a render only when it changes. */
  const [overPane, setOverPane] = useState<number | null>(null);
  /** The pointer within the navigation bar's reach of scroll to realtime. */
  const [nearJump, setNearJump] = useState(false);
  const jump = useRef<HTMLButtonElement>(null);
  /** The pane whose price axis (or its foot) the pointer is on, which shows that pane's A and L. */
  const [footAt, setFootAt] = useState<number | null>(null);
  /** The crosshair moved since the last frame told the other panes and the kernel. */
  const aimMoved = useRef(false);
  const aim = (next: Aim | null) => {
    aimed.current = next;
    aimMoved.current = true;
    touch(false);
  };
  /** A context menu opened, or the pointer on one: no crosshair, tags or axis +, the legend on the last bar. */
  const unaim = () => {
    axisHeld.current = null;
    aim(null);
  };
  /** The pointer on a context menu, whose events React bubbles to the pane through the portal. */
  const onMenu = (event: React.PointerEvent) => {
    event.stopPropagation();
    unaim();
  };
  /** A frame's crosshair, told: the other panes at once, the kernel once it rests, and a keyed one's bar to a screen reader. */
  const tell = () => {
    const at = aimed.current;
    if (syncing.current) publish(paneId, at ? barSpan(drawnRows.current, at.i, interval.current) : null);
    const row = at && drawnRows.current[at.i];
    rested.current = row ? { time: row.t, price: inPrice(at.py) ? Number(y.invert(at.py).toFixed(digits)) : null } : null;
    clearTimeout(rest.current);
    rest.current = window.setTimeout(() => {
      postCursor(rested.current, selectionNow.current);
      if (row && at.keyed) sayBar(barWords(drawnRows.current, at.i, daily, zone, fmtNow.current));
    }, 250);
  };
  const [barSaid, sayBar] = useSaid();

  // ── `ui/cursor`: the agent reads where the crosshair rests and what is selected ──
  const rest = useRef(0);
  const rested = useRef<{ time: number; price: number | null } | null>(null);
  const selectionNow = useRef(selection);
  selectionNow.current = selection;
  const lastCursor = useRef("");
  const postCursor = (at: { time: number; price: number | null } | null, ids: string[]) => {
    const post = setCursor(deskId, paneId, at, ids);
    const key = JSON.stringify(post.body);
    if (key === lastCursor.current) return;
    lastCursor.current = key;
    // A pane closed mid-hover answers 404; nothing to tell the user.
    void verb(post.path, post.body).catch(() => {});
  };
  useEffect(() => () => clearTimeout(rest.current), []);
  const wasSelected = useRef(selection);
  useEffect(() => {
    if (wasSelected.current === selection) return;
    wasSelected.current = selection;
    postCursor(rested.current, selection);
  }, [selection]);
  // A closed or swapped pane leaves no line on the others.
  useEffect(() => () => publish(paneId, null), [paneId]);
  // The strip's Remove acts on the focused pane's drawings and indicators.
  const drawingIds = entries.map((o) => o.id).join("\n");
  const indicatorIds = indicators.map((one) => one.id).join("\n");
  useEffect(() => {
    if (!active) return;
    setRemovable({ chart, drawings: idsOf(drawingIds), indicators: idsOf(indicatorIds) });
    return () => setRemovable(null, chart);
  }, [active, chart, drawingIds, indicatorIds]);

  /** The windows Zoom in left, which the strip's Zoom out steps back through on the focused pane. */
  const zooms = useRef<[number, number][]>([]);
  useEffect(() => {
    if (!active) return;
    setStrip({ zoomed: zooms.current.length });
    const out = () => {
      const was = zooms.current.pop();
      setStrip({ zoomed: zooms.current.length });
      if (!was) return;
      time.frame(...was);
      cameraMove(true, true);
    };
    window.addEventListener(ZOOM_OUT, out);
    return () => window.removeEventListener(ZOOM_OUT, out);
  }, [active]);

  /** The bar and price under a plot point: a drawing's anchor sits on a bar, its price at the instrument's digits. */
  const pointAt = (px: number, py: number): Point => ({ i: Math.round(x.invert(px)), price: Number(y.invert(py).toFixed(digits)) });
  const anchorOf = (p: Point): TimePrice => ({ kind: "time_price", time: barTime(rows, p.i), price: p.price });
  /** The price pane's window in index and price, which a drawing's lines extend to. */
  const edgeNow = (): Edge => ({
    i0: cam.current.visible.i0,
    i1: cam.current.visible.i1,
    p0: y.invert(layout.price.top + layout.price.h),
    p1: y.invert(layout.price.top),
    px: x(1) - x(0),
    py: layout.price.h / Math.max(Math.abs(y.invert(layout.price.top) - y.invert(layout.price.top + layout.price.h)), 1e-9),
  });
  const anchorsOf = (o: DrawnObject): Anchors =>
    o.kind === "horizontal"
      ? { kind: "horizontal", payload: { anchor: { kind: "price_only", price: o.price } } }
      : o.kind === "vertical"
        ? { kind: "vertical", payload: { anchor: { kind: "time_only", time: barTime(rows, o.i) } } }
        : o.kind === "text"
          ? { kind: "text", payload: { anchor: anchorOf(o.at) } }
          : o.kind === "position"
            ? {
                kind: "position",
                payload: { entry: anchorOf(o.entry), end: { kind: "time_only", time: barTime(rows, o.end) }, stop: o.stop, target: o.target },
              }
            : o.kind === "drawing"
              ? { kind: "drawing", payload: { points: o.points.map(anchorOf) } }
              : { kind: o.kind === "fib" ? "fib_retracement" : o.kind, payload: { a: anchorOf(o.a), b: anchorOf(o.b) } };
  // The position drawing the book's draft names drives that draft while the
  // draft is on this symbol and the drawing is in this pane.
  const staged = useNode<DraftNode | null>(account ? `trading/${account.id}/draft` : null).data;
  const linked =
    account && staged?.object && staged.symbol === item && objects.data?.some((row) => row.id === staged.object) ? staged.object : null;
  const linkedTicket = faced(useNode<TicketRead>(linked && account ? `trading/${account.id}/ticket` : null).data);
  const [repriced, setRepriced] = useState<string | null>(null);
  useEffect(() => {
    if (!linked) setRepriced(null);
  }, [linked]);
  /** The linked drawing moved: its draft takes the drawing's prices, and a refusal shows on the drawing's bar. */
  const reprice = async (o: { entry: number; stop: number; target: number }) => {
    if (!account || !staged) return;
    const post = repricePosition(account.id, staged.rev, o, digits);
    const answer = await verb(post.path, post.body);
    await Promise.all(["ticket", "draft"].map((node) => invalidate(`trading/${account.id}/${node}`)));
    setRepriced(answer.status === 200 ? null : refusalLine(answer.status, answer.body));
  };
  // The link, both ways and from any source (a gesture, the ticket, the
  // settings form, an agent): a draft that moves moves the drawing, a drawing
  // that moves reprices the draft (`linkStep`). The kernel never links them.
  const linkSeen = useRef<{ draft: string | null; drawing: string | null }>({ draft: null, drawing: null });
  useEffect(() => {
    if (!linked || !staged) {
      linkSeen.current = { draft: null, drawing: null };
      return;
    }
    const pair = staged.pairs[0];
    const o = shown.find((one) => one.id === linked);
    if (!pair?.take || o?.kind !== "position") return;
    const at = (price: number | string) => Number(price).toFixed(digits);
    const draft = [staged.price, pair.take, pair.stop].map(at).join("|");
    const drawing = [o.entry.price, o.target, o.stop].map(at).join("|");
    const step = linkStep(linkSeen.current, draft, drawing);
    linkSeen.current = { draft, drawing };
    if (step === "reprice") void reprice({ entry: o.entry.price, stop: o.stop, target: o.target });
    if (step !== "move") return;
    const anchors = anchorsOf({ ...o, entry: { ...o.entry, price: Number(at(staged.price)) }, target: Number(at(pair.take)), stop: Number(at(pair.stop)) });
    void moveDrawing(chart, o.id, anchors, setAnchors(chart, o.id, anchors));
  }, [linked, staged, shown, digits]);
  /** The properties dialog's Coordinates: the drawing on its typed points. */
  const recoord = async (o: DrawnObject, points: Point[]) => {
    const moved: DrawnObject =
      o.kind === "drawing"
        ? { ...o, points }
        : o.kind === "text"
          ? { ...o, at: points[0]! }
          : o.kind === "trendline" || o.kind === "rectangle" || o.kind === "fib"
            ? { ...o, a: points[0]!, b: points[1]! }
            : o;
    const anchors = anchorsOf(moved);
    await moveDrawing(chart, o.id, anchors, setAnchors(chart, o.id, anchors));
  };
  /** The settings form's Apply: the drawing takes the three prices, and the link its draft; the move's refusal, else null. */
  const apply = async (id: string, o: { entry: number; stop: number; target: number }): Promise<string | null> => {
    const at = shown.find((one) => one.id === id);
    if (at?.kind !== "position") return null;
    const anchors = anchorsOf({ ...at, entry: { ...at.entry, price: o.entry }, stop: o.stop, target: o.target });
    const answer = await moveDrawing(chart, id, anchors, setAnchors(chart, id, anchors));
    return answer.status === 200 ? null : refusalLine(answer.status, answer.body);
  };
  /** A drawing's style as the kernel holds it, in the words a post takes. */
  const styleOf = (id: string): Style =>
    postedStyle(bodies[entries.findIndex((entry) => entry.id === id)]?.style, palette);
  const bodyOf = (id: string) => bodies[entries.findIndex((entry) => entry.id === id)];
  const groupOf = (id: string) => bodyOf(id)?.group ?? undefined;
  const copyOf = (o: DrawnObject): Copied => ({
    anchors: anchorsOf(o),
    style: styleOf(o.id),
    extra: {
      ...(o.label ? { label: o.label } : {}),
      ...(bodyOf(o.id)?.scope?.kind ? { scope: bodyOf(o.id)!.scope!.kind } : {}),
      ...(groupOf(o.id) ? { group: groupOf(o.id) } : {}),
      ...(o.kind === "trendline"
        ? { extend: { left: o.extendLeft, right: o.extendRight } }
        : o.kind === "fib"
          ? { levels: o.levels, extend: { left: false, right: o.extendRight } }
          : o.kind === "text"
            ? { label: o.label ?? "" }
            : o.kind === "position"
              ? { side: o.side }
              : o.kind === "drawing"
                ? { tool: o.tool, levels: o.levels }
                : {}),
    },
  });
  /** Copies added one bar later than they were taken: Cmd+V and the menu's Clone. */
  const paste = async (items: Copied[]) => {
    const later = (time: number) => barTime(rows, indexAt(rows, time) + 1);
    for (const { anchors, style, extra } of items) {
      const moved: Anchors =
        anchors.kind === "horizontal"
          ? anchors
          : anchors.kind === "vertical"
            ? { kind: "vertical", payload: { anchor: { ...anchors.payload.anchor, time: later(anchors.payload.anchor.time) } } }
            : anchors.kind === "text"
              ? { kind: "text", payload: { anchor: { ...anchors.payload.anchor, time: later(anchors.payload.anchor.time) } } }
              : anchors.kind === "position"
                ? {
                    kind: "position",
                    payload: {
                      ...anchors.payload,
                      entry: { ...anchors.payload.entry, time: later(anchors.payload.entry.time) },
                      end: { ...anchors.payload.end, time: later(anchors.payload.end.time) },
                    },
                  }
                : anchors.kind === "drawing"
                  ? { kind: "drawing", payload: { points: anchors.payload.points.map((p) => ({ ...p, time: later(p.time) })) } }
                  : {
                      kind: anchors.kind,
                      payload: {
                        a: { ...anchors.payload.a, time: later(anchors.payload.a.time) },
                        b: { ...anchors.payload.b, time: later(anchors.payload.b.time) },
                      },
                    };
      const id = await placed(addDrawing(chart, moved, style, extra));
      if (id && extra.group) {
        const grouped = regroup(chart, id, extra.group);
        await verb(grouped.path, grouped.body);
      }
    }
  };
  /** The ghosts `gone` picks acked once the kernel's push of frame `seq` has landed (`onAck`), each dropped by the render that draws its body. */
  const release = (seq: number, gone: (one: Pending) => boolean) => void onAck(seq, () => setPending((held) => acked(held, gone)));
  /**
   * A new drawing posted, drawn by the pane as it will be drawn until the cache holds it (`pending`): its id is the
   * reply's, so the ghost waits on that, then on its body or the push. Answers the id, or null on a refusal, which drops the ghost.
   */
  const placed = async (post: Post): Promise<string | null> => {
    const cid = `ghost:${(ghostSeq += 1)}`;
    const body = seated(post.body as never, cid, deskId, 0);
    const shape = drawnObjects(rows, [{ id: cid, kind: body.primitive?.kind ?? "", node: "" }], [body], palette, indexAt).objects[0];
    if (shape) setPending((was) => [...was, { cid, at: identity, shape, id: null, owed: true }]);
    const answer = await placeDrawing(chart, deskId, post);
    const id = answer?.id ?? null;
    setPending((was) => (id === null ? was.filter((one) => one.cid !== cid) : was.map((one) => (one.cid === cid ? { ...one, id } : one))));
    if (answer) release(answer.seq, (one) => one.cid === cid);
    return id;
  };
  /** A new drawing posted, then left selected with its bar showing, for every tool. */
  const place = (post: Post) => {
    void placed(post).then((id) => id && pick(id));
  };
  /** Drawing `o` moved to `shape` (`anchors`): drawn so by the pane until the patched body renders; a refusal undraws it. */
  const moveShape = (o: DrawnObject, shape: DrawnObject, anchors: Anchors) => {
    const was = bodyOf(o.id);
    const answer = moveDrawing(chart, o.id, anchors, setAnchors(chart, o.id, anchors));
    // A move onto the anchors it holds writes nothing (TanStack keeps an equal node): no render would end its ghost.
    if (queryClient.getQueryData(["read", `${chart}/objects/${o.id}`]) !== was) {
      const ghost: Pending = { cid: `move:${o.id}`, at: identity, shape, id: o.id, was, owed: true };
      setPending((held) => [...held.filter((one) => one.id !== o.id), ghost]);
      // A refusal restores the body, which ends the ghost as soon as it is acked.
      void answer.then((reply) => release(reply.status === 200 ? seqOf(reply.body) : 0, (one) => one === ghost));
    }
    return answer;
  };
  /** Drawing `id` removed: gone from the chart's list before the kernel answers. */
  const remove = (id: string) => void deleteDrawing(chart, id, deleteObject(chart, id));
  /** The shape a move of drawing `id` is drawn as until its patch renders. */
  const movedOf = (id: string) => pending.find((one) => one.cid === `move:${id}`)?.shape;
  // A ghost goes in the commit that renders the cache's drawing once acked, never before: TanStack tells observers a task
  // after the write, so dropping it on the reply or the ack would leave a frame showing neither.
  useLayoutEffect(() => {
    const held = stillOwed(pending, identity, bodyOf);
    if (held !== pending) setPending(held);
    if (preview?.posted && bodyOf(preview.id) !== preview.posted.was) setPreview(null);
  });
  /** A new drawing's style: the line colour, or the colour the tool takes (`TOOL_HUE`). */
  const lineStyle = (tool?: DrawingTool): Style => ({
    color: getComputedStyle(document.documentElement)
      .getPropertyValue(tool && TOOL_HUE[tool] ? HUE_TOKENS[TOOL_HUE[tool]] : "--hline")
      .trim(),
    opacity: 1,
    width: "thin",
    line_style: "solid",
  });
  /** What an order price snaps to: a position's prices keep at least this apart. */
  const tick = orderTick(spec, digits, rows.at(-1)?.c ?? 0);
  /** A gesture just ended on the plot: the click it also fires is not a pick. */
  const gestured = useRef(false);

  /**
   * The anchor at a plot point; with Shift a line's end snaps to 45° from its
   * `fixed` one, on a bar, or with `square` keeps a box square on screen. The
   * magnet takes the bar's nearest O/H/L/C (and with Snap to indicators the
   * price pane's indicator values there), a weak one only near it; Cmd/Ctrl
   * turns it on, or off while the strip holds it on.
   */
  const endAt = (px: number, py: number, fixed: Point | null, shift: boolean, cmd: boolean, square = false): Point => {
    let p = pointAt(px, py);
    if (shift && fixed && square) {
      const end = squared({ x: x(fixed.i), y: y(fixed.price) }, { x: px, y: py });
      p = pointAt(end.x, end.y);
    } else if (shift && fixed) {
      const end = snap45({ x: x(fixed.i), y: y(fixed.price) }, { x: px, y: py }, (sx) => x(Math.round(x.invert(sx))));
      p = pointAt(end.x, end.y);
    }
    const row = rows[p.i];
    const on = (strip.magnet !== "off") !== cmd;
    if (!on || !row) return p;
    const extra = strip.snapIndicators
      ? indicators.flatMap((one) => (one.pane === "subplot" || hidden.has(one.id) || typeof one.v[p.i] !== "number" ? [] : [one.v[p.i] as number]))
      : [];
    const snapped = magnet(row, p.price, extra);
    return strip.magnet === "weak" && !cmd && Math.abs(y(snapped) - y(p.price)) > WEAK_PX ? p : { ...p, price: snapped };
  };
  const fixedOf = (d: Draft) => (d.points.length === 2 && (SNAPS.has(d.tool) || SQUARES.has(d.tool)) ? d.points[0]! : null);
  /** The pointer's point on draft `d`: Shift squares a box (an ellipse's third point makes it a circle) or snaps a line to 45°. */
  const draftAt = (d: Draft, px: number, py: number, shift: boolean, cmd: boolean): Point => {
    if (shift && d.tool === "ellipse" && d.points.length === 3) {
      const [a, b] = [d.points[0]!, d.points[1]!].map((q) => ({ x: x(q.i), y: y(q.price) }));
      const c = squared(a!, b!, { x: px, y: py });
      return pointAt(c.x, c.y);
    }
    return endAt(px, py, fixedOf(d), shift, cmd, SQUARES.has(d.tool) && d.tool !== "ellipse");
  };
  const cmdOf = (event: { metaKey: boolean; ctrlKey: boolean }) => event.metaKey || event.ctrlKey;
  /** The edited drawing with the pointer at a plot point: a handle reshaped, or the whole moved (Shift locks the axis). */
  const edited = (edit: { k: number | null; base: DrawnObject; from: { x: number; y: number } }, px: number, py: number, shift: boolean, cmd: boolean) => {
    const o = edit.base;
    if (edit.k !== null) {
      const fixed = o.kind === "trendline" ? (edit.k === 0 ? o.b : o.a) : null;
      const next = reshaped(o, edit.k, endAt(px, py, fixed, shift, cmd), tick);
      if (next.kind !== "position") return next;
      const round = (price: number) => Number(price.toFixed(digits));
      return { ...next, entry: { ...next.entry, price: round(next.entry.price) }, stop: round(next.stop), target: round(next.target) };
    }
    const { dx, dy } = locked(px - edit.from.x, py - edit.from.y, shift);
    return moved(o, Math.round(dx / (x(1) - x(0))), (price) => Number(y.invert(y(price) + dy).toFixed(digits)));
  };

  /**
   * The point `p` lands on the draft: the drawing is done once it holds its
   * tool's points, else the next follows the pointer; a tool that takes more
   * goes on until a double-click.
   */
  const land = (d: Draft, p: Point) => {
    const points = [...d.points.slice(0, -1), p];
    const want = drawnOf(d.tool);
    if (want && !want.more && points.length === want.n) return finish(d.tool, points);
    setDraft({ ...d, points: [...points, p], held: true });
  };

  const finish = (tool: ToolId, points: Point[]) => {
    setDraft(null);
    const [a, b] = [anchorOf(points[0]!), anchorOf(points[1]!)];
    if (tool === "zoom") {
      setTool("cursor");
      const [i0, i1] = [Math.min(points[0]!.i, points[1]!.i), Math.max(points[0]!.i, points[1]!.i)];
      if (i1 - i0 < 2) return;
      zooms.current.push(time.window());
      setStrip({ zoomed: zooms.current.length });
      time.frame(i0, i1);
      cameraMove(true, true);
      return autoZoom.current();
    }
    toolDone();
    // The kernel refuses a line of one point, a rectangle without both sides and a fib of one price.
    const same = a.time === b.time && a.price === b.price;
    if (tool === "rect" ? a.time === b.time || a.price === b.price : tool === "fib" ? a.price === b.price : same) return;
    const drawing = drawingOf(tool);
    // A text drawing of two points (a callout) takes its words where its box lands.
    if (drawing && LABELLED.has(drawing)) return setNoting({ at: points.at(-1)!, id: null, text: "", tool: drawing, points });
    const post =
      tool === "rect"
        ? addRectangle(chart, a, b, lineStyle())
        : tool === "fib"
          ? addFib(chart, a, b, lineStyle())
          : drawing
            ? addDrawing(chart, { kind: "drawing", payload: { points: points.map(anchorOf) } }, lineStyle(drawing), { tool: drawing, levels: defaultLevels(drawing) })
            : tool === "extended"
              ? addDrawing(chart, { kind: "trendline", payload: { a, b } }, lineStyle(), { extend: { left: true, right: true } })
              : addTrendline(chart, a, b, lineStyle(), tool === "ray");
    place(post);
  };

  /**
   * A one-click drawing at `p`: a horizontal ray, a cross line, an arrow mark,
   * a VWAP; a text drawing opens its words there, an emoji, sticker or icon
   * is the Icons pick's.
   */
  const drawAt = (drawing: DrawingTool, p: Point) => {
    if (LABELLED.has(drawing) && drawing !== "emoji" && drawing !== "sticker" && drawing !== "icon") {
      const points = drawing === "note" ? notePoints(p) : [p];
      return setNoting({ at: points.at(-1)!, id: null, text: "", tool: drawing, points });
    }
    const label = drawing === "emoji" || drawing === "sticker" || drawing === "icon" ? strip.mark : undefined;
    place(addDrawing(chart, { kind: "drawing", payload: { points: [anchorOf(p)] } }, lineStyle(drawing), { tool: drawing, label }));
  };

  /** The draft as the drawing it will be, for its preview: a 3-point tool shows its first leg until the third point. */
  const draftShape = (d: Draft): DrawnObject => {
    const head = { id: "draft", label: null, color: "currentColor", opacity: 1, dashed: false, width: 1 };
    const [a, b] = d.points as [Point, Point];
    const drawing = drawingOf(d.tool);
    if (drawing && admits(drawing, d.points.length)) return { ...head, kind: "drawing", tool: drawing, points: d.points, levels: defaultLevels(drawing) ?? [], fit: [], r: null };
    // A pattern's legs before its last point, or a stroke from its first: the path so far.
    if (drawing && (d.points.length > 2 || d.free)) return { ...head, kind: "drawing", tool: "brush", points: d.points, levels: [], fit: [], r: null };
    if (d.tool === "rect" || d.tool === "zoom") return { ...head, kind: "rectangle", a, b };
    if (d.tool === "fib") return { ...head, kind: "fib", a, b, levels: FIB_LEVELS, extendRight: false };
    return { ...head, kind: "trendline", a, b, extendLeft: false, extendRight: false };
  };

  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    // Any press catches a glide where it is, as a hand stops a sliding body.
    stopGlide(true);
    const phone = compact !== null && event.pointerType === "touch";
    if (phone && finger(event.nativeEvent)) return;
    if (onScale(event.target)) {
      // The drag is the window's, not captured: a capture would retarget the double-click that fits the axis again.
      event.preventDefault();
      const { p0, p1 } = cam.current.visible;
      const [top, h] = [event.currentTarget.getBoundingClientRect().top + PAD.top + layout.price.top, layout.price.h];
      // Beside an indicator strip the axis is the strip's, which has no drag of its own: the price pane stays.
      if (event.clientY < top || event.clientY > top + h) return;
      priceDrag.current = true;
      document.documentElement.dataset.axisDrag = "ns";
      pressing.current = axisDrag(event.nativeEvent, top, h, [p0, p1], phone ? axisTaps : null, {
        scale: ([v0, v1]) => rescale([fromSpace(mode, v0), fromSpace(mode, v1)]),
        auto: () => rescale(null),
        end: () => {
          pressing.current = null;
          priceDrag.current = false;
          // Let go, the axis measures the prices it settled on.
          axisHold.moved();
          touch(true);
          delete document.documentElement.dataset.axisDrag;
        },
      });
      return;
    }
    if ((event.target as Element).closest(".axis-t") && !g.draft) {
      // The bar under the pointer stays under it, the right edge held.
      event.preventDefault();
      const left = overlay.current!.getBoundingClientRect().left + inset.left;
      time.startScale(event.clientX - left);
      let at = event.clientX - left;
      regrip.current = () => time.startScale(at);
      const move = (e: PointerEvent) => {
        at = e.clientX - left;
        time.scaleTo(at);
        cameraMove(true, true);
        autoZoom.current(plot.w);
      };
      const up = () => {
        time.endScale();
        regrip.current = null;
        // A settle that fired mid-drag held the axis's width: let go, it measures again.
        touch(true);
        delete document.documentElement.dataset.axisDrag;
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
      };
      document.documentElement.dataset.axisDrag = "ew";
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
      return;
    }
    if (event.button > 1 || (event.target as Element).closest(`.axcross, .pane-hud, .pane-btns, .pane-sep, .orderline, .alertline, .text-note:is(input, textarea), ${CHROME}`)) return;
    const box = (g.box ??= event.currentTarget.getBoundingClientRect());
    const px = event.clientX - box.left - inset.left;
    const py = event.clientY - box.top - PAD.top;
    const inPlot = px >= 0 && px <= plot.w && inPrice(py);
    const at = { x, y, ...edgeNow() };
    const cmd = cmdOf(event);
    if (event.button === 1) {
      // The mouse wheel click removes the drawing under it; preventing the press stops the browser's autoscroll.
      const hit = tool === "cursor" && inPlot ? (noteAt(event) ?? hitObject(shown, px, py, at)) : null;
      if (!hit) return;
      event.preventDefault();
      remove(hit);
      if (chosen.includes(hit)) pick(null);
      return;
    }
    if (g.measure) {
      // Any click clears a measure; a pending one ends here first.
      event.preventDefault();
      gestured.current = true;
      setMeasure(g.measure.done ? null : { ...g.measure, b: pointAt(px, py), done: true });
      return;
    }
    const handle = (event.target as Element).closest<SVGElement>(".handle");
    if (handle && picked && !stuck(picked.id)) {
      event.currentTarget.setPointerCapture(event.pointerId);
      setReshape({ k: Number(handle.dataset.k), base: picked, shape: picked, from: { x: px, y: py }, clone: false });
      return;
    }
    if (drawnOf(tool)) {
      if (!inPlot) return;
      const draft = g.draft;
      const p = draft ? draftAt(draft, px, py, event.shiftKey, cmd) : endAt(px, py, null, false, cmd);
      if (draft?.held) {
        // The press that lands a text drawing mounts its editor; the press's own focus would take it straight back.
        event.preventDefault();
        return land(draft, p);
      }
      event.currentTarget.setPointerCapture(event.pointerId);
      const free = tool === "brush" || tool === "highlighter";
      setDraft({ tool, points: free ? [p] : [p, p], held: false, from: { x: event.clientX, y: event.clientY }, free });
      return;
    }
    // A press on a drawing's line (the selected one's body) picks and moves it; with Cmd/Ctrl, any drawing under it is cloned.
    const grabbed = tool === "cursor" && inPlot && strip.pointer !== "eraser" ? grabAt(shown, picked, noteAt(event), px, py, at, cmd, stuck) : undefined;
    const press = pressAct(event.shiftKey, cmd, grabbed !== undefined);
    if (grabbed?.kind === "horizontal" && press === "move") {
      event.currentTarget.setPointerCapture(event.pointerId);
      return setDragging(grabbed.id);
    }
    if (grabbed) {
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
      if (press === "move" && !chosen.includes(grabbed.id)) pick(grabbed.id);
      setReshape({ k: null, base: grabbed, shape: grabbed, from: { x: px, y: py }, clone: press === "clone" });
      return;
    }
    if (phone && tool === "cursor" && inPlot && press === null) {
      // On the phone the long press is the right click, at that price.
      const [target, cx, cy] = [event.target as Element, event.clientX, event.clientY];
      holdOff.current = longPress(event.nativeEvent, () => {
        holdOff.current = null;
        pressing.current?.();
        menuAt(target, cx, cy);
      });
    } else if (tool === "cursor" && inPlot && press === null && strip.valuesTooltip && rows.length) {
      const i = Math.min(Math.max(Math.round(x.invert(px)), 0), rows.length - 1);
      holding.current = setTimeout(() => setValuesAt({ i, x: px, y: py }), LONG_PRESS);
    }
    if (((tool === "cursor" && press === "measure") || tool === "measure") && inPlot) {
      if (tool === "measure") setTool("cursor");
      event.preventDefault();
      gestured.current = true;
      event.currentTarget.setPointerCapture(event.pointerId);
      const p = pointAt(px, py);
      setMeasure({ a: p, b: p, done: false, from: { x: event.clientX, y: event.clientY } });
      return;
    }
    // A drawing tool's press draws; only the cursor's pans.
    if (tool === "cursor" && !(event.target as Element).closest(UNZOOMED)) pan(event, py);
  };

  /**
   * The vertical half of a pan pressed at plot y `py`: the pane's held window shifted by the px the pointer has moved
   * down, its own scale's space (`panned`); null under auto, which pans time only: auto's window is the shown bars' fit,
   * so there is no held window to shift, and a shift would be undone by the next fit.
   */
  const pricePan = (py: number): ((dy: number) => void) | null => {
    const k = paneAt(py);
    if (k === null) return null;
    if (k === mainAt) {
      // From the window drawn, as the axis drag: a locked ratio draws its own span about `manual`'s centre (a time zoom
      // leaves `manual`'s span behind), and holds no `manual` at all once restored or set by the agent.
      if (!manual.current && ratio === null) return null;
      const { p0, p1 } = cam.current.visible;
      const [m, h, f] = [mode, layout.price.h, flip];
      const start: [number, number] = [fromSpace(m, p0), fromSpace(m, p1)];
      return (dy) => rescale(panned(m, start, dy, h, f));
    }
    const s = k < mainAt ? k : k - 1;
    const one = stripPanes[s];
    const key = one?.indicators.join();
    const start = key === undefined ? undefined : stripHolds[key];
    if (!one || key === undefined || !start) return null;
    const [m, h] = [one.log ? "log" : "linear", layout.strips[s]!.h] as const;
    return (dy) => setStripHolds((holds) => ({ ...holds, [key]: panned(m, start, dy, h) }));
  };

  /**
   * A press that pans: the time scale scrolls with the pointer, and the price with it where the pane's auto is off
   * (`pricePan`); a pan that moved swallows the click it ends on. The glide after it is time's alone: a thrown price
   * window has no fit to bring it back over the bars, and a cancel (the browser took the touch) has none.
   */
  const pan = (e: Press, py: number) => {
    const [from, fromY] = [e.clientX, e.clientY];
    time.startScroll(from);
    let at = from;
    regrip.current = () => time.startScroll(at);
    const vertical = pricePan(py);
    let travelled = false;
    let samples: Sample[] = [{ t: e.timeStamp, x: from }];
    const quiet = (e: Event) => e.preventDefault();
    window.addEventListener("selectstart", quiet);
    pressing.current = track(
      e,
      (e) => {
        travelled ||= e.clientX !== from || (vertical !== null && e.clientY !== fromY);
        samples = sampled(samples, e);
        at = e.clientX;
        time.scrollTo(e.clientX);
        vertical?.(e.clientY - fromY);
        cameraMove(true);
      },
      (e) => {
        pressing.current = null;
        time.endScroll();
        regrip.current = null;
        // Let go with speed, the bars glide on (the kinetic scroll); never under reduced motion, nor ended by a second finger.
        const speed = e && travelled && !matchMedia("(prefers-reduced-motion: reduce)").matches ? releaseSpeed(samples, e) : null;
        if (speed !== null) startGlide(speed);
        // A settle that fired mid-drag held the axis's width: let go, it measures again.
        else touch(true);
        window.removeEventListener("selectstart", quiet);
        if (!travelled) return;
        const swallow = (e: MouseEvent) => {
          e.preventDefault();
          e.stopImmediatePropagation();
        };
        window.addEventListener("click", swallow, true);
        setTimeout(() => window.removeEventListener("click", swallow, true));
      },
    );
  };

  pinchOn.current = {
    stop: () => {
      holdOff.current?.();
      pressing.current?.();
    },
    pinch: (was, now) => {
      const left = overlay.current!.getBoundingClientRect().left + inset.left;
      pinched(time, was, now, left);
      cameraMove(true, true);
      autoZoom.current(now.x - left);
    },
    pan: (at) => pan(at, at.clientY - overlay.current!.getBoundingClientRect().top - PAD.top),
  };

  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const box = (g.box ??= event.currentTarget.getBoundingClientRect());
    const px = event.clientX - box.left - inset.left;
    const py = event.clientY - box.top - PAD.top;
    // The gesture's moves write `g` and fire `stroke`: what draws them re-renders, the pane does not.
    const { draft, reshape, measure } = g;
    if (reshape) {
      g.reshape = { ...reshape, shape: edited(reshape, px, py, event.shiftKey, cmdOf(event)) };
      askAt(g.reshape);
      engine?.setObjects(objectsIn(paintedNow(), style, mode, flip));
    }
    if (holding.current && Math.hypot(event.movementX, event.movementY) > 0) {
      clearTimeout(holding.current);
      holding.current = null;
    }
    if (draft?.free) {
      // A brush takes a point each pixel or two the pointer travels.
      const tail = draft.points.at(-1)!;
      if (Math.hypot(x(tail.i) - px, y(tail.price) - py) >= 2) g.draft = { ...draft, points: [...draft.points, pointAt(px, py)] };
    } else if (draft) g.draft = { ...draft, points: [...draft.points.slice(0, -1), draftAt(draft, px, py, event.shiftKey, cmdOf(event))] };
    if (measure && !measure.done) g.measure = { ...measure, b: pointAt(px, py) };
    if (dragging) {
      const price = y.invert(py);
      engine?.setHLine(dragging, (flip ? -1 : 1) * toSpace(mode, price));
      g.hline = { id: dragging, price };
    }
    if (g.draft !== draft || g.reshape !== reshape || g.measure !== measure || dragging) stroke.fire();
    if (dragging) return;
    // On the axis no crosshair tag and no + draw; the + shown
    // from the plot holds where the pointer reaches it, and on through to its tag, so it stays in reach. The tag alone
    // is the axis: met straight from the plot it holds nothing.
    const target = event.target as Element;
    const onPlus = inPrice(py) && (target.closest(".plus") !== null || (axisHeld.current !== null && target.closest(".axcross") !== null));
    axisHeld.current = onPlus ? hold(py, y, identity) : null;
    const footed = (event.target as Element).closest(".axis-p, .axcross, .axis-foot") !== null ? paneAt(py) : null;
    if (footed !== footAt) setFootAt(footed);
    const over = px >= -inset.left && px <= size.w - inset.left ? paneAt(py) : null;
    if (over !== overPane) setOverPane(over);
    // On the legend's rows and buttons and on the drawing strip no crosshair draws and the legend's values stay on the last bar.
    if (rows.length === 0 || px < 0 || px > plot.w || py < 0 || py > plot.h || (event.target as Element).closest(".legend, .tl-dock")) return aim(null);
    // Past the last bar the crosshair still aims, into the right margin's empty slots.
    const i = Math.round(x.invert(px));
    aim(i >= 0 ? { i, px, py } : null);
  };

  const onPointerUp = async (event: React.PointerEvent<HTMLDivElement>) => {
    const box = (g.box ??= event.currentTarget.getBoundingClientRect());
    if (holding.current) clearTimeout(holding.current);
    holding.current = null;
    setValuesAt(null);
    const { draft, reshape, measure } = g;
    if (draft?.free) {
      gestured.current = true;
      setDraft(null);
      if (draft.points.length > 1) finish(draft.tool, draft.points);
      return;
    }
    if (draft && !draft.held) {
      gestured.current = true;
      const moved = Math.hypot(event.clientX - draft.from.x, event.clientY - draft.from.y);
      if (moved < slop(event.pointerType)) setDraft({ ...draft, held: true });
      else land(draft, draftAt(draft, event.clientX - box.left - inset.left, event.clientY - box.top - PAD.top, event.shiftKey, cmdOf(event)));
      return;
    }
    if (measure && !measure.done) {
      // A drag ends the measure where it lets go; a click waits for the next.
      if (Math.hypot(event.clientX - measure.from.x, event.clientY - measure.from.y) >= slop(event.pointerType)) {
        setMeasure({ ...measure, b: pointAt(event.clientX - box.left - inset.left, event.clientY - box.top - PAD.top), done: true });
      }
      return;
    }
    if (reshape) {
      // A Cmd+click that never moved is the selection's: its click goes through.
      if (reshape.shape === reshape.base) {
        gestured.current = !reshape.clone;
        return setReshape(null);
      }
      gestured.current = true;
      const { shape, base, clone } = reshape;
      setReshape(null);
      if (clone) {
        const copy = copyOf(base);
        return place(addDrawing(chart, anchorsOf(shape), copy.style, copy.extra));
      }
      return void moveShape(base, shape, anchorsOf(shape));
    }
    if (!dragging) return;
    const price = y.invert(event.clientY - box.top - PAD.top);
    const id = dragging;
    g.hline = null;
    setDragging(null);
    const anchors: Anchors = { kind: "horizontal", payload: { anchor: { kind: "price_only", price } } };
    const was = bodyOf(id);
    void moveDrawing(chart, id, anchors, setAnchors(chart, id, anchors));
    // The preview stands until the patched body renders (the layout effect below); a refusal's restore undraws it.
    if (queryClient.getQueryData(["read", `${chart}/objects/${id}`]) === was) setPreview(null);
    else setPreview({ id, price, posted: { was } });
  };

  /** The browser took the pointer: the gesture it held ends where it is, landing nothing. A draft or measure waiting on its next click is no pointer's. */
  const onPointerCancel = () => {
    if (holding.current) clearTimeout(holding.current);
    holding.current = null;
    setValuesAt(null);
    const { draft, measure } = g;
    if (draft && !draft.held) setDraft(null);
    if (measure && !measure.done) setMeasure(null);
    if (g.reshape) setReshape(null);
    if (dragging) {
      g.hline = null;
      setDragging(null);
      engine?.setObjects(objectsIn(paintedNow(), style, mode, flip));
    }
  };

  // ── what the DOM draws over the canvas ───────────────────────────────────
  const session = bars.data?.session ?? null;
  const adjusted = bars.data?.adjusted ?? null;
  // A view never answered reads no bars: its refusal is the pane's, as a feed's is; a failed reread keeps the chart.
  const unread = view.error && view.data === undefined ? view.error : null;
  const feed = bars.data?.error ?? null;
  /** The pinned provider refused the series: it cannot answer it, or is no longer there to, whatever it drew before. A lapse is neither. */
  const pinRefused = pin !== undefined && feed !== null && (rows.length === 0 || UNREACHED.has(bars.data?.code ?? ""));
  const dead = refused
    ? [sentence(refused)]
    : unread
      ? ["Taji could not read this chart", unread instanceof Refused ? refusalLine(unread.status, unread.body) : unread.message]
      : feed !== null && (rows.length === 0 || pinRefused)
        ? feedLines(feed, bars.data?.code, symbol ?? "")
        : null;
  const alive = rows.length > 0;
  /** The view's series has no rows yet and no word of why; one a switch holds old rows for too, and bricks yet to be cut. */
  const waiting = symbol !== null && dead === null && (liveBase.length === 0 ? !bars.data?.whole : bricked && styledBars === undefined);
  /** The series that has waited `LOADING_MS`. */
  const [slow, setSlow] = useState<string | null>(null);
  useEffect(() => {
    if (!waiting) return setSlow(null);
    const told = setTimeout(() => setSlow(viewIdentity), LOADING_MS);
    return () => clearTimeout(told);
  }, [waiting, viewIdentity]);
  const loadingWords = waiting && slow === viewIdentity ? `Loading ${named(symbol, spec) ?? symbol}` : loading !== null ? "Loading bars" : null;
  /** The vendor's last bar: in bricks too, the last price is the vendor's close. */
  const last = timeRows.at(-1) ?? null;
  /** Bar `k` rose, as the renderer colours it (`render.ts` `rising`): on its prior close where the bars are so coloured
   *  (Hollow candles always, Columns by their own switch), else on its open. Its tags take that. */
  const againstPrev = style === "hollow_candles" || (style === "columns" ? look.column_prev_close : look.prev_close_colors);
  const upAt = (k: number) => timeRows[k]!.c >= (againstPrev && k > 0 ? timeRows[k - 1]!.c : timeRows[k]!.o);
  /** The last close, read live: a tick rewrites the tail in place and renders no pane (`onBar`), so a render's `last` is as old as the render. */
  const lastC = () => timeRows.at(-1)?.c ?? 0;
  /** The last close as a price of now, which an order takes: null while the bars drawn are kept ones. */
  const lastNow = () => (kept ? null : lastC());
  const band = useMemo(() => {
    const series = toSeries(indicators, hidden, strips);
    const one = bandOf(series);
    return one && !one.hidden ? { values: one.values, colors: one.colors, top: (i0: number, i1: number) => bandTop(series, i0, i1), strip: one.strip } : null;
  }, [indicators, hidden, strips]);
  const chartOrders = useChartOrders(item ?? "", spec, digits, lastNow);
  const [orderSaid, setOrderSaid] = useSaid();
  /** What the axis + follows (`plusAt`): the crosshair's y on the price pane, the + held, the last's y. */
  const plusFollow = (): Follow => {
    const at = ordering === false ? aimed.current : null;
    return { py: at && inPrice(at.py) ? at.py : null, held: axisHeld.current, lastY: last ? y(lastC()) : 0 };
  };
  /** A price on the instrument's order grid, as the axis + snaps it. */
  const onGrid = (price: number) => orderPrice(price, spec, digits);
  /** The Create alert dialog at `price`: ⌥A's, the menu's and the head's (the last). */
  const alertAt = (price: number) => {
    if (item && last) openAlert({ deskId, symbol: item, price, digits, step: orderTick(spec, digits, price) });
  };
  /** The Create alert dialog on drawing `o`, its kind's conditions; null when `noDrawingAlert` says why. */
  const drawingAlert = (o: DrawnObject): AlertAsk | null => {
    const shape = alertShape(o);
    if (!shape || !item || !last || noDrawingAlert(o, bricked)) return null;
    const price = o.kind === "horizontal" ? o.price : lastC();
    return { deskId, symbol: item, price, digits, step: orderTick(spec, digits, price), drawing: { id: o.id, shape } };
  };
  // A forming daily bar counts to its session's close, which the kernel's calendar holds.
  const sessionPath = last?.closed === false && streams(bars.data?.liveness) && timeframe === "D" && !bricked ? closePath(cls, sessionDay(last.t), symbol ?? "") : null;
  const sessionEnd = useNode<CalendarNode>(sessionPath).data?.sessions[0]?.close_utc ?? null;
  const barEnd = closesAt(last, timeframe, sessionEnd, bars.data?.liveness, bars.data?.delay_s);
  const counting = look.countdown && barEnd !== null;
  // The extended-session tag: see `extendedTagged`.
  const market = useMarket(cls, symbol ?? "");
  const extState = market.market?.market;
  const extOn = !bricked && extendedTagged(extState, bars.data?.session, isDaily(timeframe));
  // A trading chart's too: ⇧B and ⇧S send off a quoted side alone.
  const quote = useQuote(item ?? "", extOn || look.bid_ask_value || look.bid_ask_line || chartOrders.kinds.length > 0);
  // The kernel's day for the symbol: Status line › Last day change values, and whether its quote is delayed.
  const [day] = useQuotes(item && QUOTED.has(cls) ? [item] : []);
  // The legend's D: the bars' feed's delay, else the quote's (a keyless future's bars come off history while its quote
  // streams 10 min late). The axis's beside the last price is the last bar's close: the quote's delay only where the
  // bars are not live themselves.
  const barsLate = bars.data?.liveness === "delayed";
  const quoteDelay = !barsLate && day?.delayed ? (day.delay ?? { provider: null, delay_s: null }) : null;
  const paneDelay = barsLate ? { provider: bars.data?.source ?? null, delay_s: bars.data?.delay_s ?? null } : bars.data?.liveness === "live" ? null : quoteDelay;
  const trade = quote.trade;
  const ext = extOn && market.calendar ? extendedAt(market.now, trade, cls, market.calendar) : null;
  /** The bar Lock vertical cursor line by time pinned. */
  const lockedI = () => (lockedT !== null && rows.length > 1 ? Math.round(indexOf(rows, lockedT)) : null);
  /** The bar the legend reads: the crosshair's, the locked line's, or the row an order drag holds; null for the last. */
  const hovered = () => (ordering !== false ? ordering : (lockedI() ?? (aimed.current && aimed.current.i < rows.length ? aimed.current.i : null)));
  const point = usePoint(deskId, paneId);
  const takeawayLevels = levelsOf(useNode<TakeawayNode>(`desk/${deskId}/takeaway`).data, deskId, paneId);
  const pointBar = point && alive ? peerIndex(rows, point.time, point.time + 1) : null;
  /** The point's x: off the left before the first bar, off the right past the last bar's span. */
  const pointX = () =>
    pointBar === null ? -Infinity : pointBar === rows.length - 1 && point!.time >= barSpan(rows, pointBar, timeframe)![1] ? Infinity : x(pointBar);
  const zone = useDisplayTz();
  const fillDay = useMemo(() => new Intl.DateTimeFormat("en-CA", { timeZone: zone }), [zone]);
  const daily = isDaily(timeframe);
  // Sibling panes read the watched chart; `hover` through a ref, so a publish is a structural change only.
  const hoverNow = useRef(hovered);
  hoverNow.current = hovered;
  const fmtNow = useRef(fmt);
  fmtNow.current = fmt;
  const alertNow = useRef(() => {});
  alertNow.current = () => alertAt(lastC());
  const zOf = new Map(entries.map((entry, k) => [entry.id, bodies[k]?.z_index ?? 0]));
  const scopeOf = new Map(entries.map((entry, k) => [entry.id, bodies[k]?.scope?.kind ?? "desk"]));
  // The tree's drawings and stack, one object while their ids, groups, scopes and panes hold.
  const treeKey = `${every.objects.map((o) => `${o.id}:${groupOf(o.id) ?? ""}:${scopeOf.get(o.id)}`).join()}|${JSON.stringify(stack)}`;
  const treeHeld = useRef<{ key: string; objects: DrawnObject[]; stack: StackPane[]; groupOf: typeof groupOf; scopeOf: typeof scopeOf } | null>(null);
  if (treeHeld.current?.key !== treeKey) treeHeld.current = { key: treeKey, objects: every.objects, stack, groupOf, scopeOf };
  const tree = treeHeld.current;
  useEffect(() => {
    const { objects, stack, groupOf, scopeOf } = tree;
    const drawingsOf = (ids: string[]) => objects.filter((o) => ids.includes(o.id));
    refocus.current = null;
    if (!watched) return;
    const titled = (id: string) => {
      const one = indicators.find((other) => other.id === id);
      return one ? panelTitle(titleOf(one.meta, one.name)) : id;
    };
    const binds = byBinding(indicators);
    // Each stack pane's indicators: its strip is its place among the panes that are not the price's.
    const placeOf = (k: number) => (stack[k]!.main ? -1 : stack.slice(0, k).filter((one) => !one.main).length);
    const panes: TreeRow[][] = stack.map((one, k) => {
      const head: TreeRow[] = [
        ...(one.main ? [{ id: "series", kind: "series" as const, title: `${symbol ?? ""}${listing.exchange ? ` · ${listing.exchange}` : ""}${timeframe ? `, ${intervalWord(timeframe)}` : ""}` }] : []),
        ...binds.filter(({ outputs }) => strips[outputs[0]!.n] === placeOf(k)).map(({ id }) => ({ id, kind: "indicator" as const, title: titled(id) })),
      ];
      if (!one.main) return head;
      return stacked(head, objects.map((o) => ({ id: o.id, kind: "drawing" as const, title: o.text?.title ?? "", tool: toolOfObject(o), group: groupOf(o.id), scope: scopeOf.get(o.id) })));
    });
    const banded = bandIds(indicators);
    const groups = binds.map(({ id, outputs }) => {
      const study = looks[outputs[0]!.n]?.study;
      return {
        id,
        title: titled(id),
        outputs: outputs.map(({ indicator, n }, k) => ({
          name: study?.outputs?.[k] ?? indicator.name,
          color: looks[n]?.color ?? colours.current![n % colours.current!.length]!,
          v: indicator.v,
          format: banded.has(id) ? ("volume" as const) : strips[n]! < 0 ? ("price" as const) : ("value" as const),
          ...(banded.has(id) && indicator.kind === "histogram" && indicator.colors ? { colors: indicator.colors } : {}),
        })),
      };
    });
    const flip = (set: ReadonlySet<string>, id: string) => (set.has(id) ? new Set([...set].filter((one) => one !== id)) : new Set([...set, id]));
    const next: Focused = {
      chart,
      panes,
      hidden: new Set([...eyes, ...owned.hidden]),
      locked: owned.locked,
      selected,
      toggle: (id) => (objects.some((o) => o.id === id) ? toggleOwn("hidden", id) : setHidden((was) => flip(was, id))),
      lock: (id) => toggleOwn("locked", id),
      select: (id) => objects.some((o) => o.id === id) && setSelection([id]),
      clone: (ids) => void paste(drawingsOf(ids).map(copyOf)),
      copy: (ids) => void (copied = drawingsOf(ids).map(copyOf)),
      title: [symbol ?? "", timeframe && intervalWord(timeframe), listing.exchange].filter(Boolean).join(" · "),
      symbol: symbol ?? "",
      item: item ?? "",
      exchange: listing.exchange,
      description: listing.description,
      timeframe,
      rows,
      groups,
      daily,
      zone,
      price: (value) => fmtNow.current(value),
      cursor,
      hover: () => hoverNow.current(),
      alert: () => alertNow.current(),
    };
    // A tick rewrites the rows' last in place: the same rows, told again (`ticked`).
    refocus.current = () => setFocused({ ...next });
    setFocused(next);
  }, [watched, chart, tree, indicators, looks, eyes, owned, selected, symbol, timeframe, listing.exchange, listing.description, rows, daily, zone, cursor]);
  useEffect(() => (watched ? () => setFocused(null, chart) : undefined), [watched, chart]);
  // Not gated on `session`: bands follow the rows held, whichever session they were loaded in.
  const calendar = useNode<CalendarNode>(daily || bricked ? null : calendarPath(rows, cls, symbol ?? "")).data;
  // 1D's future runs on the calendar's sessions, its holidays skipped, on the time axis and the event badges alike.
  const aheadDays = useNode<CalendarNode>(timeframe === "D" && !bricked ? aheadPath(rows, cls, symbol ?? "") : null).data;
  const ahead = useMemo(() => aheadDays?.sessions.map((one) => one.date) ?? [], [aheadDays]);
  const aheadT = useMemo(() => ahead.map((day) => Date.parse(`${day}T00:00Z`) / 1000), [ahead]);
  const bands = useMemo(() => (daily || bricked ? [] : sessionBands(rowsNow, cls, calendar)), [rowsNow, daily, bricked, cls, calendar]);
  const dayClose = bricked ? null : (bars.data?.prev_close ?? null);
  /** The session breaks: intraday only, as its Session breaks is disabled on D, W and M. */
  const breakable = intraday(timeframe) && !bricked;
  const sessionPick = useSession(chart);
  const breaks = useMemo(() => (look.session_breaks && breakable ? sessionBreaks(rowsNow, cls, bars.data?.session, calendar) : []), [rowsNow, look.session_breaks, breakable, cls, bars.data?.session, calendar]);
  // The kernel's over the shown bars (`chart/profile`), so bricks hide it; a camera frame renders the pane while it shows,
  // and the last window's profile stays drawn while the next is read.
  const profileAt = profiling && !bricked ? profileSpan(rows, visible.i0, visible.i1) : null;
  // Read on the settled window: a pan reads once it rests, not on every frame.
  const profilePath = useSettled(profileAt ? `${chart}/profile?from=${profileAt.from}&to=${profileAt.to}` : null, 250);
  const profiled = useQuery({ queryKey: ["read", profilePath], queryFn: ({ signal }) => read(profilePath!, signal) as Promise<ProfileNodeRead>, enabled: profilePath !== null, placeholderData: keepPreviousData });
  const profileRead = profilePath !== null ? (profiled.data?.profile ?? null) : null;
  const profile = useMemo(() => numberedProfile(profileRead), [profileRead]);
  const profileMost = profile ? Math.max(...profile.up.map((v, k) => v + profile.down[k]!)) : 0;

  /** What the axes draw over the camera as it stands: computed once a frame, whoever asks first. */
  const axesFor = useRef<{ cam: Camera | null; axes: ReturnType<typeof scaleAxes> | null }>({ cam: null, axes: null });
  const scaleAxes = () => {
    const { visible, y, stripYs } = cam.current;
    const lastY = last ? y(lastC()) : null;
    const thirtySeconds = mode === "linear" && spec.price_format === "32nds" && spec.tick !== null;
    const [d0, d1] = y.lin.domain() as [number, number];
    const priceTick = axisTick(spec, d0, d1);
    const ticked = !alive ? [] : thirtySeconds ? thirtySecondsTicks(y.lin, spec.tick!) : scaleTicks(y, zero, priceTick);
    // A set Precision ticks only on its own step, as a min move does.
    const prices = look.precision === null || mode !== "linear" ? ticked : ticked.filter((p) => Math.abs(p * 10 ** shownDigits - Math.round(p * 10 ** shownDigits)) < 1e-6);
    const bold = scaleBold(y, prices, zero, thirtySeconds ? thirtySecondsStep(stepOf(y.lin), spec.tick!) : undefined, priceTick);
    const priceLabel = !rebasing(mode) && spec.price_format === "32nds" ? fmt : scaleFormat(y, prices, shownDigits, zero, false);
    const priceText = rebasing(mode) ? scaleFormat(y, prices, shownDigits, zero) : fmt;
    // A strip's values are not prices: its labels carry the study precision, two places, bold as its axis's
    // (RSI's 50), volume's its 30.00 M, a stated unit's as a card prints it.
    const panels = panelsOf(indicators, strips, hidden);
    const stripTicks = alive
      ? stripYs.map((sy, k) => {
          const ticks = visible.strips[k]!.h > 0 ? scaleTicks(sy, 1) : [];
          const volumes = band?.strip === k;
          const panel = panels.find((one) => one.k === k);
          const bold = volumes || sy.mode === "log" ? new Set<number>() : boldTicks(ticks, stepOf(sy.lin));
          return { sy, ticks, label: volumes ? volume : panel ? panelTick(panel.bars, fmt) : (unitFormat(indicators, strips, k, fmt) ?? scaleFormat(sy, ticks, 2, 1, false)), bold };
        })
      : [];
    // The last visible bar while the last is scrolled off the right: its close, volume and indicator values in
    // outlined tags.
    const seen = alive && !bricked ? Math.min(rows.length - 1, Math.floor(visible.i1)) : -1;
    const edgeI = seen >= 0 && seen < rows.length - 1 ? seen : null;
    const tagBar = edgeI ?? rows.length - 1;
    // The indicator value labels: each series' last visible value, in its last bar's colour, over the ticks; an
    // overlay's on the price scale at its own price.
    const studyTags = alive && look.indicator_value_labels
      ? lastTags(toSeries(indicators, hidden, strips), tagBar).flatMap(({ n, strip, value }) => {
          const at = strip < 0 ? y(value) : stripYs[strip]!(value);
          const s = visible.strips[strip];
          return (strip < 0 ? inPrice(at) : s!.h > 0 && at >= s!.top && at <= s!.top + s!.h)
            ? [{ key: n, at, text: strip < 0 ? priceText(value) : stripTicks[strip]!.label(value), name: indicators[n]!.name, color: valueColour(indicators[n]!, tagBar, looks[n]?.color ?? colours.current![n % colours.current!.length]!), edge: edgeI !== null }]
            : [];
        })
      : [];
    const times = alive ? timeTicks(rows, visible.i0, visible.i1, plot.w, timeframe, (i) => x(i), zone, aheadT, bricked) : [];
    // The high and low price labels over the window, off on bricks.
    const extremes = alive && !bricked && !seriesHidden ? hiLo(rows, visible.i0, visible.i1) : null;
    const hilo = extremes
      ? (["high", "low"] as const)
          .map((side) => ({ side, ...extremes[side], at: y(extremes[side].price), tagAt: y(extremes[side].price) }))
          .filter(({ at }) => inPrice(at))
      : [];
    const extAt = alive && ext ? { ...ext, at: y(ext.price), tagAt: y(ext.price) } : null;
    const extTag = extAt && inPrice(extAt.at) ? extAt : null;
    const edgePrice = priced && look.last_value && !seriesHidden ? edgeClose(rows, edgeI, lastC(), priceText) : null;
    const edgeAt = edgePrice !== null ? y(edgePrice) : null;
    const edge = edgeAt !== null && inPrice(edgeAt) ? { price: edgePrice!, up: upAt(edgeI!), at: edgeAt, tagAt: edgeAt } : null;
    // The previous day's close and the quote's bid and ask, each a tag and a line where its switch is on.
    const levels = (
      [
        ["prev", dayClose, look.prev_close_value, look.prev_close_line],
        ["ask", quote.ask, look.bid_ask_value, look.bid_ask_line],
        ["bid", quote.bid, look.bid_ask_value, look.bid_ask_line],
      ] as const
    ).flatMap(([key, price, tag, line]) => (alive && price !== null && (tag || line) && inPrice(y(price)) ? [{ key, price, tag, line, at: y(price), tagAt: y(price) }] : []));
    // The volume value tag: the last visible bar's volume at its column's top, outlined unless it is the last bar's.
    const volI = edgeI ?? rows.length - 1;
    const v = alive && band && (band.strip < 0 ? layout.price : visible.strips[band.strip]!).h > 0 ? band.values[volI] : null;
    const volAt = band && v ? (band.strip >= 0 ? stripYs[band.strip]!(v) : layout.price.top + layout.price.h * (1 - (volumeBand(layerOver) * v) / band.top(visible.i0, visible.i1))) : 0;
    const vol = band && v && look.indicator_value_labels && !footing ? { text: volume(v), color: unblended(band.colors?.[volI]), edge: edgeI !== null, at: volAt, tagAt: volAt } : null;
    const layerTagList = alive ? layerTags(shownLayers, layerScales) : [];
    // The shown tags stack past the last tag and each other, Post nearest it (High / last / Post).
    const stacking = [
      ...(extTag && look.ext_value ? [{ tag: extTag, tie: 1 as const }] : []),
      ...(edge ? [{ tag: edge, tie: -1 as const }] : []),
      ...levels.filter(({ tag }) => tag).map((tag) => ({ tag, tie: tag.key === "ask" ? (-1 as const) : (1 as const) })),
      ...layerTagList.map((tag) => ({ tag, tie: 1 as const })),
      ...(look.high_low_value ? hilo.map((tag) => ({ tag, tie: tag.side === "high" ? (-1 as const) : (1 as const) })) : []),
      // The volume band on the price pane: its tag stacks clear of the price's, placed last so they hold their prices.
      ...(vol && band!.strip < 0 ? [{ tag: vol, tie: 1 as const }] : []),
    ];
    // No overlapping labels off: each tag at its own price.
    if (look.no_overlap) stackTags(
      stacking.map(({ tag, tie }) => ({ at: tag.at, tie })),
      priced && look.last_value && !kept ? lastY : null,
      counting,
      layout.price.top,
      layout.price.top + layout.price.h,
    ).forEach((at, i) => (stacking[i]!.tag.tagAt = at));
    // The price area's foot rows, each named in the gutter at its row: the band is not at the prices a tick there would read.
    const footNames = alive && volStrip < 0 ? footLabels(feet.map((one) => ({ rows: one.rows, foot: footNow.bands.get(one.id) ?? null })), footY) : [];
    // A tag draws over the tick label under it: those labels are not drawn (the grid and the axis's width keep every tick).
    const spans = [
      ...footNames.map(({ top, bottom }) => ({ a: top, b: bottom })),
      ...stacking.map(({ tag }) => tagSpan(tag.tagAt)),
      ...(vol && band!.strip >= 0 ? [tagSpan(vol.tagAt)] : []),
      ...studyTags.map(({ at }) => tagSpan(at)),
      ...(priced && last && lastY !== null && look.last_value && !seriesHidden && !kept ? [tagSpan(lastY, counting)] : []),
      ...orderTags.map(({ price, lift }) => tagSpan(Math.round(y(price)) + lift)),
    ];
    const drawn = clearOfTags(prices, y, spans);
    const stripDrawn = stripTicks.map(({ sy, ticks }) => clearOfTags(ticks, sy, spans));
    /** The crosshair's reading at `py`: a price, or the value of the strip it is in. */
    const crossValue = (py: number) => {
      const k = visible.strips.findIndex((s) => py >= s.top && py <= s.top + s.h);
      if (k < 0) return priceText(y.invert(py));
      const value = stripYs[k]!.invert(py);
      return band?.strip === k ? volume(value) : value.toFixed(digits);
    };
    // Every label the axis can show: its ticks, the last and the window's high and low, its indicators' and layers' tags, and the ends of the price
    // region, which bound the crosshair's and any order tag's text.
    const labels = alive
      ? [
          ...prices.map(priceLabel),
          ...stripTicks.flatMap(({ ticks, label }) => ticks.map(label)),
          ...(last ? [priceText(lastC())] : []),
          ...(look.high_low_value ? hilo.map(({ price }) => priceText(price)) : []),
          ...(extTag && look.ext_value ? [priceText(extTag.price)] : []),
          ...(edge ? [priceText(edge.price)] : []),
          ...levels.filter(({ tag }) => tag).map(({ price }) => priceText(price)),
          priceText(y.invert(layout.price.top)),
          priceText(y.invert(layout.price.top + layout.price.h)),
          ...(vol ? [vol.text] : []),
          ...studyTags.map(({ text }) => text),
          ...layerTagList.map(({ text }) => text),
        ]
      : [];
    return { lastY, priceTick, prices, drawn, stripDrawn, bold, priceLabel, priceText, stripTicks, studyTags, times, hilo, extTag, edge, levels, layerTagList, crossValue, labels, vol, footNames };
  };
  const axes = () => {
    if (axesFor.current.cam !== cam.current) axesFor.current = { cam: cam.current, axes: scaleAxes() };
    return axesFor.current.axes!;
  };
  axesFor.current.cam = null;

  // ── the frame painters: what moves with the camera or the crosshair, written outside React ──
  const xh = { v: useRef<HTMLDivElement>(null), h: useRef<HTMLDivElement>(null), p: useRef<HTMLSpanElement>(null), t: useRef<HTMLSpanElement>(null) };
  /** The camera's DOM writes: the renderer's view, the attributes the walk reads, and the price axis's width. */
  const paintCamera = () => {
    const { visible } = cam.current;
    // Never before the rebuild gave this renderer its marks, nor for a render that moved nothing:
    // `setView` rebuilds the drawn objects, and before the marks it draws an empty line.
    const key = JSON.stringify(visible);
    if (engine && viewed.current.engine === engine && key !== viewed.current.key) {
      viewed.current.key = key;
      engine.setView(drawnView(visible, flip));
    }
    const [box, el] = [overlay.current, canvas.current];
    if (!box || !el) return;
    box.dataset.i0 = visible.i0.toFixed(2);
    box.dataset.i1 = visible.i1.toFixed(2);
    el.dataset.barW = (x(1) - x(0)).toFixed(2);
    if (alive) el.dataset.lastX = x(rows.length - 1).toFixed(1);
    else delete el.dataset.lastX;
    if (hlines.length) el.dataset.hlineY = String(PAD.top + y(hlines[0]!.price));
    else delete el.dataset.hlineY;
    const reset = box.querySelector<HTMLElement>('[data-eid="pane.nav.reset"]');
    if (reset) reset.dataset.on = String(manual.current !== null || !time.isDefault());
    const tick = box.querySelector(".axis-p .tk:not(.b)") ?? box.querySelector(".axis-p .tk");
    const labels = axes().labels;
    let width = priceW;
    if (tick && labels.length) {
      // Every digit as 0, so the width holds while the labels' digits change; the countdown under the last tag counts.
      const all = barEnd === null ? labels : [...labels, timeLeft(barEnd, Date.now() / 1000)];
      const measured = axisWidth(all.map((text) => text.replace(/\d/g, "0")), (text) => textWidth(tick, text));
      // Narrower only once the camera has settled: a tag's digits coming and going mid-pan, mid-glide or mid-scale never move the plot.
      const moving = settle.current !== null || time.gesturing || glide.current !== null || priceDrag.current || priceWheel.current !== null;
      width = axisHold.width(priceW, measured, moving);
      if (width !== priceW) setPriceW(width);
    }
    // The settle's commit is the window shown at the width it measured: a new width renders first, and commits on that paint.
    if (owed.current && width === priceW) {
      owed.current = false;
      void commit();
    }
  };
  /** The crosshair's DOM writes: its lines and tags, or another pane's time on this one's bar. */
  const paintCursor = () => {
    const box = overlay.current;
    if (!box) return;
    box.dataset.crossI = String(hovered() ?? -1);
    const at = ordering === false && alive ? aimed.current : null;
    // A press there grabs a drawing: the hand, and its fist while one is dragged (chart.css).
    const grab = at && tool === "cursor" && strip.pointer !== "eraser" && inPrice(at.py) && overObject(shown, at.px, at.py, { x, y, ...edgeNow() }, stuck) !== null;
    const over = g.reshape || dragging ? "grabbing" : grab ? "line" : "";
    if (box.dataset.over !== over) box.dataset.over = over;
    const pointer = pointerNow();
    const peerAt =
      aimed.current === null && crossSync && alive && pointer.from !== paneId && pointer.t !== null && pointer.end !== null
        ? peerIndex(rows, pointer.t, pointer.end)
        : null;
    const { visible } = cam.current;
    const peer =
      peerAt !== null && peerAt >= visible.i0 && peerAt <= visible.i1 && pointer.t! < barSpan(rows, peerAt, timeframe)![1] ? peerAt : null;
    const locked = lockedI();
    box.dataset.lockedI = String(locked ?? -1);
    const bar = locked ?? (at ? at.i : peer);
    const show = (el: HTMLElement, on: boolean) => (el.style.display = on ? "" : "none");
    const [v, h, p, t] = [xh.v.current!, xh.h.current!, xh.p.current!, xh.t.current!];
    show(v, bar !== null);
    show(h, at !== null);
    show(p, at !== null);
    show(t, bar !== null && rows[bar] !== undefined);
    if (bar !== null) {
      v.style.left = `${x(bar)}px`;
      if (peer !== null) v.dataset.eid = "pane.crosshair.peer";
      else delete v.dataset.eid;
      if (rows[bar]) {
        t.style.left = `${Math.round(x(bar))}px`;
        t.textContent = stampOf(rows[bar]!.t, daily, zone, look.day_of_week);
      }
    }
    if (at) {
      h.style.top = `${at.py}px`;
      h.style.setProperty("--x", `${x(at.i)}px`);
      p.style.top = `${Math.round(at.py)}px`;
      p.textContent = axes().crossValue(at.py);
    }
  };
  painter.current = (moved) => {
    const tick = ticked.current;
    ticked.current = false;
    if (moved || tick) {
      const was = cam.current.visible;
      cam.current = fit();
      // The bars move under a still pointer (←, →): the crosshair keeps the pointer's x and reads the bar now there.
      const at = aimed.current;
      // A keyed crosshair stays on its bar, found again by time as bars read on before it; gone, it clears unsaid.
      const keyedAt = at?.keyed ? keyedIndex(rows, at.keyed, keyedSeries) : null;
      if (at?.keyed && keyedAt === null) aim(null);
      else if (at?.keyed && keyedAt !== null) {
        const [px, py] = [x(keyedAt), y(rows[keyedAt]!.c)];
        if (keyedAt !== at.i || px !== at.px || py !== at.py) aim({ ...at, i: keyedAt, px, py });
      } else if (at) {
        const i = Math.round(x.invert(at.px));
        if (i !== at.i) aim(i >= 0 ? { ...at, i } : null);
      }
      paintCamera();
      engine?.draw();
      // What only a render redraws: the profile over the new window, a percent scale's new zero.
      if (profileAt || (rebasing(mode) && zeroOf(rows, cam.current.visible.i0) !== zeroAt)) redraw();
      if (moved || !sameView(was, cam.current.visible)) camera.fire();
      retouched.fire();
    }
    paintCursor();
    cursor.fire();
    if (tick) refocus.current?.();
    if (aimMoved.current) {
      aimMoved.current = false;
      tell();
    }
  };
  useLayoutEffect(() => {
    paintCamera();
    paintCursor();
  });
  useEffect(() => subscribePointer(() => touch(false)), [touch]);

  const fills = useNode<Fill[]>(account ? `trading/${account.id}/fills` : null);
  const trades = useMemo(() => {
    if (!alive || !symbol) return [];
    return (fills.data ?? [])
      .filter((fill) => spell(fill.instrument) === symbol)
      .map((fill) => {
        const i = Math.min(Math.max(atOrAfter(rowsNow, fill.at), 0), rowsNow.length - 1);
        return { fill, i, row: rowsNow[i]! };
      });
  }, [fills.data, symbol, rowsNow, alive]);

  /**
   * With the cursor, a click on the price plot picks the drawing under it, or
   * none, and the Eraser removes it; a one-click tool draws there, the
   * horizontal line as the axis menu's does, and the tool drops back.
   */
  const onClick = (event: React.MouseEvent<HTMLDivElement>) => {
    if (gestured.current) {
      gestured.current = false;
      return;
    }
    if ((event.target as Element).closest(`.pane-hud, .pane-btns, .orders, .axcross, .orderline, .alertline, .handle, input.text-note, ${CHROME}`)) return;
    const box = event.currentTarget.getBoundingClientRect();
    const px = event.clientX - box.left - inset.left;
    const py = event.clientY - box.top - PAD.top;
    if (!inPrice(py) || px < 0 || px > plot.w) return;
    // The bar under the pointer, a projected one past either end included, and the scale's price there.
    if (pickHere && rows.length) return pickAt(barTime(rows, Math.round(x.invert(px))), Number(y.invert(py).toFixed(digits)));
    if (tool === "cursor") {
      const hit = noteAt(event) ?? hitObject(shown, px, py, { x, y, ...edgeNow() });
      if (strip.pointer === "eraser") {
        if (!hit) return;
        // Cmd/Ctrl erases only the part of a brush stroke under the pointer, the partial erase.
        const o = shown.find((one) => one.id === hit);
        const parts = cmdOf(event) && o?.kind === "drawing" ? erased(o.points.map((p) => ({ x: x(p.i), y: y(p.price) })), px, py, 8) : null;
        const scope = bodyOf(hit)?.scope?.kind;
        const posts =
          o?.kind === "drawing" && parts && (o.tool === "brush" || o.tool === "highlighter")
            ? eraseRuns(chart, hit, parts.map((part) => part.map((k) => anchorOf(o.points[k]!))), styleOf(hit), { tool: o.tool, ...(scope ? { scope } : {}) })
            : [deleteObject(chart, hit)];
        // One after another on the list's chain: the stroke leaves and its runs show as ghosts at once.
        void deleteDrawing(chart, hit, posts[0]!);
        for (const post of posts.slice(1)) void placed(post);
        return pick(null);
      }
      if (!cmdOf(event)) return pick(hit);
      if (hit) setSelection((was) => (was.includes(hit) ? was.filter((id) => id !== hit) : [...was, hit]));
      return;
    }
    if (tool === "text") {
      setNoting({ at: pointAt(px, py), id: null, text: "" });
      return toolDone();
    }
    const one = drawingOf(tool);
    if (one && !drawnOf(tool)) {
      drawAt(one, endAt(px, py, null, false, cmdOf(event)));
      return toolDone();
    }
    if (tool === "long" || tool === "short") {
      // One click: entry here, a stop a twentieth of the visible prices away, the target twice that, 20 bars wide.
      toolDone();
      const p = pointAt(px, py);
      const snap = (price: number) => Number((Math.round(price / tick) * tick).toFixed(digits));
      const d = Math.max(snap(POS_RISK * (fromSpace(mode, visible.p1) - fromSpace(mode, visible.p0))), tick);
      const entry = snap(p.price);
      const up = tool === "long" ? 1 : -1;
      return place(addPosition(chart, tool, anchorOf({ ...p, price: entry }), barTime(rows, p.i + POS_BARS), snap(entry - up * d), snap(entry + 2 * up * d), lineStyle()));
    }
    if (tool === "vline") {
      place(addDrawing(chart, { kind: "vertical", payload: { anchor: { kind: "time_only", time: barTime(rows, Math.round(x.invert(px))) } } }, lineStyle()));
      return toolDone();
    }
    if (tool !== "hline") return;
    place(addHorizontal(chart, Number(y.invert(py).toFixed(digits)), lineStyle()));
    toolDone();
  };

  /** Enter or a click elsewhere posts the text, new or edited; an empty one, like Escape, posts nothing. */
  const endNote = (post: boolean) => {
    if (!editing.current) return;
    editing.current = false;
    const text = noting?.text.trim() ?? "";
    if (post && noting && text) {
      if (noting.id) {
        if (text !== every.objects.find((o) => o.id === noting.id)?.label) void relabelDrawing(chart, noting.id, text);
      } else
        place(
          noting.tool
            ? addDrawing(chart, { kind: "drawing", payload: { points: (noting.points ?? [noting.at]).map(anchorOf) } }, lineStyle(noting.tool), { tool: noting.tool, label: text })
            : addText(chart, anchorOf(noting.at), text, lineStyle()),
        );
    }
    setNoting(null);
    overlay.current?.focus();
  };

  /** Alt+G's date, centred at the window's width: on the loaded bars at once, else through the older-history read. */
  const goTo = (t: number): string | null => {
    const box = overlay.current;
    if (!box || rows.length < 2 || !Number.isFinite(t)) return null;
    const first = extent.current?.first_utc ?? rows[0]!.t;
    if (t < first) return `The feed has no bars before ${(daily ? SESSION_DATE : fillDay).format(first * 1000)}`;
    box.focus();
    const [i0, i1] = time.window();
    const half = (i1 - i0) / 2;
    const i = indexOf(rows, t);
    if (i >= 0) {
      time.frame(i - half, i + half);
      cameraMove(true);
      return null;
    }
    const [t0, t1] = [timeAt(rows, i - half), timeAt(rows, i + half)];
    pinned.current = { identity, t0, t1 };
    const range = { start: Math.round(t0), end: Math.round(Math.min(t1, rows.at(-1)!.t)) };
    asked.current = asking(asked.current, range, identity, Date.now());
    void verb(`${chart}/set_visible_range`, { pane_id: paneId, from: range.start, to: range.end }).then((answer) => {
      onRange(answer.status, range.start);
    });
    return null;
  };
  const onRange = (status: number, from: number) => {
    setRangeStatus(status);
    if (status === 202) setLoading({ from, at: Date.now() });
  };
  const api: PaneApi = {
    style,
    setStyle: (style) => pickView({ style }),
    goTo,
    // A preset's or Go to's range is followed even where the kernel held it already, or this page asked for one around it.
    onRange: (status, from) => {
      onRange(status, from);
      if (status !== 200 && status !== 202) return;
      asked.current = [];
      if (followed.current !== null) followed.current = "";
      if (status === 200) followRange.current();
    },
    start: () => (rows.length ? rows[Math.min(Math.max(Math.ceil(time.window()[0]), 0), rows.length - 1)]!.t : null),
    alert: () => alertAt(lastC()),
  };
  useEffect(() => register?.(paneId, api));
  useEffect(() => () => register?.(paneId, null), []);

  /** Each pane's words for its separator's name: the price's, else its indicators' names. */
  const paneNames = resolved.map((one) => {
    if (one.main) return "Price";
    const found = (id: string) => indicators.find((other) => other.id === id);
    return one.indicators.map((id) => titleOf(found(id)?.meta, found(id)?.name ?? id).name).join(", ");
  });
  /** Remove pane: its indicators removed, each an undo away; the stack keeps their place for it. */
  const deletePane = (k: number) => {
    for (const id of stack[k]!.indicators) void send(removeIndicator(chart, id));
  };
  /** Pane `k`'s buttons in order, each shown only where it acts. */
  const paneButtons = (k: number) => {
    const one = stack[k]!;
    const maxed = stack.some((pane) => pane.maximized);
    return [
      // A maximized pane keeps Move pane up beside its Restore; Move pane down hides.
      (!maxed || one.maximized) && k > 0 && { eid: "up", label: "Move pane up", icon: ArrowUp, act: () => postPanes(move(stack, k, -1)) },
      !maxed && k < stack.length - 1 && { eid: "down", label: "Move pane down", icon: ArrowDown, act: () => postPanes(move(stack, k, 1)) },
      !one.main && !maxed && { eid: "close", label: "Remove pane", icon: TrashGlyph, act: () => deletePane(k) },
      collapsible(stack, k) && { eid: "collapse", label: "Collapse pane", icon: ChevronsDownUp, act: () => postPanes(toggleCollapse(stack, k)) },
      one.collapsed && { eid: "restore", label: "Restore pane", icon: ChevronsUpDown, act: () => postPanes(toggleCollapse(stack, k)) },
      !one.maximized && { eid: "maximize", label: "Maximize pane", icon: MaximizePane, act: () => postPanes(toggleMaximize(stack, k)) },
      // The Restore is its Maximize glyph inverted.
      one.maximized && { eid: "minimize", label: "Restore pane", icon: MaximizePane, act: () => postPanes(toggleMaximize(stack, k)) },
    ].filter((button) => button !== false);
  };
  /** The legend's Move to for indicator `id`: four, each only where it moves something. */
  const movesOf = (id: string) => {
    const k = stack.findIndex((pane) => pane.indicators.includes(id));
    // Lock indicators holds every indicator in its pane.
    if (k < 0 || strip.lockIndicators) return [];
    // A subplot's values are not prices: it joins no price pane.
    const subplot = indicators.find((one) => one.id === id)?.pane === "subplot";
    const into = (j: number) => j >= 0 && j < stack.length && !(subplot && stack[j]!.main);
    const leaves = stack[k]!.main || stack[k]!.indicators.length > 1;
    return [
      into(k - 1) && { words: "Existing pane above", act: () => postPanes(moveTo(stack, id, "into", k - 1)) },
      into(k + 1) && { words: "Existing pane below", act: () => postPanes(moveTo(stack, id, "into", k + 1)) },
      leaves && { words: "New pane above", act: () => postPanes(moveTo(stack, id, "above", k)) },
      leaves && { words: "New pane below", act: () => postPanes(moveTo(stack, id, "below", k)) },
    ].filter((one) => one !== false);
  };
  /** The hovered pane, or the one whose Manage panes menu is open, while the stack still holds it (a move or delete shrinks it under the pointer). */
  const [managing, setManaging] = useState<number | null>(null);
  const shownAt = managing ?? overPane;
  const buttonsAt = shownAt !== null && shownAt < stack.length ? shownAt : null;
  /** The pane the buttons last stood on, held through their 0.4 s fade out. */
  const [fading, setFading] = useState<number | null>(null);
  useEffect(() => {
    if (buttonsAt !== null) return setFading(buttonsAt);
    const gone = setTimeout(() => setFading(null), FADE_MS);
    return () => clearTimeout(gone);
  }, [buttonsAt]);
  const buttonsOn = buttonsAt ?? (fading !== null && fading < stack.length ? fading : null);
  /** An order's pill group under the buttons' row: its ✕ stays in reach, so the buttons give way. */
  const [buttonsCovered, setButtonsCovered] = useState(false);
  /** The price's pane is drawn: another maximized leaves it 0 tall. */
  const priced = alive && layout.price.h > 0;
  const ordersShown = priced && account && look.orders && !strip.hide.positions;

  const pickedBody = selected ? bodies[entries.findIndex((entry) => entry.id === selected)] : undefined;
  /** The Template ▸ Save as…, Settings… or a double-click's Text the drawing menu last asked its floating bar for. */
  const [drawingAsk, setDrawingAsk] = useState<{ what: Ask; n: number } | null>(null);
  const askDrawing = (what: Ask) => setDrawingAsk((was) => ({ what, n: (was?.n ?? 0) + 1 }));
  /**
   * The drawing menu, each row the floating bar's own act. What the kernel
   * cannot do yet is shown disabled with why: an alert on a kind other than a line, channel, rectangle or vertical, per-interval
   * visibility, and a sync other than the one the drawing was drawn with (its scope).
   */
  const drawingMenu = (id: string) => {
    const o = shown.find((one) => one.id === id);
    if (!o) return null;
    const scope = bodies[entries.findIndex((entry) => entry.id === id)]?.scope?.kind ?? "desk";
    // Every body read first: an unread drawing's place is unknown, so Visual order waits.
    const layers = bodies.every((one) => one !== undefined) ? entries.map((entry) => ({ id: entry.id, z: zOf.get(entry.id) ?? 0 })) : [];
    // A trend line is named `trendline` here; the rest by the strip's name.
    const name = o.kind === "trendline" ? "trendline" : (toolNamed(toolOfObject(o))?.name ?? "drawing").toLowerCase();
    const level = drawingAlert(o);
    const locked = owned.locked.has(id);
    const noAct = "No act changes this yet";
    const syncs = [
      ["pane", "No sync"],
      ["desk", "Sync in layout"],
      ["global", "Sync globally"],
    ] as const;
    return (
      <>
        <Item icon={AlertGlyph} keys="alert" eid="pane.menu.draw.alert" disabled={!level} title={noDrawingAlert(o, bricked) ?? undefined} onClick={() => level && openAlert(level)}>
          {`Add alert on ${name}…`}
        </Item>
        <Sep />
        <Sub name="Template" eid="pane.menu.draw.template" side="right">
          <Item eid="pane.menu.draw.template.save" onClick={() => askDrawing("save")}>
            Save as…
          </Item>
          <Item
            eid="pane.menu.draw.template.default"
            onClick={() => void restyleDrawing(chart, id, lineStyle(o.kind === "drawing" ? o.tool : undefined))}
          >
            Apply default
          </Item>
        </Sub>
        <Sub name="Visual order" eid="pane.menu.draw.order" icon={LayersGlyph} side="right">
          {VISUAL.map(([act, words]) => (
            <Item
              key={act}
              eid={`pane.menu.draw.order.${act}`}
              disabled={reorder(layers, id, act) === null}
              title={layers.length === 0 ? "Drawings still loading" : undefined}
              onClick={() => void visualOrder(chart, id, act).then(setOrderSaid)}
            >
              {words}
            </Item>
          ))}
        </Sub>
        <Sub name="Visibility on intervals" eid="pane.menu.draw.intervals" side="right">
          {["Current interval and above", "Current interval and below", "Current interval only"].map((words) => (
            <Item key={words} disabled title="A drawing shows on every interval" onClick={() => {}}>
              {words}
            </Item>
          ))}
          <Item on onClick={() => {}}>
            All intervals
          </Item>
        </Sub>
        <Sep />
        <Item icon={CloneGlyph} keys="cloneDrag" eid="pane.menu.draw.clone" onClick={() => void paste([copyOf(o)])}>
          Clone
        </Item>
        <Item keys="copy" eid="pane.menu.draw.copy" onClick={() => (copied = [copyOf(o)])}>
          Copy
        </Item>
        <Sep />
        {syncs.map(([kind, words]) => (
          <Item key={kind} on={scope === kind} disabled={scope !== kind} title={scope === kind ? undefined : `${noAct}: the drawing keeps the sync it was drawn with`} onClick={() => {}}>
            {words}
          </Item>
        ))}
        <Sep />
        <Item icon={locked ? UnlockGlyph : LockGlyph} eid="pane.menu.draw.lock" onClick={() => toggleOwn("locked", id)}>
          {locked ? "Unlock" : "Lock"}
        </Item>
        <Item
          icon={EyeOffGlyph}
          eid="pane.menu.draw.hide"
          onClick={() => {
            toggleOwn("hidden", id);
            pick(null);
          }}
        >
          Hide
        </Item>
        <Item
          icon={TrashGlyph}
          keys="remove"
          eid="pane.menu.draw.remove"
          onClick={() => {
            remove(id);
            pick(null);
          }}
        >
          Remove
        </Item>
        <Sep />
        <Item icon={Gear} eid="pane.menu.draw.settings" onClick={() => askDrawing("settings")}>
          Settings…
        </Item>
      </>
    );
  };
  /** Drawing `o` as the pane draws it now: where a reshape or a line's drag has it, else moved until its patch renders. */
  const liveOf = (o: DrawnObject): DrawnObject =>
    g.reshape?.base.id === o.id ? g.reshape.shape : g.hline?.id === o.id && o.kind === "horizontal" ? { ...o, price: g.hline.price } : (movedOf(o.id) ?? o);
  /** What every ghost is drawn over, as this render has it. */
  const ghostView = useRef<GhostView>(null!);
  ghostView.current = { x, y, w: plot.w, band: layout.price, edge: edgeNow };
  /** The draft as the pointer last moved it, drawn as the drawing it will be. */
  const draftNow = () => (g.draft ? draftShape(g.draft) : null);
  /** What the selected drawing's box and handles are drawn from: the reshape while one is under way. */
  const outlineNow = () => g.reshape?.shape ?? (picked && liveOf(picked));
  const outline = outlineNow();
  /** A drawing gesture is under way: what draws it listens to `stroke`. */
  const gesturing = g.draft !== null || g.reshape !== null || g.measure !== null || dragging !== null;

  /** The right click's menu at a client point over `target`: the price axis's, the time axis's, else the plot's at that price. */
  const menuAt = (target: Element, clientX: number, clientY: number) => {
    unaim();
    // The axis, or the + chip riding the pointer over it.
    if (alive && target.closest(".axis-p, .axtag, .axis-unit")) return setAxisMenu({ x: clientX, y: clientY });
    if (alive && target.closest(".axis-t")) return setTimeMenu({ x: clientX, y: clientY });
    const box = overlay.current!.getBoundingClientRect();
    const [px, py] = [clientX - box.left - inset.left, clientY - box.top - PAD.top];
    if (!alive || px < 0 || px > plot.w || !inPrice(py) || target.closest(UNZOOMED)) return;
    const id = hitObject(shown, px, py, { x, y, ...edgeNow() });
    // The menu selects the drawing it opens on, its floating bar with it.
    if (id) pick(id);
    const rows = { reset: manual.current !== null || !time.isDefault(), trade: !!(symbol && last), drawings: entries.length > 0, indicators: boundIndicators.length > 0 };
    setMenu({ x: clientX, y: clientY, id, price: Number(y.invert(py).toFixed(digits)), i: Math.round(x.invert(px)), rows });
  };

  /** ⇧T: the ticket on Market, a buy, placing nothing whatever One-click trading says; an open one shut. */
  const ticketKey = () => {
    if (chartOrders.open) void chartOrders.shut();
    else if (last && chartOrders.kinds.length > 0) void chartOrders.order("market", sidePrice(quote, "buy") ?? lastNow(), "Buy", "none").then(setOrderSaid);
  };
  const ticketHeard = useEffectEvent(ticketKey);
  useEffect(() => {
    if (!watched) return;
    const heard = () => ticketHeard();
    window.addEventListener(TICKET, heard);
    return () => window.removeEventListener(TICKET, heard);
  }, [watched]);

  return (
    <div
      className="chart"
      id={plotId}
      ref={overlay}
      role="group"
      aria-roledescription="chart"
      aria-label={symbol === null ? "Chart" : timeframe === null ? symbol : `${symbol}, ${intervalWords(timeframe)}`}
      aria-description="Shift+Left and Shift+Right read bar by bar"
      style={
        {
          "--axis-price": `${priceW}px`,
          "--main-top": `${layout.price.top}px`,
          "--main-below": `${plot.h - layout.price.top - layout.price.h}px`,
          ...lookStyle(look),
          // The legend's fold at 80 % over the ground at the price pane's top.
          ...(groundAt(look, layout.price.top / size.h) && { "--plot-fold": `color-mix(in srgb, ${groundAt(look, layout.price.top / size.h)} 80%, transparent)` }),
        } as CSSProperties
      }
      data-compact={compact ?? undefined}
      data-scale-modes={look.scale_modes}
      data-nav={look.nav_buttons}
      data-main-hidden={layout.price.h === 0}
      data-axis={side}
      data-invert={flip}
      tabIndex={0}
      onBlur={(event) => event.target === event.currentTarget && aimed.current?.keyed && aim(null)}
      data-tool={tool}
      data-pointer={pointerOf(alt, tool !== "cursor", strip.pointer)}
      onClick={mine(onClick)}
      onKeyDown={mine((event) => {
        // A field's own keys are its own, Escape too; so are the drawing strip's arrows.
        if ((event.target as Element).closest("input, textarea, [contenteditable], .tl-dock") !== null) return;
        const edit = editAct(event);
        if (edit === "cancel" && (g.draft || g.reshape || g.measure || tool !== "cursor")) {
          event.preventDefault();
          setDraft(null);
          setReshape(null);
          setMeasure(null);
          setTool("cursor");
          overlay.current?.focus();
          return;
        }
        if (edit === "cancel" && chosen.length) {
          event.preventDefault();
          return pick(null);
        }
        if (edit === "cancel" && aimed.current?.keyed) {
          event.preventDefault();
          return aim(null);
        }
        const cmd = cmdOf(event);
        if ((edit === "delete" || edit === "cut") && chosen.length) {
          if (edit === "cut") copied = shown.filter((o) => chosen.includes(o.id)).map(copyOf);
          event.preventDefault();
          for (const id of chosen) remove(id);
          pick(null);
          return;
        }
        if (edit === "copy" && chosen.length) {
          event.preventDefault();
          copied = shown.filter((o) => chosen.includes(o.id)).map(copyOf);
          return;
        }
        if (edit === "paste" && copied.length) {
          event.preventDefault();
          void paste(copied);
          return;
        }
        const nudge = cmd || event.altKey || !chosen.length ? null : nudgeOf(event.key, event.shiftKey, orderTick(spec, digits, lastC()));
        if (nudge) {
          // One set_anchors a drawing a press, its body patched at once (`drawact.ts`).
          event.preventDefault();
          for (const o of shown.filter((one) => chosen.includes(one.id))) {
            // A vertical has no price: ↑/↓ leave it where it is, unposted.
            if (o.kind === "vertical" && nudge.di === 0) continue;
            const anchors = anchorsOf(moved(o, nudge.di, (price) => Number((price + nudge.dp).toFixed(digits))));
            void moveDrawing(chart, o.id, anchors, setAnchors(chart, o.id, anchors));
          }
          return;
        }
        const [i0, i1] = time.window();
        const act = keyAct(event, i1 - i0, chartOrders.kinds.length > 0 ? quote : null);
        if (act) {
          event.preventDefault();
          if (act === "held") return;
          // A key stops a glide where it is; a key's own move then goes on from there.
          stopGlide(true);
          if (act === "reset") {
            rescale(null);
            resetTime();
          } else if (act === "date") overlay.current?.closest(".pane")?.querySelector<HTMLElement>('[data-eid="bottom.date"]')?.click();
          else if (act === "time") resetTime();
          else if (act === "hideDrawings") hideDrawings();
          else if (act === "first" || act === "last") act === "first" ? time.scrollBars(-Infinity) : time.toLatest();
          else if (typeof act === "object" && "cross" in act) {
            // From the last bar on screen; a step clamps to the bars and past the plot's edge brings the bar in.
            const shownFrom = Math.max(Math.ceil(i0), 0);
            const shownTo = Math.min(Math.floor(i1), rows.length - 1);
            if (shownTo < shownFrom) return;
            const was = aimed.current?.keyed ? keyedIndex(rows, aimed.current.keyed, keyedSeries) : null;
            const i =
              act.cross === "first" ? shownFrom : act.cross === "last" || was === null ? shownTo : Math.min(Math.max(was + act.cross, 0), rows.length - 1);
            if (i < shownFrom || i > shownTo) {
              time.scrollBars(i < shownFrom ? i - shownFrom : i - shownTo);
              cameraMove(true);
            }
            aim({ i, px: x(i), py: y(rows[i]!.c), keyed: keyedOf(rows, i, keyedSeries) });
          }
          else if (act === "fullscreen") fullscreen();
          else if (act === "ticket") ticketKey();
          else if (act === "dom") openPane("ladder");
          else if (typeof act === "object" && "market" in act) {
            // At the side's quote (`keyAct` saw one): never the last close.
            const px = act.market === "Buy" ? quote.ask : quote.bid;
            if (last && px !== null) void chartOrders.order("market", px, act.market).then(setOrderSaid);
          } else if (typeof act === "object" && "unquoted" in act) {
            // In the ticket's words: what is missing, and the last trade it shows as Last where there is one.
            const missing = quote.bid === null && quote.ask === null ? "bid or ask" : act.unquoted === "Buy" ? "ask" : "bid";
            const ticket = keyLabel("ticket");
            setOrderSaid(`Not sent: no ${missing}${quote.trade ? ", only the last trade" : ""}${ticket ? ` · ${ticket} opens the ticket` : ""}`);
          }
          else if (typeof act === "object" && "limit" in act) {
            // At the crosshair, else the side's natural price; at the axis + while it is held, as its tag reads.
            const plus = last && plusAt(plusFollow(), y, inPrice, identity, spec, digits);
            if (plus) void chartOrders.order("limit", limitAt(plus, quote, act.limit, lastNow()), act.limit).then(setOrderSaid);
          }
          else if (act === "alert") {
            // A selected drawing that takes one is the alert's source, else the crosshair's price.
            const picked = shown.find((o) => o.id === selected);
            const onDrawing = picked ? drawingAlert(picked) : null;
            const plus = last && plusAt(plusFollow(), y, inPrice, identity, spec, digits);
            if (onDrawing) openAlert(onDrawing);
            else if (plus) alertAt(plus.off ? lastC() : plus.px);
          } else if (act === "note") {
            if (item) void run("watchlist.openNotes@1", item);
          } else if (act === "session") {
            // The item's sessions in order and round (a stock's regular, extended, 24 hours; a future's regular and electronic), past one no linked source serves; where none can be picked the key says why.
            const next = sessionPick && nextSession(sessionPick);
            if (next) sessionPick.set(next);
            else setOrderSaid(sessionPick ? (sessionPick.why ?? Object.values(sessionPick.off)[0] ?? "") : "The session switches on an intraday stock or future chart");
          } else if (act === "watch") {
            if (item) void verb(`desk/${deskId}/watchlist/add`, { symbol: item });
          } else if (act === "invert") pickView({ invert: !flip });
          else if ("scale" in act) pickView({ scale: mode === act.scale ? "linear" : act.scale });
          else if ("tool" in act) setTool(act.tool);
          else if ("draw" in act) {
            // The drawRightThere: at the crosshair, the tool untouched.
            const at = aimed.current;
            if (!at || !inPrice(at.py)) return;
            const p = { i: at.i, price: Number(y.invert(at.py).toFixed(digits)) };
            if (act.draw === "hray" || act.draw === "cross") return drawAt(act.draw === "hray" ? "horizontal_ray" : "cross_line", p);
            place(
              act.draw === "hline"
                ? addHorizontal(chart, p.price, lineStyle())
                : addDrawing(chart, { kind: "vertical", payload: { anchor: { kind: "time_only", time: barTime(rows, p.i) } } }, lineStyle()),
            );
          }
          else if ("heat" in act) heatStep(act.heat);
          else if ("pan" in act) arrowPace.current(() => (time.scrollBars(act.pan), cameraMove(true, false)), event.repeat);
          else {
            time.zoom(act.zoom, plot.w);
            cameraMove(true, true);
            autoZoom.current(plot.w);
          }
          return;
        }
        // A letter typed on the chart starts the toolbar's symbol search; a digit is the page's.
        if (event.target !== event.currentTarget || event.metaKey || event.ctrlKey || event.altKey) return;
        const typed = typeToChange(event.key);
        if (!typed || !("search" in typed)) return;
        event.preventDefault();
        onSymbolKey?.(typed.search);
      })}
      data-dragging={ordering !== false}
      data-trades={trades.length}
      // The bindings drawn, a strip hidden or not (mock/app/sharp.ts waits on it).
      data-bound={new Set(boundIndicators.map((one) => one.id)).size}
      data-loading={loading !== null}
      data-range-status={rangeStatus ?? ""}
      onPointerDown={mine(onPointerDown)}
      onContextMenu={mine((event) => {
        event.preventDefault();
        menuAt(event.target as Element, event.clientX, event.clientY);
      })}
      onDoubleClick={mine((event) => {
        const note = noteAt(event);
        const o = note ? shown.find((one) => one.id === note) : undefined;
        const draft = g.draft;
        if (draft && drawnOf(draft.tool)?.more) {
          // A double-click ends a path, a polyline or a ghost feed; its two clicks landed the same point twice.
          const points = draft.points.slice(0, -1).filter((p, k, all) => k === 0 || p.i !== all[k - 1]!.i || p.price !== all[k - 1]!.price);
          const drawing = drawingOf(draft.tool);
          setDraft(null);
          if (drawing && admits(drawing, points.length)) finish(draft.tool, points);
          return;
        }
        if (o?.kind === "text") {
          pick(null);
          setNoting({ at: o.at, id: o.id, text: o.label ?? "" });
        } else if (o?.kind === "drawing" && (o.tool === "note" || o.tool === "callout")) {
          // The note and callout open their settings on Text, the words selected.
          pick(o.id);
          askDrawing("text");
        } else if (o?.kind === "drawing" && LABELLED.has(o.tool) && o.tool !== "emoji" && o.tool !== "sticker" && o.tool !== "icon") {
          pick(null);
          setNoting({ at: o.points.at(-1)!, id: o.id, text: o.label ?? "", tool: o.tool });
        } else if (onScale(event.target)) rescale(null);
        else if ((event.target as Element).closest(".axis-t")) resetTime();
        else if (stack.length > 1 && !(event.target as Element).closest(`${UNZOOMED}, .orders`)) {
          // The double-click on an empty pane maximizes it, or restores; with Cmd/Ctrl it collapses it.
          const box = event.currentTarget.getBoundingClientRect();
          const [px, py] = [event.clientX - box.left - inset.left, event.clientY - box.top - PAD.top];
          const k = px >= 0 && px <= plot.w ? paneAt(py) : null;
          if (k === null || (inPrice(py) && hitObject(shown, px, py, { x, y, ...edgeNow() }))) return;
          if (!cmdOf(event)) postPanes(toggleMaximize(stack, k));
          else if (collapsible(stack, k) || stack[k]!.collapsed) postPanes(toggleCollapse(stack, k));
        }
      })}
      onPointerMove={mine((event) => {
        // Not mid-drag: the bar's rect is a layout read, and a drag's frames are the pane's.
        if (nav.current && !event.buttons) nav.current.dataset.on = String(navShown(nav.current.getBoundingClientRect(), event.clientX, event.clientY));
        // No blind frame shows the scroll to realtime with the pointer mid-plot; it takes the bar's reach.
        const near = !!jump.current && !event.buttons && navShown(jump.current.getBoundingClientRect(), event.clientX, event.clientY);
        if (near !== nearJump) setNearJump(near);
        onPointerMove(event);
      })}
      onPointerUp={mine((e) => void onPointerUp(e))}
      onPointerCancel={mine(onPointerCancel)}
      onPointerOver={(event) => flag(event.currentTarget, "data-line-over", (event.target as Element).closest(".alertline, .orders .ol") !== null)}
      onPointerLeave={(event) => {
        flag(event.currentTarget, "data-line-over", false);
        setNearJump(false);
        setOverPane(null);
        setFootAt(null);
        if (nav.current) nav.current.dataset.on = "false";
        axisHeld.current = null;
        aim(null);
      }}
    >
      <Legend
        chart={chart}
        item={item}
        symbol={symbol}
        timeframe={timeframe}
        listing={listing}
        liveness={bars.data?.liveness ?? null}
        delay={bars.data?.delay_s ?? null}
        source={bars.data?.source ?? null}
        lastTick={bars.data?.last_tick_utc ?? null}
        error={bars.data?.error ?? null}
        code={bars.data?.code ?? null}
        segments={bars.data?.segments ?? []}
        builtFrom={bars.data?.built_from ?? null}
        gaps={bars.data?.gaps ?? []}
        draws={bars.data?.draws ?? []}
        down={bars.data?.down ?? []}
        pin={pin ?? null}
        rows={rows}
        ha={haRows}
        style={style}
        boxSize={bricked && view.data?.box_size != null ? box : null}
        boxMethod={method}
        onBox={(wanted) => pickView({ box: wanted })}
        hover={hovered}
        cursor={cursor}
        indicators={boundIndicators}
        colours={colours.current}
        compares={lines}
        legs={legLines}
        zeroAt={zeroAt}
        onUncompare={(gone) => pickView({ compare: compared.filter((one) => one !== gone) })}
        digits={shownDigits}
        spec={spec}
        strips={bricked ? boundIndicators.map(() => -1) : strips}
        bands={visible.strips}
        moves={movesOf}
        quoted={day ?? null}
        quoteDelay={quoteDelay}
        onTitle={setTitled}
        hidden={eyes}
        onHide={(key) => setHidden((was) => (was.has(key) ? new Set([...was].filter((one) => one !== key)) : new Set([...was, key])))}
        layers={layers}
      >
        {compact === "compact"
          ? chartOrders.inst !== null && (
              // The ticket on that side at Market, placing nothing, as ⇧T opens it on a buy.
              <Sides bid={quote.bid} ask={quote.ask} price={(px) => fmtPrice(px, spec, digits)} onSide={(side) => last && void chartOrders.order("market", sidePrice(quote, side === "Buy" ? "buy" : "sell") ?? lastNow(), side, "none").then(setOrderSaid)} />
            )
          : active && !compact && <LeftStrip />}
      </Legend>
      <div
        ref={plotBox}
        className="plot"
        data-profile-poc={profile?.poc_price.toFixed(digits)}
        data-profile-vah={profile?.vah.toFixed(digits)}
        data-profile-val={profile?.val.toFixed(digits)}
      >
        {/* The session bands, the profile and the grid sit under the canvas, which clears to transparent over the pane's ground. */}
        <OnCamera camera={camera} on={alive}>
          {() => (
            <>
              {bands.map((band) => {
                const left = x(band.i0 - 0.5);
                const right = x(band.i1 + 0.5);
                return right < 0 || left > plot.w ? null : <i className={`session ${band.kind}`} key={band.i0} style={{ left, width: right - left }} />;
              })}
              {look.grid_h && axes().prices.map((price) => <i className="gridline h" key={price} style={{ top: Math.round(y(price)) }} />)}
              {look.grid_h &&
                axes().stripTicks.map(({ sy, ticks }, k) =>
                  ticks.map((value) => <i className="gridline h" key={`${k}:${value}`} style={{ top: Math.round(sy(value)) }} />),
                )}
              {look.grid_v && axes().times.map((tick) => <i className="gridline v" key={tick.i} style={{ left: Math.round(tick.x) }} />)}
              {rebasing(mode) && rows.length > 0 && <i className="gridline base" data-eid="pane.base" style={{ top: Math.round(y(zero)) }} />}
              <ScriptBars indicators={indicators} strips={strips} bands={cam.current.visible.strips} ys={axes().stripTicks} w={plot.w} hidden={hidden} price={fmt} />
              {breaks.map((i) => {
                const left = Math.round(x(i - 0.5));
                return left < 0 || left > plot.w ? null : <i className="sbreak" key={i} data-eid="pane.session-break" style={{ left }} />;
              })}
            </>
          )}
        </OnCamera>
        {profile?.up.map((up, k) => {
          const down = profile.down[k]!;
          const top = y(profile.low + (k + 1) * profile.row_height);
          const inside = k >= profile.value_area[0] && k <= profile.value_area[1];
          return (
            <i
              className={inside ? "profile" : "profile out"}
              key={k}
              style={{ top, height: y(profile.low + k * profile.row_height) - top, width: ((up + down) / profileMost) * 0.3 * plot.w }}
            >
              <b className="u" style={{ flexGrow: up }} />
              <b className="d" style={{ flexGrow: down }} />
            </i>
          );
        })}
        {profile && <i className="profile-poc" style={{ top: y(profile.poc_price) }} />}
        {/* The `data-*` are what the walk reads: a page an agent can check. */}
        <canvas
          key={`${chart} ${generation}`}
          ref={holdCanvas}
          data-backend={backend}
          data-color-space={output?.colorSpace}
          data-format={output?.format}
          data-tone-mapping={output?.toneMapping}
          data-bars={rows.length}
          data-styled={styledBars ? `${styledBars.rows.length}@${styledBars.rows[0]?.t ?? ""}` : undefined}
          data-volume={rows.length}
          data-series={indicators.length}
          data-strips={visible.strips.length}
          data-panes={stack.length}
          data-class={cls}
          data-digits={digits}
          data-hlines={hlines.length}
          data-objects={shown.length}
          data-objects-unknown={drawn.unknown}
          data-session={session ?? ""}
          data-session-bands={bands.length}
          data-adjusted={adjusted === null ? "unknown" : String(adjusted)}
          data-scale={mode}
          style={{ left: 0, top: 0, width: plot.w, height: plot.h }}
        />
        {/* Everything placed by the camera: re-rendered on each camera frame and each tick of the last bar, never the pane. */}
        <OnSignal signal={retouched} on={alive}>
          {() => (
            <>
              {/* The drawings' page layers (labels, tags, notes, the preview and handles), clipped to the price's pane as the
                  canvas's pass is: a level past it never paints, or takes a click, over a strip. */}
              <div className="layer-labels" ref={layerLabelsEl} style={{ clipPath: priceClip }}>
                <LayerLabels layers={shownLayers} s={layerScales} width={(text) => (layerLabelsEl.current ? textWidth(layerLabelsEl.current, text) : 0)} pills={ordersShown ? orderPills : []} legend={legendBox} discs={labeledDiscs(shownLayers, layerScales)} />
              </div>
              <div className="drawn" data-eid="pane.drawn" style={{ clipPath: priceClip }}>
                {alive && (
                  <OnSignal signal={stroke} on={dragging !== null || g.reshape !== null}>
                    {() =>
                  shown.map((object) =>
                    object.label === null || object.kind === "vertical" || object.kind === "text" || (object.kind === "drawing" && LABELLED.has(object.tool)) ? null : (
                      <div
                        className="orderline"
                        key={object.id}
                        data-kind={object.kind}
                        data-selected={chosen.includes(object.id)}
                        style={{ top: Math.round(labelY(liveOf(object), y, visible)), color: object.color }}
                      >
                        <button
                          type="button"
                          className="lb"
                          aria-label={object.label}
                          onClick={() => setSelection((was) => (was.length === 1 && was[0] === object.id ? [] : [object.id]))}
                        >
                          <span>{object.label}</span>
                        </button>
                      </div>
                    ),
                  )
                    }
                  </OnSignal>
                )}
                {alive && (
                  <OnSignal signal={stroke} on={g.reshape !== null}>
                    {() =>
                  shown.map((object) => {
                    const o = liveOf(object);
                    if (o.kind === "text") {
                      return noting?.id === o.id ? null : (
                        <button
                          type="button"
                          className="text-note"
                          key={o.id}
                          data-eid="pane.text"
                          data-id={o.id}
                          data-selected={chosen.includes(o.id)}
                          style={{ left: x(o.at.i), top: y(o.at.price), color: o.color, opacity: o.opacity }}
                        >
                          {o.label}
                        </button>
                      );
                    }
                    if (o.kind === "position")
                      return (
                        <PositionTags
                          key={o.id}
                          o={o}
                          x={x}
                          y={y}
                          fmt={fmt}
                          tick={axes().priceTick}
                          sized={linked === o.id && staged && linkedTicket ? sizedLine(staged, linkedTicket) : null}
                        />
                      );
                    if (o.kind === "fib") {
                      const start = Math.max(x(Math.min(o.a.i, o.b.i)), 0);
                      const hue = huesFor(o.color, palette).level;
                      return o.levels.map((r) => (
                        <span className="fib-tag" key={`${o.id}:${r}`} data-eid="pane.fib.level" style={{ left: start, top: y(levelPrice(o, r)), color: hue(r) ?? o.color }}>
                          <span>{r}</span>
                          <span>{fmt(levelPrice(o, r))}</span>
                        </span>
                      ));
                    }
                    if (o.kind !== "drawing") return null;
                    const tags = tagsOf(o, rows, tick, fmt, huesFor(o.color, palette), edgeNow());
                    if (o.tool === "trend_angle") {
                      const [a, b] = o.points as [Point, Point];
                      tags.push({ at: a, side: "right", rows: [`${screenAngle(x(a.i), y(a.price), x(b.i), y(b.price)).toFixed(2)}°`] });
                    }
                    if (noting?.id === o.id) return null;
                    return tags.map((tag, k) => (
                      <DrawTag key={`${o.id}:${k}`} tag={tag} id={o.id} color={o.color} opacity={o.opacity} selected={chosen.includes(o.id)} left={x(tag.at.i)} top={y(tag.at.price)} />
                    ));
                  })
                    }
                  </OnSignal>
                )}
                {alive && (g.draft || outline || pending.length > 0) && (
                  <svg
                    className="draw-layer"
                    width={plot.w}
                    height={layout.price.top + layout.price.h}
                    data-eid="pane.draw"
                    style={{ color: g.draft ? "var(--hline)" : outline?.color }}
                  >
                    {g.draft && <Ghost shape={draftNow} view={ghostView} camera={camera} stroke={stroke} />}
                    {pending.map((one) =>
                      one.id !== null && one.id === g.reshape?.base.id ? null : (
                        // Ghost strokes in currentColor, the svg's (the draft's or outline's): each pending one wears its own.
                        <g key={one.cid} style={{ color: one.shape.color }}>
                          <Ghost shape={one.shape} view={ghostView} camera={camera} stroke={stroke} />
                        </g>
                      ),
                    )}
                    <OnSignal signal={stroke} on={gesturing}>
                      {() => {
                        const outline = outlineNow();
                        return (
                          <>
                            {g.draft?.points.map((p, k) => <circle className="end" key={k} cx={x(p.i)} cy={y(p.price)} r={4} />)}
                            {outline &&
                              handlesOf(outline).map((p, k) => (
                                <circle className="handle" data-k={k} key={k} cx={x(p.i)} cy={y(p.price)} r={4} role="img" aria-label={`Handle ${k + 1}`} />
                              ))}
                          </>
                        );
                      }}
                    </OnSignal>
                  </svg>
                )}
                {alive && (
                  <OnSignal signal={stroke} on={g.reshape !== null || dragging !== null}>
                    {() => (
                      <>
                        {outline && <i className="sel-box" ref={setSelBox} style={boxOf(outlineNow()!, x, y, plot.w)} />}
                        {shown.map((o) => (o.id !== selected && chosen.includes(o.id) ? <i className="sel-box" key={o.id} style={boxOf(liveOf(o), x, y, plot.w)} /> : null))}
                      </>
                    )}
                  </OnSignal>
                )}
              </div>
              {/* A note's editor stands outside the clip: typing near the pane's edge stays in view. */}
              {alive && noting?.tool && (
                <textarea
                  className="text-note"
                  data-eid="pane.text.edit"
                  aria-label={noting.tool === "table" ? "Table, a tab between cells and a line a row" : "Text"}
                  placeholder="Add text"
                  autoFocus
                  value={noting.text}
                  rows={Math.max(noting.text.split("\n").length, 1)}
                  cols={Math.max(...noting.text.split("\n").map((line) => line.length), 12)}
                  onFocus={(event) => event.currentTarget.select()}
                  style={{ left: x(noting.at.i), top: y(noting.at.price) }}
                  onChange={(event) => setNoting({ ...noting, text: event.target.value })}
                  onBlur={() => endNote(true)}
                  onKeyDown={(event) => {
                    const key = noteKey(event, noting.tool === "table");
                    if (!key) return;
                    event.stopPropagation();
                    event.preventDefault();
                    if (key === "post" || key === "cancel") return endNote(key === "post");
                    const field = event.currentTarget;
                    const [from, to] = [field.selectionStart, field.selectionEnd];
                    if (key === "back") {
                      // ⇧Tab: to the start of the cell before.
                      const at = noting.text.lastIndexOf("\t", Math.max(noting.text.lastIndexOf("\t", from - 1) - 1, 0));
                      return field.setSelectionRange(at + 1, at + 1);
                    }
                    setNoting({ ...noting, text: noting.text.slice(0, from) + key.insert + noting.text.slice(to) });
                    requestAnimationFrame(() => field.setSelectionRange(from + key.insert.length, from + key.insert.length));
                  }}
                />
              )}
              {alive && noting && !noting.tool && (
                <input
                  className="text-note"
                  data-eid="pane.text.edit"
                  aria-label="Text"
                  autoFocus
                  value={noting.text}
                  size={Math.max(noting.text.length, 8)}
                  onFocus={(event) => event.currentTarget.select()}
                  style={{ left: x(noting.at.i), top: y(noting.at.price) }}
                  onChange={(event) => setNoting({ ...noting, text: event.target.value })}
                  onBlur={() => endNote(true)}
                  onKeyDown={(event) => {
                    if (!enter(event) && event.key !== "Escape") return;
                    event.stopPropagation();
                    event.preventDefault();
                    endNote(enter(event));
                  }}
                />
              )}
              <AnimatePresence>
                {point && alive && (
                  <AgentPoint key={`${point.at_utc}:${point.time}:${point.price}`} px={pointX()} py={y(point.price)} w={plot.w} band={layout.price} label={point.label} />
                )}
              </AnimatePresence>
              {alive && valuesAt && rows[valuesAt.i] && (
                <div className="values-tip glass-hud" data-eid="pane.values" style={{ left: valuesAt.x, top: valuesAt.y }}>
                  {(["o", "h", "l", "c"] as const).map((k) => (
                    <span key={k}>
                      {k.toUpperCase()} {fmt(rows[valuesAt.i]![k])}
                    </span>
                  ))}
                  <span>Vol {volume(rows[valuesAt.i]!.v)}</span>
                </div>
              )}
              {alive && g.measure && (
                <OnSignal signal={stroke} on>
                  {() => {
                    const measure = g.measure!;
                    const reading = rangeReadout(rows, measure.a, measure.b, tick, fmt);
                    return (
                <div
                  className="measure"
                  data-eid="pane.measure"
                  data-up={measure.b.price >= measure.a.price}
                  data-right={measure.b.i >= measure.a.i}
                  style={{ clipPath: priceClip }}
                >
                  <i className="measure-box" style={spanOf(measure.a, measure.b, x, y)}>
                    <i className="measure-v" />
                    <i className="measure-h" />
                  </i>
                  <div className="measure-tag" style={{ left: (x(measure.a.i) + x(measure.b.i)) / 2, top: measure.b.price >= measure.a.price ? Math.min(y(measure.a.price), y(measure.b.price)) : Math.max(y(measure.a.price), y(measure.b.price)) }}>
                    <span>{reading.price}</span>
                    <span>{reading.time}</span>
                    <span>{reading.vol}</span>
                    {spec.class === "future" && spec.multiplier !== null && (
                      <span>{`${perContract((measure.b.price - measure.a.price) * spec.multiplier)}/contract`}</span>
                    )}
                  </div>
                </div>
                    );
                  }}
                </OnSignal>
              )}
              <button
                type="button"
                ref={jump}
                className="jump-live"
                data-eid="pane.jump-live"
                data-on={nearJump && (x(rows.length - 1) > plot.w || x(rows.length - 1) < 0)}
                aria-label="Scroll to the most recent bar"
                data-tip="Scroll to the most recent bar" data-tip-side="top"
                {...tipKeys("resetTime", { here: active })}
                onClick={() => resetTime()}
              >
                <ChevronsRight size={18} strokeWidth={1.5} />
              </button>
              <div className="pane-trades" data-eid="pane.trades">
                {look.executions && trades.map(({ fill, i, row }, n) => {
                  const buy = fill.side.toLowerCase() === "buy";
                  // The arrow: a 2px shaft, a 6-tall head, its point 4px off the bar.
                  return (
                    <span
                      className={buy ? "tm-buy" : "tm-sell"}
                      key={`${fill.execution_id}/${n}`}
                      style={{ left: x(i), top: buy ? y(row.l) + 4 : y(row.h) - 4 }}
                    >
                      <svg className="tm-a" viewBox="0 0 12 14" fill="none" stroke="currentColor" strokeWidth={2} aria-hidden>
                        {buy ? <path d="M6 14V2M1 7l5-5 5 5" /> : <path d="M6 0v12M1 7l5 5 5-5" />}
                      </svg>
                      {executionLabels && (
                        <span className="tm-l num">
                          <span>{fill.qty}</span> <span>@ {fill.price}</span>
                        </span>
                      )}
                    </span>
                  );
                })}
              </div>
              {look.high_low_line && axes().hilo.map(({ side, at }) => <div key={side} className="hilo-line" style={{ top: Math.round(at) }} />)}
              {look.ext_line && axes().extTag && <div className="ext-line" data-market={axes().extTag!.market} style={{ top: Math.round(axes().extTag!.at) }} />}
              {axes().levels.map(({ key, line, at }) => line && <div key={key} className="ext-line" data-level={key} style={{ top: Math.round(at) }} />)}
            </>
          )}
        </OnSignal>
        {alive && shownLayers.length > 0 && <LayerTip layers={shownLayers} s={layerScales} cursor={cursor} aim={() => (ordering === false ? aimed.current : null)} />}
        {/* The crosshair, and another pane's time on this one's bar: written on each frame (`paintCursor`). */}
        <div className="xh v" ref={xh.v}>
          {lockedT !== null && (
            <svg className="xlock" width={12} height={14} viewBox="0 0 12 14" aria-hidden>
              <path d="M2.5 5V3Q2.5.5 5 .5H7Q9.5.5 9.5 3V5" />
              <rect x={0.5} y={5.5} width={11} height={8} rx={1} />
              <rect className="hole" x={5} y={8.5} width={2} height={2} />
            </svg>
          )}
        </div>
        <div className="xh h" ref={xh.h} />
      </div>
      {/* A pane with nothing to draw draws no axis either: 0.00–1.00 is not a
          price range the kernel ever answered. */}
      <div className="axis-p" data-eid="pane.axis">
        {/* Inside the axis, under its tags: a last price or crosshair at the top draws over it. */}
        {alive && <UnitLabel unit={unitOf(symbol)} shown={footAt === mainAt} />}
        <OnSignal signal={retouched} on={alive}>
          {() => {
            const { drawn, stripDrawn, bold, priceLabel, priceText, stripTicks, studyTags, lastY, hilo, extTag, edge, levels, layerTagList, vol, footNames } = axes();
            const up = last ? upAt(timeRows.length - 1) : true;
            return (
              <>
                {drawn.map((price) => (
                  <span className={bold.has(price) ? "tk b" : "tk"} key={price} style={{ top: Math.round(y(price)) }}>
                    {priceLabel(price)}
                  </span>
                ))}
                {footNames.map(({ name, y }, k) => (
                  <span className="foot-name" key={`${k}:${name}`} data-eid="pane.foot.name" style={{ top: Math.round(y) }}>
                    {name}
                  </span>
                ))}
                {stripTicks.map(({ sy, label, bold }, k) =>
                  stripDrawn[k]!.map((value) => (
                    <span className={bold.has(value) ? "tk b" : "tk"} key={`${k}:${value}`} style={{ top: Math.round(sy(value)) }}>
                      {label(value)}
                    </span>
                  )),
                )}
                {studyTags.map(({ key, at, text, name, color, edge }) => (
                  <span
                    className={edge ? "lasttag edge" : "lasttag"}
                    key={key}
                    data-eid="pane.study.last"
                    data-light={(!edge && lightFill(color)) || undefined}
                    aria-hidden
                    style={{ top: Math.round(at), ...(edge ? { background: look.background, color } : { background: color }) }}
                  >
                    {look.indicator_labels && <span className="lb">{name}</span>}
                    {text}
                  </span>
                ))}
                <LayerTags tags={layerTagList} />
                {takeawayLevels.map((price) =>
                  inPrice(y(price)) ? <i key={price} className="takeaway-at" data-eid="pane.anchor" data-price={price} aria-hidden style={{ top: Math.round(y(price)) }} /> : null,
                )}
                {levels.map(({ key, price, tag, tagAt }) =>
                  tag ? (
                    <span key={key} className="exttag" data-level={key} data-eid={`pane.${key}`} aria-hidden style={{ top: Math.round(tagAt) }}>
                      {key !== "prev" && <span className="lb">{key === "ask" ? "Ask" : "Bid"}</span>}
                      {priceText(price)}
                    </span>
                  ) : null,
                )}
                {vol && (
                  <span
                    className={`lasttag vol${vol.edge ? " edge" : ""}`}
                    data-eid="pane.volume.last"
                    data-light={(!vol.edge && lightFill(vol.color ?? "")) || undefined}
                    aria-hidden
                    style={{ top: Math.round(vol.tagAt), ...(vol.edge ? { background: look.background, color: vol.color } : { background: vol.color }) }}
                  >
                    {look.indicator_labels && <span className="lb">Volume</span>}
                    {vol.text}
                  </span>
                )}
                {priced && last && lastY !== null && look.last_value && !seriesHidden && !kept && (
                  <span
                    className={`lasttag ${up ? "u" : "d"}${counting ? " cd" : ""}`}
                    data-eid="pane.last"
                    aria-hidden
                    style={{ top: Math.round(lastY), background: up ? look.body_up : look.body_down }}
                  >
                    {look.symbol_label && symbol && <span className="lb">{symbol}</span>}
                    {priceText(lastC())}
                    {counting && <Countdown end={barEnd} />}
                  </span>
                )}
                {priced && last && lastY !== null && paneDelay && !seriesHidden && !kept && (
                  <span className="last-delayed" style={{ top: Math.round(lastY) }}>
                    <DelayedChip eid="pane.last.delayed" delay={paneDelay} short />
                  </span>
                )}
                {edge && (
                  <span
                    className={`lasttag edge ${edge.up ? "u" : "d"}`}
                    data-eid="pane.last.visible"
                    aria-hidden
                    style={{ top: Math.round(edge.tagAt), background: look.background, color: edge.up ? look.body_up : look.body_down }}
                  >
                    {priceText(edge.price)}
                  </span>
                )}
                {look.ext_value && extTag && (
                  <span className="exttag" data-eid="pane.ext" data-market={extTag.market} aria-hidden style={{ top: Math.round(extTag.tagAt) }}>
                    <span className="lb" data-eid="pane.ext.label">
                      {EXT_WORD[extTag.market]}
                    </span>
                    {priceText(extTag.price)}
                  </span>
                )}
                {look.high_low_value && hilo.map(({ side, price, tagAt }) => (
                  <span key={side} className="hilo" data-eid={`pane.${side}`} aria-hidden style={{ top: Math.round(tagAt) }}>
                    <span className="lb" data-eid={`pane.${side}.label`}>
                      {side === "high" ? "High" : "Low"}
                    </span>
                    {priceText(price)}
                  </span>
                ))}
              </>
            );
          }}
        </OnSignal>
        <span className="xtag p" data-eid="pane.crosshair" aria-hidden ref={xh.p} />
      </div>
      <div className="axis-t">
        <OnCamera camera={camera} on={alive}>
          {() =>
            axes().times.map((tick) => (
              <span className={tick.bold ? "tk b" : "tk"} key={tick.i} style={{ left: Math.round(tick.x) }}>
                {tick.label}
              </span>
            ))
          }
        </OnCamera>
        <span className="xtag t" aria-hidden ref={xh.t} />
      </div>
      {/* The pane separators, 1px with a 7px grip; none while a pane is maximized. */}
      {!stack.some((pane) => pane.maximized) &&
        paneBands.slice(1).map((band, k) => (
          <PaneSash
            key={k}
            stack={resolved}
            k={k}
            plotH={plot.h}
            top={band.top - SEPARATOR}
            controls={plotId}
            names={paneNames}
            onDrag={setDragStack}
            onSize={(next) => {
              postPanes(next);
              setDragStack(null);
            }}
          />
        ))}
      {alive && stack.length > 1 && buttonsOn !== null && (
        <div className="pane-btns" data-eid="pane.buttons" inert={buttonsAt === null || buttonsCovered} style={{ top: paneBands[buttonsOn]!.top }}>
          {/* Maximized, the pane shows its buttons, Restore pressed, at any width */}
          {plot.w <= MANAGE_PANES_W && !stack.some((pane) => pane.maximized) ? (
            <Menu.Root onOpenChange={(open) => setManaging(open ? buttonsOn : null)}>
              <Menu.Trigger className="pane-btn" data-eid="pane.button.more" aria-label="Manage panes" data-tip="Manage panes" data-tip-side="bottom">
                <Ellipsis size={15} strokeWidth={1.75} />
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={3}>
                  <Menu.Popup className="ctxmenu" data-eid="pane.manage" render={(props) => <Float {...props} />}>
                    <div className="ctxbox">
                      {[...paneButtons(buttonsOn)]
                        .sort((a, b) => MANAGE_ORDER.indexOf(a.eid) - MANAGE_ORDER.indexOf(b.eid))
                        .map(({ eid, label, icon: Icon, act }) => (
                          <Item key={eid} icon={() => <Icon size={15} strokeWidth={1.75} />} keys={MANAGE_HINT[eid]?.keys} eid={`pane.manage.${eid}`} onClick={act}>
                            {label}
                          </Item>
                        ))}
                    </div>
                  </Menu.Popup>
                </Menu.Positioner>
              </Menu.Portal>
            </Menu.Root>
          ) : (
            paneButtons(buttonsOn).map(({ eid, label, icon: Icon, act }) => (
              <button type="button" key={eid} className="pane-btn" data-eid={`pane.button.${eid}`} data-on={eid === "minimize"} aria-label={label} data-tip={label} data-tip-side="bottom" onClick={act}>
                <Icon size={15} strokeWidth={1.75} />
              </button>
            ))
          )}
        </div>
      )}
      {priced && symbol && last && look.plus_button && (
        <AxisMenu
          deskId={deskId}
          chart={chart}
          item={item!}
          symbol={symbol}
          follow={plusFollow}
          cursor={cursor}
          last={lastNow}
          scale={y}
          inPrice={inPrice}
          on={identity}
          key={identity}
          spec={spec}
          digits={digits}
        />
      )}
      {priced && cls === "equity" && !bricked && (
        <Events
          item={item}
          rows={rowsNow}
          timeframe={timeframe}
          x={x}
          width={plot.w}
          top={layout.price.top}
          floor={layout.price.top + layout.price.h}
          camera={camera}
          on={{ earnings: look.events_earnings, dividends: look.events_dividends, splits: look.events_splits, news: look.events_news, insiders: look.events_insiders, filings: look.events_filings }}
          ahead={ahead}
        />
      )}
      {priced && symbol && (
        <Alerts
          deskId={deskId}
          symbol={item!}
          y={y}
          invert={(at) => y.invert(at)}
          snap={onGrid}
          fmt={(price) => fmtPrice(price, spec, digits)}
          digits={digits}
          step={orderTick(spec, digits, last?.c ?? 0)}
          from={layout.price.top}
          height={layout.price.h}
          camera={camera}
          lines={look.alert_lines}
          activeOnly={look.alert_active_only}
          onMenu={(at, watch) => {
            unaim();
            setAlertMenu({ ...at, watch });
          }}
          onGesture={(active) => setOrdering(active ? hovered() : false)}
        />
      )}
      {alive &&
        symbol &&
        layout.strips.map(
          (band, k) =>
            band.h > 0 && (
              <Alerts
                key={`strip:${k}`}
                deskId={deskId}
                symbol={item!}
                y={(value) => cam.current.stripYs[k]!(value)}
                invert={(at) => cam.current.stripYs[k]!.invert(at)}
                // A strip's values at its axis's two places.
                snap={(value) => Math.round(value * 100) / 100}
                fmt={(value) => value.toFixed(2)}
                digits={digits}
                step={orderTick(spec, digits, last?.c ?? 0)}
                from={band.top}
                height={band.h}
                camera={camera}
                lines={look.alert_lines}
                activeOnly={look.alert_active_only}
                onMenu={(at, watch) => {
                  unaim();
                  setAlertMenu({ ...at, watch });
                }}
                onGesture={(active) => setOrdering(active ? hovered() : false)}
                holds={(plot) => inStrip(plot, k)}
              />
            ),
        )}
      {ordersShown && (
        <Orders
          account={account.id}
          item={item}
          y={y}
          below={plot.h - layout.price.top - layout.price.h}
          digits={digits}
          spec={spec}
          last={lastC}
          kept={kept}
          camera={camera}
          onGesture={(active) => setOrdering(active ? hovered() : false)}
          buttonsTop={alive && stack.length > 1 && buttonsOn !== null ? paneBands[buttonsOn]!.top + BUTTONS_INSET : null}
          onButtons={setButtonsCovered}
          onTags={setOrderTags}
          onPills={(boxes) => setOrderPills((was) => (JSON.stringify(was) === JSON.stringify(boxes) ? was : boxes))}
          touch={compact !== null}
        />
      )}
      <Menu.Root open={menu !== null} onOpenChange={(open) => !open && setMenu(null)}>
        {/* Without a trigger the menu registers no floating node, and a submenu opening reads as a sibling's: it closes. */}
        <Menu.Trigger hidden />
        <Menu.Portal>
          {/* Shifted, never flipped, to stay inside the window. */}
          <Menu.Positioner
            className="presets-layer"
            anchor={menu ? clickAt(menu) : null}
            side="bottom"
            align="start"
            collisionAvoidance={{ side: "shift", align: "shift", fallbackAxisSide: "none" }}
            collisionPadding={0}
          >
            <Menu.Popup className="ctxmenu" data-eid="pane.menu" onPointerMove={onMenu} render={(props) => <Float {...props} />}>
              <div className="ctxbox">
                {menu?.id ? (
                  drawingMenu(menu.id)
                ) : (
                  menu && (
                    <>
                      {/* Offered only once the view is not the default frame. */}
                      {menu.rows.reset && (
                        <>
                          <Item
                            icon={ResetView}
                            keys="resetView"
                            eid="pane.menu.reset"
                            onClick={() => {
                              rescale(null);
                              resetTime();
                            }}
                          >
                            Reset chart view
                          </Item>
                          <Sep />
                        </>
                      )}
                      <Item eid="pane.menu.copy" onClick={() => void navigator.clipboard.writeText(menu.price.toFixed(digits))}>{`Copy price ${menu.price.toFixed(digits)}`}</Item>
                      {/* Enabled whatever is copied. */}
                      <Item keys="paste" eid="pane.menu.paste" onClick={() => void paste(copied)}>
                        Paste
                      </Item>
                      {menu.rows.trade && symbol && (
                        <>
                          <Sep />
                          <Item icon={AlertGlyph} keys="alert" eid="pane.menu.alert" onClick={() => alertAt(onGrid(menu.price))}>{`Add alert on ${symbol} at ${fmtPrice(onGrid(menu.price), spec, digits)}…`}</Item>
                          {chartOrders.kinds.map((kind) => {
                            const side = chartOrders.sideOf(kind, onGrid(menu.price));
                            return (
                              <Item
                                key={kind}
                                icon={side === null ? OrderAdd : side === "Buy" ? BuyRow : SellRow}
                                // Only the limit row is keyed.
                                keys={kind === "limit" && side ? (side === "Buy" ? "buyLimit" : "sellLimit") : undefined}
                                eid={`pane.menu.${kind}`}
                                disabled={chartOrders.wait !== null}
                                title={chartOrders.wait ?? undefined}
                                onClick={async () => {
                                  setOrderSaid(null);
                                  setOrderSaid(await chartOrders.order(kind, onGrid(menu.price)));
                                }}
                              >
                                {chartOrders.word(kind, onGrid(menu.price))}
                              </Item>
                            );
                          })}
                          {chartOrders.kinds.length > 0 && (
                            <Item
                              icon={OrderAdd}
                              eid="pane.menu.order"
                              disabled={chartOrders.wait !== null}
                              title={chartOrders.wait ?? undefined}
                              onClick={async () => {
                                setOrderSaid(null);
                                setOrderSaid(await chartOrders.order("limit", onGrid(menu.price), undefined, "none"));
                              }}
                            >{`Add order on ${symbol} at ${fmtPrice(onGrid(menu.price), spec, digits)}…`}</Item>
                          )}
                        </>
                      )}
                      <Sep />
                      <Item
                        on={lockedT !== null}
                        eid="pane.menu.lock"
                        onClick={() => setLockedT(lockedT === null && rows.length > 0 ? rows[Math.min(Math.max(menu.i, 0), rows.length - 1)]!.t : null)}
                      >
                        Lock vertical cursor line by time
                      </Item>
                      <Sep />
                      <PlotRows chart={chart} style={style} />
                      <Item eid="pane.menu.table" onClick={() => openPane("table")}>
                        Table view
                      </Item>
                      <Sub name="Chart template" eid="pane.menu.template" side="right">
                        <Item eid="pane.menu.template.save" disabled={!view.data} onClick={() => setNamingChart(true)}>
                          Save as…
                        </Item>
                        {chartTemplates.length > 0 && <Sep />}
                        {chartTemplates.map((one) => (
                          <Template
                            key={one.name}
                            name={one.name}
                            onRemove={() => writeChartTemplates(droppedChart(chartTemplates, one.name))}
                            onApply={async () => {
                              setOrderSaid(null);
                              const post = applyChartPost(chart, one);
                              const answer = await verb(post.path, post.body);
                              if (answer.status !== 200) setOrderSaid(refusalLine(answer.status, answer.body));
                            }}
                          />
                        ))}
                      </Sub>
                      {(menu.rows.drawings || menu.rows.indicators) && <Sep />}
                      {/* A count that moves while the menu is open rewords its row, which stays; none left, it is disabled. */}
                      {menu.rows.drawings && (
                        <Item
                          eid="pane.menu.drawings"
                          disabled={entries.length === 0}
                          onClick={() => {
                            for (const { id } of entries) remove(id);
                          }}
                        >
                          {`Remove ${entries.length} drawing${entries.length === 1 ? "" : "s"}`}
                        </Item>
                      )}
                      {menu.rows.indicators && (
                        <Item
                          eid="pane.menu.indicators"
                          disabled={boundIndicators.length === 0}
                          onClick={() => {
                            for (const { id } of boundIndicators) void send(removeIndicator(chart, id));
                          }}
                        >
                          {`Remove ${boundIndicators.length} indicator${boundIndicators.length === 1 ? "" : "s"}`}
                        </Item>
                      )}
                      <Sep />
                      <Item icon={Gear} eid="pane.menu.settings" onClick={() => openSettings(chart)}>
                        Settings…
                      </Item>
                      {symbol &&
                        items("chart.menu@1").map((one, i) => (
                          <Fragment key={one.id}>
                            {i === 0 && <Sep />}
                            <Item
                              eid={`pane.menu.item.${one.id}`}
                              onClick={() => void one.run({ chart, symbol, price: menu.price.toFixed(digits), time: rows.length > 0 ? rows[Math.min(Math.max(menu.i, 0), rows.length - 1)]!.t : null })}
                            >
                              {one.label}
                            </Item>
                          </Fragment>
                        ))}
                    </>
                  )
                )}
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <Menu.Root open={axisMenu !== null} onOpenChange={(open) => !open && setAxisMenu(null)}>
        {/* Base UI gives a menu its tree node only through a Trigger; without one a submenu opening reads as a sibling and closes the menu. */}
        <Menu.Trigger hidden />
        <Menu.Portal>
          {/* Shifted, never flipped, to stay inside the window, its foot on the window's. */}
          <Menu.Positioner
            className="presets-layer"
            anchor={axisMenu ? clickAt(axisMenu) : null}
            side="bottom"
            align="start"
            collisionAvoidance={{ side: "shift", align: "shift", fallbackAxisSide: "none" }}
            collisionPadding={0}
          >
            <Menu.Popup className="ctxmenu" data-eid="pane.axis.menu" onPointerMove={onMenu} render={(props) => <Float {...props} />}>
              <div className="ctxbox">
                <Item on={auto && ratio === null} eid="pane.axis.auto" onClick={toggleAuto}>
                  Auto (fits data to screen)
                </Item>
                <Item on={ratio !== null} hint={shownRatio()} eid="pane.axis.ratio" onClick={toggleRatio}>
                  Lock price to bar ratio
                </Item>
                <Item on={look.scale_price_only} eid="pane.axis.price-only" onClick={() => pickView({ settings: { scale_price_only: !look.scale_price_only } })}>
                  Scale price chart only
                </Item>
                <Item on={flip} keys="invertScale" eid="pane.axis.invert" onClick={() => pickView({ invert: !flip })}>
                  Invert scale
                </Item>
                <Sep />
                <Item on={mode === "linear"} eid="pane.axis.linear" onClick={() => pickView({ scale: "linear" })}>
                  Regular
                </Item>
                <Item on={mode === "percent"} keys="percentScale" eid="pane.axis.percent" onClick={() => pickView({ scale: "percent" })}>
                  Percent
                </Item>
                <Item on={mode === "indexed"} eid="pane.axis.indexed" onClick={() => pickView({ scale: "indexed" })}>
                  Indexed to 100
                </Item>
                <Item on={mode === "log"} keys="logScale" eid="pane.axis.log" onClick={() => pickView({ scale: "log" })}>
                  Logarithmic
                </Item>
                <Sep />
                <Item eid="pane.axis.side" onClick={() => pickView({ axis: side === "right" ? "left" : "right" })}>
                  Move scale to {side === "right" ? "left" : "right"}
                </Item>
                <Sep />
                <Toggles
                  name="Labels"
                  eid="pane.axis.labels"
                  rows={[
                    ["symbol_label", "Symbol name label"],
                    ["last_value", "Symbol last price label"],
                    ["prev_close_value", "Symbol previous day close price label", daily ? INTRADAY_ONLY : undefined],
                    ["ext_value", "Pre/post/night market price label"],
                    ["high_low_value", "High and low price labels"],
                    ["bid_ask_value", "Bid and ask labels"],
                    ["indicator_labels", "Indicators and financials name labels"],
                    ["indicator_value_labels", "Indicators and financials value labels"],
                    ["countdown", "Countdown to bar close"],
                    "—",
                    ["no_overlap", "No overlapping labels"],
                  ]}
                  look={look}
                  onToggle={(key) => pickView({ settings: { [key]: !look[key] } })}
                />
                <Toggles
                  name="Lines"
                  eid="pane.axis.lines"
                  rows={[
                    ["last_line", "Price line"],
                    ["prev_close_line", "Previous day close price line", daily ? INTRADAY_ONLY : undefined],
                    ["ext_line", "Pre/post/night market price line"],
                    ["high_low_line", "High and low price lines"],
                    ["bid_ask_line", "Bid and ask lines"],
                  ]}
                  look={look}
                  onToggle={(key) => pickView({ settings: { [key]: !look[key] } })}
                />
                <Item
                  on={look.plus_button}
                  eid="pane.axis.plus"
                  onClick={() => pickView({ settings: { plus_button: !look.plus_button } })}
                >
                  Plus button
                </Item>
                <Sep />
                <Item icon={Gear} eid="pane.axis.settings" onClick={() => openSettings(chart, "scales")}>
                  Settings…
                </Item>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <Menu.Root open={alertMenu !== null} onOpenChange={(open) => !open && setAlertMenu(null)}>
        <Menu.Trigger hidden />
        <Menu.Portal>
          <Menu.Positioner
            className="presets-layer"
            anchor={alertMenu ? clickAt(alertMenu) : null}
            side="bottom"
            align="start"
            collisionAvoidance={{ side: "shift", align: "shift", fallbackAxisSide: "none" }}
            collisionPadding={0}
          >
            <Menu.Popup className="ctxmenu" data-eid="pane.alert.menu" onPointerMove={onMenu} render={(props) => <Float {...props} />}>
              <div className="ctxbox">
                {alertMenu && (
                  <>
                    <Item
                      eid="pane.alert.menu.state"
                      onClick={() => {
                        const { watch } = alertMenu;
                        void send(watch.state === "active" ? pauseAlert(deskId, watch.id) : restartAlert(deskId, watch.id, formOf(watch)));
                      }}
                    >
                      {alertMenu.watch.state === "active" ? "Stop" : "Restart"}
                    </Item>
                    <Item
                      eid="pane.alert.menu.edit"
                      onClick={() => item && openAlert({ deskId, symbol: item, price: alertMenu.watch.price as number, digits, step: orderTick(spec, digits, alertMenu.watch.price as number), watch: alertMenu.watch })}
                    >
                      Edit…
                    </Item>
                    <Item
                      eid="pane.alert.menu.delete"
                      onClick={() => void send(removeAlert(deskId, alertMenu.watch.id))}
                    >
                      Remove
                    </Item>
                    <Sep />
                    <Item on={look.alert_lines} eid="pane.alert.menu.lines" onClick={() => pickView({ settings: { alert_lines: !look.alert_lines } })}>
                      Alert lines
                    </Item>
                    <Item eid="pane.alert.menu.color" onClick={() => openSettings(chart, "alerts")}>
                      Change alerts color…
                    </Item>
                  </>
                )}
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <Menu.Root open={timeMenu !== null} onOpenChange={(open) => !open && setTimeMenu(null)}>
        <Menu.Trigger hidden />
        <Menu.Portal>
          {/* As the price axis's. */}
          <Menu.Positioner
            className="presets-layer"
            anchor={timeMenu ? clickAt(timeMenu) : null}
            side="bottom"
            align="start"
            collisionAvoidance={{ side: "shift", align: "shift", fallbackAxisSide: "none" }}
            collisionPadding={0}
          >
            <Menu.Popup className="ctxmenu" data-eid="pane.time.menu" onPointerMove={onMenu} render={(props) => <Float {...props} />}>
              <div className="ctxbox">
                {/* As Reset chart view, only once the time scale is not the default frame. */}
                {!time.isDefault() && (
                  <>
                    <Item icon={ResetView} keys="resetTime" eid="pane.time.reset" onClick={resetTime}>
                      Reset time scale
                    </Item>
                    <Sep />
                  </>
                )}
                <Sub name="Time zone" eid="pane.time.zone" side="right">
                  <Zones zone={zone} />
                </Sub>
                {/* Disabled on D, W and M, as it is. */}
                <Item on={look.session_breaks} disabled={!breakable} eid="pane.time.breaks" onClick={() => pickView({ settings: { session_breaks: !look.session_breaks } })}>
                  Session breaks
                </Item>
                {sessionPick && hasSession(timeframe) && (
                  <Sub name="Session" eid="pane.time.session" side="right">
                    {sessionPick.items.map(({ id, name }) => {
                      const why = sessionRefusal(sessionPick, id);
                      return (
                        <Item key={id} on={id === sessionPick.value} disabled={why !== undefined} title={why} onClick={() => id !== sessionPick.value && sessionPick.set(id)}>
                          {name}
                        </Item>
                      );
                    })}
                  </Sub>
                )}
                <Sep />
                <Item icon={Gear} eid="pane.time.settings" onClick={() => openSettings(chart, "scales")}>
                  Settings…
                </Item>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <Said as="div" className="axsaid" data-eid="pane.menu.said" data-tip={orderSaid?.text ?? undefined} said={orderSaid} />
      <Said className="said-unseen" data-eid="pane.bar.said" said={barSaid} />
      {loadingWords !== null && (
        <div className="loadcap t-label" data-eid="state.pane.loading" role="status">
          {loadingWords}
        </div>
      )}
      {pickHere && (
        <div className="pane-pick glass-hud" data-eid="pane.pick" role="status">
          <span>{promptOf(pickHere)}</span>
          <kbd>{keyLabel("escape")}</kbd>
          <span className="pane-pick-x">to cancel</span>
        </div>
      )}
      {dead && (
        <div className="pane-dead glass-hud" data-eid="state.pane.dead">
          {dead.map((line) => (
            <span key={line} className="num trunc" data-tip={line}>
              {line}
            </span>
          ))}
          {pinRefused && (
            <PaneSource value={barsSource(chart, pin)}>
              <SourceRefused error={new Refused("stream/bars", bars.data?.code === "bad_ask" ? 400 : 422, { error: bars.data?.code })} />
            </PaneSource>
          )}
        </div>
      )}
      {selected && picked && selBox && (
        <Drawing
          chart={chart}
          id={selected}
          kind={picked.kind}
          object={picked}
          tool={picked.kind === "drawing" ? picked.tool : picked.kind}
          anchor={selBox}
          position={
            picked.kind === "position" && item && symbol && last
              ? {
                  symbol: orderedItem(item, spec),
                  side: picked.side,
                  entry: picked.entry.price,
                  stop: picked.stop,
                  target: picked.target,
                  spot: kept ? picked.entry.price : last.c,
                  digits,
                  orderable: spec.trades_as != null,
                }
              : null
          }
          digits={shownDigits}
          tick={orderTick(spec, digits, last?.c ?? 0)}
          level={drawingAlert(picked)}
          style={postedStyle(pickedBody?.style, palette)}
          base={lineStyle(picked.kind === "drawing" ? picked.tool : undefined)}
          refused={linked === selected ? repriced : null}
          onApply={(prices) => apply(selected, prices)}
          onCoords={(points) => void recoord(picked, points)}
          onClone={() => void paste([copyOf(picked)])}
          onCopy={() => (copied = [copyOf(picked)])}
          onStaged={() => setRepriced(null)}
          onClose={() => pick(null)}
          ask={drawingAsk}
        />
      )}
      <SaveTemplate
        what="chart"
        open={namingChart}
        onOpenChange={setNamingChart}
        taken={chartTemplates.map((one) => one.name)}
        onSave={(name) => view.data && writeChartTemplates(keptTemplate(chartTemplates, chartTemplateOf(name, view.data)))}
      />
      {note && undone && (
        <Float key={undone.n} className="undo-note" data-eid="pane.undo.note">
          {undone.refused ? <span className="refused">{undone.refused}</span> : undone.text}
        </Float>
      )}
      {problem && <span className="problem">{problem}</span>}
      {loss.dead && <Lost onRetry={loss.retry} />}
      {alive && (
        <ScaleFoot
          mode={mode}
          onMode={(scale) => pickView({ scale })}
          auto={auto && ratio === null}
          onAuto={toggleAuto}
          foot={layout.price.h > 0 ? layout.price.top + layout.price.h : null}
          shown={footAt === mainAt}
          ground={groundAt(look, (layout.price.top + layout.price.h - 15) / size.h)}
          keyed={{ here: active }}
        />
      )}
      {/* An indicator pane's own A and L, at its axis's foot (one strip per pane) */}
      {alive &&
        stripPanes.map((one, k) => {
          const band = layout.strips[k]!;
          const key = one.indicators.join();
          const at = k < mainAt ? k : k + 1;
          return (
            <ScaleFoot
              key={key}
              eid="pane.strip.scale"
              mode={one.log ? "log" : "linear"}
              onMode={(scale) => postPanes(stack.map((pane, j) => (j === at ? { ...pane, log: scale === "log" } : pane)))}
              auto={!stripHolds[key]}
              onAuto={() =>
                setStripHolds(({ [key]: was, ...rest }) => {
                  if (was) return rest;
                  const sy = cam.current.stripYs[k]!;
                  return { ...rest, [key]: [sy.invert(band.top + band.h), sy.invert(band.top)] };
                })
              }
              foot={band.h > 0 ? band.top + band.h : null}
              shown={footAt === at}
              ground={groundAt(look, (band.top + band.h - 15) / size.h)}
            />
          );
        })}
      <AutoGate gate={gate} depth={gateDepth} />
      {alive && (
        <NavBar
          ref={nav}
          active={active}
          onZoom={(dir) => {
            time.zoom(dir > 0 ? ZOOM_STEP : 1 / ZOOM_STEP, plot.w);
            cameraMove(true, true);
            autoZoom.current(plot.w);
          }}
          onScroll={(dir) => {
            const [i0, i1] = time.window();
            time.scrollBars((dir * (i1 - i0)) / 10);
            cameraMove(true);
          }}
          onReset={() => {
            rescale(null);
            resetTime();
          }}
        />
      )}
      <div className="axis-corner" data-eid="pane.corner">
        <button type="button" aria-label="Chart settings" data-tip="Settings" data-tip-side="bottom" onClick={() => openSettings(chart, "scales")}>
          <AxisGear />
        </button>
      </div>
    </div>
  );
}


/** A context menu's anchor: the click. */
const clickAt = ({ x, y }: { x: number; y: number }) => ({ getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }) });

const INTRADAY_ONLY = "Intraday charts only";
/** A submenu of the chart Settings' switches, the Labels ▸ and Lines ▸: each row checked while its key is on. */
function Toggles<K extends keyof ChartSettingsLook>({
  name,
  eid,
  rows,
  look,
  onToggle,
}: {
  name: string;
  eid: string;
  /** Each key, its words, and why it is disabled if it is; "—" a separator. */
  rows: ([K, string] | [K, string, string | undefined] | "—")[];
  look: ChartSettingsLook;
  onToggle: (key: K) => void;
}) {
  return (
    <Sub name={name} eid={eid}>
      {rows.map((row, k) =>
        row === "—" ? (
          <Sep key={k} />
        ) : (
          <Item key={row[0]} on={look[row[0]] === true} eid={`${eid}.${row[0]}`} disabled={row[2] !== undefined} title={row[2]} onClick={() => onToggle(row[0])}>
            {row[1]}
          </Item>
        ),
      )}
    </Sub>
  );
}

/** The price axis, or the pointer's price chip on it: a drag there scales the axis. The + and the currency label are their own buttons. */
const onScale = (target: EventTarget) => (target as Element).closest(".axis-p, .axtag") !== null && (target as Element).closest(".plus, .axis-unit") === null;

/** The text drawing whose note is under the pointer: by point, since a captured press retargets its click. */
const noteAt = (event: { clientX: number; clientY: number }) =>
  document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("button.text-note")?.dataset.id ?? null;

/** The time axis menu's zones, built only while the submenu is open: `zonesFor` is dozens of `Intl` formatters, too many for every render of the pane. */
function Zones({ zone }: { zone: string }) {
  return (
    <Menu.RadioGroup value={zone}>
      {zonesFor(Intl.DateTimeFormat().resolvedOptions().timeZone).map((one) => (
        <Menu.RadioItem key={one.id} className="ctx" value={one.id} data-zone={one.id} closeOnClick onClick={() => one.id !== zone && void setDisplayTz(one.id)}>
          <span className="ic">{one.id === zone && <Check size={20} strokeWidth={1.5} />}</span>
          <span className="lb">{one.name}</span>
        </Menu.RadioItem>
      ))}
    </Menu.RadioGroup>
  );
}

/** The forming bar's time left, on its own 1 s display clock so a tick re-renders this line alone. */
function Countdown({ end }: { end: number }) {
  return <span className="left">{timeLeft(end, useNow(1000) / 1000)}</span>;
}

/** Dollars with their sign, `−` for a loss: `+$1,250.00`. */
const perContract = (v: number) => `${v < 0 ? "−" : "+"}$${grouped(Math.abs(v), 2)}`;

/** The box two plot points span. */
function spanOf(a: Point, b: Point, x: (i: number) => number, y: (price: number) => number): React.CSSProperties {
  const [x0, x1, y0, y1] = [x(a.i), x(b.i), y(a.price), y(b.price)];
  return { left: Math.min(x0, x1), top: Math.min(y0, y1), width: Math.abs(x1 - x0), height: Math.abs(y1 - y0) };
}

/** Where an object's label chip sits: its own price, or its left end's; a vertical or text draws none. */
function labelY(object: DrawnObject, y: (price: number) => number, view: View): number {
  if (object.kind === "horizontal") return y(object.price);
  if (object.kind === "vertical" || object.kind === "text") return 0;
  if (object.kind === "position") return y(Math.max(object.stop, object.target));
  if (object.kind === "drawing") return y(Math.max(...object.points.map((p) => p.price)));
  const [a, b] = object.a.i <= object.b.i ? [object.a, object.b] : [object.b, object.a];
  if (object.kind === "rectangle" || object.kind === "fib") return y(Math.max(a.price, b.price));
  const slope = (b.price - a.price) / Math.max(b.i - a.i, 1e-9);
  const at = object.extendLeft ? view.i0 : Math.max(a.i, view.i0);
  return y(a.price + slope * (at - a.i));
}

/** The selected drawing's box in the plot, which its bar stands over: a horizontal's is its label's end of the line, a vertical's near its top. */
function boxOf(o: DrawnObject, x: (i: number) => number, y: (price: number) => number, w: number): React.CSSProperties {
  if (o.kind === "horizontal") return { left: w - 120, top: y(o.price), width: 112, height: 0 };
  if (o.kind === "vertical") return { left: x(o.i), top: 56, width: 0, height: 0 };
  if (o.kind === "text") return { left: x(o.at.i), top: y(o.at.price), width: 0, height: 0 };
  if (o.kind === "position") {
    // The box takes in the tags beyond both zones, so the bar above it covers none.
    const xs = [x(o.entry.i), x(o.end)].map((v) => Math.min(Math.max(v, 0), w));
    const ys = [y(o.stop), y(o.target)];
    const [top, bottom] = [Math.min(...ys) - POS_TAG_H, Math.max(...ys) + POS_TAG_H];
    return { left: xs[0]!, top, width: xs[1]! - xs[0]!, height: bottom - top };
  }
  if (o.kind === "drawing") {
    const xs = o.points.map((p) => Math.min(Math.max(x(p.i), 0), w));
    const ys = [...o.points, ...o.fit].map((p) => y(p.price));
    return { left: Math.min(...xs), top: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
  }
  const xs = [x(o.a.i), x(o.b.i)].map((v) => Math.min(Math.max(v, 0), w));
  const ys = [y(o.a.price), y(o.b.price)];
  if (o.kind === "fib") {
    // The box takes in every level and the tag over the top one, so the bar above it covers no tag.
    const tops = o.levels.map((r) => y(levelPrice(o, r)));
    const [top, bottom] = [Math.min(...ys, ...tops) - FIB_TAG_H, Math.max(...ys, ...tops)];
    return { left: Math.min(...xs), top, width: Math.abs(xs[1]! - xs[0]!), height: bottom - top };
  }
  return { left: Math.min(...xs), top: Math.min(...ys), width: Math.abs(xs[1]! - xs[0]!), height: Math.abs(ys[1]! - ys[0]!) };
}

/**
 * A staged position's size and dollars as the kernel states them: the draft's
 * qty in its class's unit, then the ticket's risk and, where it has one, reward.
 */
function sizedLine(draft: DraftNode, ticket: TicketNode): string {
  const unit = ticket.class === "Crypto" ? draft.symbol.split("/")[0] : ["Future", "Option", "FutureOption"].includes(ticket.class) ? "ct" : "sh";
  const qty = ticket.class === "Crypto" ? units(draft.qty) : groupText(draft.qty);
  const stat = (label: string) => ticket.stats.find((row) => row.label === label)?.value;
  const [risk, reward] = [stat("Risk to stop"), stat("Reward to take")];
  const dollars = [risk && `−${risk}`, reward && `+${reward}`].filter(Boolean).join(" / ");
  return [`${qty} ${unit}`, dollars].filter(Boolean).join(" · ");
}

/**
 * A position's figures from the user's own three prices: the target's and the
 * stop's price, distance, percent of the entry and ticks (where the instrument
 * has a tick) beyond their zones, and the reward to risk on the entry line,
 * followed by the kernel's size and dollars while it drives a staged draft.
 */
function PositionTags({
  o,
  x,
  y,
  fmt,
  tick,
  sized,
}: {
  o: Extract<DrawnObject, { kind: "position" }>;
  x: (i: number) => number;
  y: (price: number) => number;
  fmt: (price: number) => string;
  tick: number | null;
  sized: string | null;
}) {
  const e = o.entry.price;
  const mid = (x(o.entry.i) + x(o.end)) / 2;
  const leg = (name: string, price: number, sign: string) => {
    const d = Math.abs(price - e);
    // A zone above the entry tags its top edge, one below its bottom.
    const above = price > e;
    return (
      <span className="pos-tag" data-eid="pane.position.tag" data-at={above ? "above" : "below"} style={{ left: mid, top: y(price) }}>
        <span>{`${name} ${fmt(price)}`}</span>
        <span>{`${sign}${fmt(d)} (${((d / e) * 100).toFixed(2)}%)`}</span>
        {tick !== null && <span>{`${Math.round(d / tick)} ticks`}</span>}
      </span>
    );
  };
  return (
    <>
      {leg("Target", o.target, "+")}
      {leg("Stop", o.stop, "−")}
      <span className="pos-tag" data-eid="pane.position.tag" data-at="on" data-sized={sized !== null} style={{ left: mid, top: y(e), color: o.color }}>
        <span>{`R:R ${(Math.abs(o.target - e) / Math.abs(e - o.stop)).toFixed(2)}`}</span>
        {sized && <span>{sized}</span>}
      </span>
    </>
  );
}

/**
 * The screen's pixel ratio and whether it is wide-gamut and HDR. Moving the window to another screen changes them
 * without resizing the box, so the ResizeObserver never sees it; the media queries do.
 */
function useScreen(): { dpr: number; p3: boolean; hdr: boolean } {
  const read = () => ({ dpr: window.devicePixelRatio, p3: matchMedia("(color-gamut: p3)").matches, hdr: matchMedia("(dynamic-range: high)").matches });
  const [screen, setScreen] = useState(read);
  useEffect(() => {
    const queries = [matchMedia(`(resolution: ${screen.dpr}dppx)`), matchMedia("(color-gamut: p3)"), matchMedia("(dynamic-range: high)")];
    const update = () => setScreen(read());
    for (const query of queries) query.addEventListener("change", update);
    return () => queries.forEach((query) => query.removeEventListener("change", update));
  }, [screen.dpr]);
  return screen;
}
