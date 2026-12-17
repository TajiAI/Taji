// `@taji/plugin/chart`: a pane's chart that is not a price chart. `Chart` draws the layer contract's `Shapes` as DOM,
// positioned boxes and text, not on a GPU canvas: a few thousand rects need none, and boxes bring focus, keys,
// accessible names and capture with them (docs/plugins/pane.md).
import { price } from "@taji/kit/book/rows";
import { Fragment, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent, type RefObject } from "react";
import type { Columns, Shapes } from "../layer/contract";
import { useTipHold } from "../layer/hold";
import { cssOf, rgbaOf, type Rows } from "../layer/rows";
import { tipLines, type Unit } from "../layer/tip";
import "./chart.css";
import { nearest, placeTip, plotOf, type Box, type Units } from "./plot";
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
const ARROWS: Record<string, "left" | "right" | "up" | "down"> = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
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

/** A pane's plot: `shapes(size, tokens)`'s rects as boxes and its labels as text, run when the rows, the plot's size or the tokens change.
 *  A rect is a button named by its tooltip's lines (`tip`'s columns, else every column); arrow keys move between rects, and Enter, Space
 *  or a click calls `onPick(row)`. On a coarse pointer a tap focuses a rect and a tap on the focused one picks. */
function Chart<R>(p: {
  rows: Columns<R>;
  units?: Units<R>;
  shapes(size: Size, tokens: PlotTokens): Shapes;
  tip?: readonly (keyof R & string)[];
  label: string;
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
      const { tiles, labels } = plotOf(shapes(frame.size, frame.tokens), p.rows, units, frame.size, money);
      const all = Object.entries(units as Record<string, Unit | { unit: Unit; signed: true }>);
      const cols = {
        units: Object.fromEntries(all.map(([name, unit]) => [name, typeof unit === "object" ? unit.unit : unit])),
        signed: all.flatMap(([name, unit]) => (typeof unit === "object" ? [name] : [])),
        estimated: new Set<string>(),
        names: tip ?? Object.keys(p.rows).filter((name) => name !== "length"),
        shape: null,
      };
      return { tiles, labels, lines: tiles.map((t): Line[] => tipLines(p.rows as unknown as Rows, t.row, 0, cols, money)) };
    } catch (fault) {
      return { error: fault instanceof Error ? fault.message : String(fault) };
    }
  }, [p.rows, frame]);

  const [active, setActive] = useState(0);
  const [focused, setFocused] = useState<number | null>(null);
  const [hover, setHover] = useState<{ at: number; x: number; y: number } | null>(null);
  const tipEl = useRef<HTMLDivElement>(null);
  const focusedAtPress = useRef(false);

  const ok = drawn && !("error" in drawn) ? drawn : null;
  const roving = ok && active < ok.tiles.length ? active : 0;
  const offered = !ok ? null : hover ? { at: hover.at, box: { x0: hover.x, y0: hover.y, x1: hover.x, y1: hover.y }, beside: false } : focused !== null && focused < ok.tiles.length ? { at: focused, box: ok.tiles[focused]!, beside: true } : null;
  const hold = useTipHold(tipEl, offered !== null);
  const shown = hold.hidden ? null : offered;
  const tiles = useMemo(
    () =>
      ok?.tiles.map((t, i) => (
        <div
          aria-label={ok.lines[i]!.map((line) => `${line.name} ${line.text}`).join(", ")}
          className="chart-tile"
          data-tile={i}
          key={i}
          role="button"
          style={{ left: t.x0, top: t.y0, width: t.x1 - t.x0, height: t.y1 - t.y0, background: cssOf(t.rgba) }}
          tabIndex={i === roving ? 0 : -1}
        />
      )),
    [ok, roving],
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
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!ok || e.pointerType === "touch") return;
    const at = tileOf(e.target);
    const plot = root.current!.getBoundingClientRect();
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
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = tileOf(e.target);
    if (!ok || at < 0 || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      return pick(at);
    }
    const dir = ARROWS[e.key];
    const to = dir ? nearest(ok.tiles, at, dir) : -1;
    if (to < 0) return;
    e.preventDefault();
    setActive(to);
    root.current!.querySelector<HTMLElement>(`[data-tile="${to}"]`)!.focus();
  };
  const onFocus = (e: FocusEvent<HTMLDivElement>) => {
    const at = tileOf(e.target);
    if (at < 0) return;
    setActive(at);
    setFocused(at);
    hold.leave();
  };

  const lineCount = ok?.labels.reduce((n, b) => n + b.lines.length, 0) ?? 0;
  return (
    <div
      aria-label={p.label}
      className="chart-box"
      data-chart-shapes={JSON.stringify({ rects: ok?.tiles.length ?? 0, labels: lineCount })}
      onBlur={() => setFocused(null)}
      onClick={onClick}
      onFocus={onFocus}
      onKeyDown={onKeyDown}
      onPointerDown={(e) => (focusedAtPress.current = document.activeElement === e.target)}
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
      {labels}
      {shown && frame && ok && <Tip beside={shown.beside} box={shown.box} el={tipEl} lines={ok.lines[shown.at]!} pinned={hold.pinned} plot={frame.size} />}
    </div>
  );
}

export { Chart, stepped, treemap, type PlotTokens, type Units };
