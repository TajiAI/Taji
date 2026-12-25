// `@taji/plugin/chart`: a pane's own chart. `Chart` draws the layer contract's `Shapes` as DOM,
// positioned boxes and text, and its own marks (`Marks`) as one SVG over the boxes, not on a GPU canvas: a few thousand
// shapes need none, and elements bring focus, keys, accessible names and capture with them (docs/plugins/pane.md).
import { price } from "@taji/kit/book/rows";
import { Fragment, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent, type RefObject } from "react";
import type { Columns } from "../layer/contract";
import { useTipHold } from "../layer/hold";
import { cssOf, rgbaOf, type Rows } from "../layer/rows";
import { tipLines, type Unit } from "../layer/tip";
import "./chart.css";
import { nearest, placeTip, plotOf, step, type Box, type ChartShapes, type Units } from "./plot";
import { stepped, type PlotTokens } from "./stepped";
import { treemap } from "./treemap";

type Size = { w: number; h: number };
type Line = { name: string; text: string };

const TOKENS: Record<keyof PlotTokens, string> = { up: "--up", down: "--down", ink: "--ink", muted: "--ink-3", surface1: "--surface-1", surface2: "--surface-2" };
const tokensAt = (el: Element): PlotTokens => {
  const css = getComputedStyle(el);
  return Object.fromEntries(Object.entries(TOKENS).map(([key, name]) => [key, rgbaOf(css.getPropertyValue(name))])) as PlotTokens;
};
const money = (v: number) => price(String(v));
const KEYS: Record<string, Parameters<typeof step>[2]> = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down", Home: "first", End: "last" };
/** How far a finger moves across before it is a drag, px: a tap wavers. */
const SLOP = 8;
const tileOf = (target: EventTarget) => Number((target as HTMLElement).dataset.tile ?? -1);

/** The tooltip: its lines, placed off `box` (the pointer, or beside the focused rect) inside the plot; docked to the plot's foot on a phone by the sheet. */
function Tip({ lines, box, beside, plot, pinned, el }: { lines: Line[]; box: Box; beside: boolean; plot: Size; pinned: boolean; el: RefObject<HTMLDivElement | null> }) {
  useLayoutEffect(() => {
    const tip = el.current!;
    const at = placeTip(box, { w: tip.offsetWidth, h: tip.offsetHeight }, plot, beside);
    tip.style.setProperty("--tip-x", `${at.x}px`);
    tip.style.setProperty("--tip-y", `${at.y}px`);
  });
  return (
    <div aria-hidden className={pinned ? "chart-tip pinned" : "chart-tip"} ref={el}>
      {lines.map((line) => (
        <Fragment key={line.name}>
          <span>{line.name}</span>
          <span>{line.text}</span>
        </Fragment>
      ))}
    </div>
  );
}

/** A pane's plot: `shapes(size, tokens)`'s rects as boxes, its marks as SVG and its labels as text, run when the rows, the plot's size or
 *  the tokens change. A rect or scatter point is a button, or with no `onPick` an image, named by its tooltip's lines (`tip`'s columns, else every column); arrow keys
 *  move between rects, or between points (`step`), Home and End to the first and the last, and Enter, Space or a click calls `onPick(row)`. On a coarse pointer a tap focuses one, a tap on the focused
 *  one picks and a finger drawn across focuses the one under it. The tab stop is the first rect until one is focused, or the last (`startsLast`). A line, area or band with a `label` is an image of that name. */
function Chart<R>(p: {
  rows: Columns<R>;
  units?: Units<R>;
  shapes(size: Size, tokens: PlotTokens): ChartShapes;
  tip?: readonly (keyof R & string)[];
  label: string;
  startsLast?: boolean;
  onPick?(row: number): void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [frame, setFrame] = useState<{ size: Size; tokens: PlotTokens } | null>(null);
  useLayoutEffect(() => {
    const el = root.current!;
    const seen = new ResizeObserver(([entry]) => setFrame({ size: { w: entry!.contentRect.width, h: entry!.contentRect.height }, tokens: tokensAt(el) }));
    seen.observe(el);
    return () => seen.disconnect();
  }, []);

  // `shapes`, `units` and `tip` are read as of the last render rather than as dependencies: a pane passes them inline,
  // new each render, and shapes run only when the rows, the size or the tokens change.
  const props = useRef(p);
  props.current = p;
  const drawn = useMemo(() => {
    if (!frame) return null;
    const { shapes, units = {}, tip } = props.current;
    try {
      const { tiles, paths, labels } = plotOf(shapes(frame.size, frame.tokens), p.rows, units, frame.size, money);
      const all = Object.entries(units as Record<string, Unit | { unit: Unit; signed: true }>);
      const cols = {
        units: Object.fromEntries(all.map(([name, unit]) => [name, typeof unit === "object" ? unit.unit : unit])),
        signed: all.flatMap(([name, unit]) => (typeof unit === "object" ? [name] : [])),
        estimated: new Set<string>(),
        names: tip ?? Object.keys(p.rows).filter((name) => name !== "length"),
        shape: null,
      };
      const lines = tiles.map((t): Line[] => tipLines(p.rows as unknown as Rows, t.row, 0, cols, money));
      const names = lines.map((of) => of.map((line) => `${line.name} ${line.text}`).join(", "));
      return { tiles, paths, labels, lines, names, size: frame.size };
    } catch (fault) {
      return { error: fault instanceof Error ? fault.message : String(fault) };
    }
  }, [p.rows, frame]);

  // Rects and scatter points each keep a tab stop.
  const [active, setActive] = useState({ rect: -1, dot: -1 });
  const [focused, setFocused] = useState<number | null>(null);
  const [hover, setHover] = useState<{ at: number; x: number; y: number } | null>(null);
  const tipEl = useRef<HTMLDivElement>(null);
  const focusedAtPress = useRef(false);
  const press = useRef({ x: 0, y: 0, across: false });

  const ok = drawn && !("error" in drawn) ? drawn : null;
  const rects = ok?.tiles.filter((t) => !t.dot).length ?? 0;
  const rectStop = active.rect >= 0 && active.rect < rects ? active.rect : p.startsLast ? rects - 1 : 0;
  const dotStop = active.dot >= rects && active.dot < (ok?.tiles.length ?? 0) ? active.dot : rects;
  const offered = !ok ? null : hover ? { at: hover.at, box: { x0: hover.x, y0: hover.y, x1: hover.x, y1: hover.y }, beside: false } : focused !== null && focused < ok.tiles.length ? { at: focused, box: ok.tiles[focused]!, beside: true } : null;
  const hold = useTipHold(tipEl, offered !== null);
  const shown = hold.hidden ? null : offered;
  const role = p.onPick ? "button" : "img";
  const tiles = useMemo(
    () =>
      ok?.tiles.map((t, i) =>
        t.dot ? null : (
          <div aria-label={ok.names[i]} className="chart-tile" data-tile={i} key={i} role={role} style={{ left: t.x0, top: t.y0, width: t.x1 - t.x0, height: t.y1 - t.y0, background: cssOf(t.rgba) }} tabIndex={i === rectStop ? 0 : -1} />
        ),
      ),
    [ok, rectStop, role],
  );
  const marks = useMemo(
    () =>
      ok && (ok.paths.length > 0 || ok.tiles.some((t) => t.dot)) ? (
        <svg className="chart-marks" viewBox={`0 0 ${ok.size.w} ${ok.size.h}`}>
          {ok.paths.map((path, i) => (
            <path aria-label={path.label} className={path.dashed ? "chart-path dashed" : "chart-path"} d={path.d} fill={path.fill ?? "none"} key={i} role={path.label ? "img" : undefined} stroke={path.stroke} strokeWidth={path.width} />
          ))}
          {ok.tiles.map((t, i) =>
            t.dot ? <circle aria-label={ok.names[i]} className="chart-dot" cx={(t.x0 + t.x1) / 2} cy={(t.y0 + t.y1) / 2} data-tile={i} fill={cssOf(t.rgba)} key={i} r={(t.x1 - t.x0) / 2} role={role} tabIndex={i === dotStop ? 0 : -1} /> : null,
          )}
        </svg>
      ) : null,
    [ok, dotStop, role],
  );
  const labels = useMemo(
    () =>
      ok && (
        <div aria-hidden className="chart-labels">
          {ok.labels.map((b, i) => (
            <div className={b.start ? "chart-label start" : "chart-label"} key={i} style={{ left: b.x0, top: b.y0, width: b.x1 > b.x0 ? b.x1 - b.x0 : undefined, height: b.y1 > b.y0 ? b.y1 - b.y0 : undefined, fontSize: b.px ?? undefined }}>
              {b.lines.map((line, k) => (
                <span key={k}>{line}</span>
              ))}
            </div>
          ))}
        </div>
      ),
    [ok],
  );

  const pick = (at: number) => ok && p.onPick?.(ok.tiles[at]!.row);
  const tileAt = (at: number) => root.current!.querySelector<HTMLElement>(`[data-tile="${at}"]`)!;
  /** A finger at `x`, `y`: what it pressed hears its every move, so the tile under it is found by place. */
  const draw = (x: number, y: number, plot: DOMRect) => {
    const from = press.current;
    const across = Math.abs(x - from.x);
    from.across ||= across > SLOP && across > Math.abs(y - from.y);
    if (!ok || !from.across) return;
    const inside = (v: number, size: number) => Math.min(Math.max(v, 0), size - 1);
    const [px, py] = [inside(x - plot.left, ok.size.w), inside(y - plot.top, ok.size.h)];
    const at = ok.tiles.findLastIndex((t) => t.x0 <= px && px < t.x1 && t.y0 <= py && py < t.y1);
    if (at >= 0) tileAt(at).focus({ preventScroll: true });
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const plot = root.current!.getBoundingClientRect();
    if (e.pointerType === "touch") return draw(e.clientX, e.clientY, plot);
    if (!ok) return;
    const at = tileOf(e.target);
    const point = { x: e.clientX - plot.left, y: e.clientY - plot.top };
    if (hold.move(at < 0 ? null : at, point)) return;
    setHover(at < 0 ? null : { at, ...point });
  };
  const onClick = (e: MouseEvent<HTMLDivElement>) => {
    const at = tileOf(e.target);
    if (at < 0) return;
    // A tap's press has already focused the rect: only a tap on the rect focused before it picks.
    if (matchMedia("(pointer: coarse)").matches && !focusedAtPress.current) return;
    pick(at);
  };
  const rove = (at: number) => setActive((was) => (ok?.tiles[at]?.dot ? { ...was, dot: at } : { ...was, rect: at }));
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = tileOf(e.target);
    if (!ok || at < 0 || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (p.onPick && (e.key === "Enter" || e.key === " ")) {
      e.preventDefault();
      return pick(at);
    }
    const dir = KEYS[e.key];
    const to = !dir ? -1 : ok.tiles[at]!.dot ? step(ok.tiles, at, dir) : dir === "first" ? 0 : dir === "last" ? rects - 1 : nearest(ok.tiles.slice(0, rects), at, dir);
    if (to < 0) return;
    e.preventDefault();
    rove(to);
    tileAt(to).focus();
  };
  const onFocus = (e: FocusEvent<HTMLDivElement>) => {
    const at = tileOf(e.target);
    if (at < 0) return;
    rove(at);
    setFocused(at);
    hold.leave();
  };

  const lineCount = ok?.labels.reduce((n, b) => n + b.lines.length, 0) ?? 0;
  const markCount = ok ? ok.paths.length + (ok.tiles.length - rects) : 0;
  return (
    <div
      aria-label={p.label}
      className="chart-box"
      data-chart-shapes={JSON.stringify({ rects, labels: lineCount, ...(markCount > 0 ? { marks: markCount } : {}) })}
      onBlur={() => setFocused(null)}
      onClick={onClick}
      onFocus={onFocus}
      onKeyDown={onKeyDown}
      onPointerDown={(e) => {
        focusedAtPress.current = document.activeElement === e.target;
        press.current = { x: e.clientX, y: e.clientY, across: false };
      }}
      onPointerLeave={() => {
        setHover(null);
        hold.leave();
      }}
      onPointerMove={onPointerMove}
      ref={root}
      role="group"
    >
      {drawn && "error" in drawn ? <p className="chart-said">{drawn.error}</p> : null}
      {tiles}
      {marks}
      {labels}
      {shown && frame && ok && <Tip beside={shown.beside} box={shown.box} el={tipEl} lines={ok.lines[shown.at]!} pinned={hold.pinned} plot={frame.size} />}
    </div>
  );
}

export { Chart, stepped, treemap, type PlotTokens, type Units };
