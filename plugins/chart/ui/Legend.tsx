// The pane's legend, the inline rows over the plot: what is drawn (its
// logo, description or ticker, interval and exchange), its market's session and
// how live its feed is (`Status`), the bar under the
// pointer and, with Status line › Volume, its volume, and every bound indicator's (its title and inputs, `looks.ts`) and
// compared symbol's value there. Its symbol and interval words open the symbol search and this pane's Change interval
// box; its title row's end holds the flag and the ⋯.
// A new symbol plays the chart's one particle flight over the identity and
// OHLC, on the focused pane. What the hovered bar reads is written outside
// React on each of the pane's frames (`paints`), so a hover renders no legend.
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { sentence } from "@taji/kit/book/rows";
import { lagWords } from "@taji/kit/connections/fresh";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { named as providerName } from "@taji/kit/link/forms";
import { asOfIn, clockIn } from "@taji/kit/state/time";
import { textOf } from "@taji/kit/state/item";
import { useDisplayTz, useNode, verb, type Candidate, type DayQuote, type Draw, type Segment, type Row, setView } from "@taji/plugin";
import { openView, send } from "@taji/plugin/window";
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { ChevronDown, ChevronRight, ChevronUp, EyeOff } from "lucide-react";
import * as G from "@taji/kit/ui/glyphs";
import Logo from "@taji/kit/ui/Logo";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { FlagTab, type Flag } from "@taji/kit/desk/flags";
import { removeIndicator } from "./acts";
import { acted } from "@taji/kit/chart/perf";
import { changeAt } from "./compare";
import type { Signal } from "./frames";
import IndicatorSettings, { editIndicator } from "./IndicatorSettings";
import { wordsOf } from "./InputRows";
import { useFlight } from "@taji/kit/ui/morph";
import { refusalLine } from "@taji/kit/trade/refusal";
import { contractHead, fmtPrice, named, spreadOf, type Spec } from "@taji/kit/chart/instrument";
import type { Style } from "@taji/kit/shell/tbglyphs";
import { bandIds, brickTitle, byBinding, cssOf, ohlcOf, unitFormat, valueColour, volume, type Fault, type Indicator } from "./marks";
import { cellText, type Unit } from "@taji/plugin/layer";
import { spanText, STALE_S } from "./layers";
import { inputKeys, looksOf, titleOf, type Binding } from "./looks";
import { type Listing } from "./listing";
import { intervalWord } from "@taji/kit/chart/interval";
import { paletteAt, useLook } from "./palette";
import { useChartSettings } from "./settings";
import type { Candle, Strip } from "./draw";
import SymbolMore from "./SymbolInfo";
import Status, { remaining, statusOf, useMarket } from "./Status";
import Limits from "./Limits";
import ScriptTables from "./ScriptTables";
import { panelCaption } from "./ScriptBars";
import { dayLine } from "./sessions";
import Float from "@taji/kit/ui/Float";
import Act from "@taji/kit/ui/Act";
import { enter } from "@taji/kit/shell/keys";

const MINUS = "−";
const AND = new Intl.ListFormat("en", { type: "conjunction" });
/** A compared item's key in the eyes' set. */
export const compareKey = (item: string) => `compare:${item}`;


type LegendProps = {
  chart: string;
  /** The pane's item, and its text as a person reads it. */
  item: string | null;
  symbol: string | null;
  timeframe: string | null;
  listing: Listing;
  liveness: string | null;
  /** How many seconds late a delayed feed's bars arrive, else null. */
  delay: number | null;
  /** The `source` of the pane's bars, its `/ws/market` status's `provider`. */
  source: string | null;
  /** Its status's `last_tick_utc`. */
  lastTick: number | null;
  /** Its status's `error` and `code`: why the feed is refused or lapsed. */
  error: string | null;
  code: string | null;
  /** Its status's `segments` and `gaps`: who supplied each stretch, and the spans no source vouches for. */
  segments: Segment[];
  gaps: [number, number][];
  /** Its status's `draws`, `providers` and `pin`: the rate limits the series spends, its candidates, the pane's pin. */
  draws: Draw[];
  providers: Candidate[];
  pin: string | null;
  rows: Row[];
  /** The Heikin Ashi bars of `rows` while the pane draws them, else null. */
  ha: Candle[] | null;
  style: Style;
  /** The Renko or range box while the pane draws bricks, else null. */
  boxSize: number | null;
  /** The box's method as `boxMethod` words it. */
  boxMethod: string;
  onBox: (box: number) => void;
  /** The bar the legend reads, else null for the last; read on each of `cursor`'s frames. */
  hover: () => number | null;
  cursor: Signal;
  indicators: Indicator[];
  colours: string[];
  /** Decimals a price prints at. */
  digits: number;
  spec: Spec;
  /** Each indicator's strip, -1 over the price; `bands` are the strips' places in the plot. */
  strips: number[];
  bands: Strip[];
  /** The compared symbols: each line's colour, its closes on the pane's bars, or the kernel's refusal. */
  compares: { item: string; symbol: string; color: string; refused: string | null; closes: (number | null)[] | null }[];
  /** A spread's drawn legs: each `+1 190 C`, its colour, its closes in dollars, or the kernel's refusal; `id` keys its eye. */
  legs: { id: string; words: string; color: string; refused: string | null; closes: (number | null)[] | null }[];
  /** The bar the percent scale reads from. */
  zeroAt: number;
  onUncompare: (item: string) => void;
  /** The bindings the eye hides, by id; the eye toggles one. */
  hidden: ReadonlySet<string>;
  onHide: (key: string) => void;
  /** A binding's Move to: the panes it can go to, each its words and its act. */
  moves: (id: string) => { words: string; act: () => void }[];
  /** Status line › Last day change values: the kernel's day (`stream quotes`), fixed while the crosshair moves; null hides it. */
  quoted: Pick<DayQuote, "change" | "change_pct"> | null;
  /** The title's symbol or interval word clicked: the search or Change interval box for this pane. */
  onTitle: (word: "symbol" | "interval") => void;
  /** Under the legend in its column: the focused pane's drawing strip. */
  children?: ReactNode;
  /** The plugin layers among `indicators`, by binding: their plugin's badge, their product's model, and why one draws stale. */
  layers?: { id: string; plugin: string; model: string | null; error: string | null; need?: string | null; dropped: number; delay: number | null; newest: number | null; note: string | null; raster: { spanMs: number; lo: number; hi: number; unit: Unit | undefined } | null }[];
};

export default function Legend({
  chart,
  item,
  symbol,
  timeframe,
  listing,
  liveness,
  delay,
  source,
  lastTick,
  error,
  code,
  segments,
  gaps,
  draws,
  providers,
  pin,
  rows,
  ha,
  style,
  boxSize,
  boxMethod,
  onBox,
  hover,
  cursor,
  indicators,
  colours,
  digits,
  spec,
  strips,
  bands,
  compares,
  legs,
  zeroAt,
  onUncompare,
  hidden,
  onHide,
  moves,
  quoted,
  onTitle,
  children,
  layers = [],
}: LegendProps) {
  const look = useChartSettings(chart);
  // OHLC reads the drawn bar; in Heikin Ashi those are averages, so labelled HA.
  const drawnAt = (at: number) => ha?.[at] ?? rows[at]!;
  const tag = ha ? "HA " : "";
  /** This render's hover writes, each `(at, rest) => void` on its element, `rest` true while no bar is hovered; `paints` collects one as a ref. */
  const writes: ((at: number, rest: boolean) => void)[] = [];
  const paints =
    <E extends HTMLElement>(write: (el: E, at: number, rest: boolean) => void) =>
    (el: E | null) => {
      if (el) writes.push((at, rest) => write(el, at, rest));
    };
  const painted = useRef<{ writes: typeof writes; at: number; row?: Row }>({ writes, at: -1 });
  painted.current = { writes, at: -1 };
  const paint = useRef(() => {});
  paint.current = () => {
    const wanted = hover();
    const rest = wanted === null || wanted < 0 || wanted >= rows.length;
    const at = rest ? rows.length - 1 : wanted;
    // At rest the last bar reads apart from it hovered: a forward-shifted output reads its far right then.
    const key = rest ? -2 : at;
    // A tick rewrites the last row in place and renders no pane, so a new row object is a change of the bar shown.
    if (at < 0 || (key === painted.current.at && rows[at] === painted.current.row)) return;
    painted.current.at = key;
    painted.current.row = rows[at];
    for (const write of painted.current.writes) write(at, rest);
  };
  useLayoutEffect(() => paint.current());
  useEffect(() => cursor.subscribe(() => paint.current()), [cursor]);
  const shows = (el: HTMLElement, on: boolean) => (el.style.display = on ? "" : "none");
  const spread = spreadOf(symbol ?? "") !== null;
  const price = (v: number) => fmtPrice(v, spec, digits);
  const bricks = style === "line_break" || boxSize !== null ? brickTitle(style, String(boxSize ?? 0), boxMethod, look.line_break_lines, look.pnf_reversal) : null;
  const keys = ohlcOf(style);
  const dayChange = look.day_change && quoted?.change != null && quoted.change_pct != null && !spread ? { down: Number(quoted.change) < 0, text: moveText(Number(quoted.change), Number(quoted.change_pct), price) } : null;
  const zone = useDisplayTz();
  // A simulated feed is neither live nor delayed: the chip names the bars instead.
  const simulated = source === "synthetic";
  const late = liveness === "delayed" && delay !== null ? lagWords(delay) : null;
  const asOf = useMemo(() => asOfIn(zone), [zone]);
  // The plan behind a delay is the freshness sheet's, not the bars' status.
  const why =
    useNode<{ rows: FreshRow[] }>(late ? "data/freshness" : null)
      .data?.rows.filter((row) => row.product === "bars" && row.class === spec.class)
      .flatMap((row) => row.sources)
      .find((one) => one.source === source)?.why ?? null;
  const feed = source && providerName(source) !== source ? providerName(source) : null;
  const { market, now, calendar } = useMarket(spec.class, symbol ?? "");
  const day = market && calendar ? dayLine(now, spec.class, calendar, listing.exchange) : null;
  // When the pane last was live: its last tick, else its last bar.
  const ticked = lastTick ?? rows.at(-1)?.t ?? null;
  // In session a feed that streams nothing is said in words, not left to the card.
  const notLive = !simulated && liveness === "historical" && market?.market === "open" && ticked !== null;
  const words = simulated ? "Simulated" : notLive ? `Not live · as of ${clockIn(zone)(ticked * 1000)}` : late ? `Delayed ${late.replace(/ delayed$/, "")}` : liveness ? sentence(liveness) : "";
  // No quotes row names its overnight venue (Alpaca's quotes are SIP's; BOATS feeds only its overnight bars): claim none.
  // The rate-limit card shows who served the bars whenever there is a source; the status card says it only without one.
  const carded = source !== null;
  const sections = statusOf({ market, day, venue: null, now, liveness, simulated, late: late && remaining(delay!), why, feed, symbol: symbol ?? "", tick: ticked === null ? null : asOf(ticked), error, code, spans: carded ? undefined : { segments, gaps, at: asOf } });
  const view = useNode<{ profile?: boolean }>(`${chart}/view`).data;
  const profile = view?.profile ?? false;
  /** The volume band's bindings: their rows read volumes, not prices. */
  const banded = bandIds(indicators);
  /** Each binding's display name, `definition.source` (`VWAP`), where its outputs carry ids (`vwap`, `upper_1`). */
  const sources = useNode<Binding[]>(indicators.length > 0 ? `${chart}/indicators` : null).data;
  // No indicator reads no palette, so the legend renders without a document (legend.test.tsx): `usePalette` reads one always.
  const shade = useLook();
  const looks = useMemo(() => (indicators.length === 0 ? [] : looksOf(indicators, paletteAt(shade))), [indicators, shade]);

  // The legend shows `shown` until the flight samples it, then the new symbol.
  const box = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const flight = useFlight(box, content);
  const [shown, setShown] = useState(symbol);
  const head = shown === symbol && shown ? contractHead(shown, spec) : null;
  // The symbol button's visible words; its name starts with them (WCAG 2.5.3). The ticker shown is its `data-symbol`.
  const title = !shown || !look.title ? "" : head ? head.text + (head.dim ?? "") : named(shown, spec) ?? ((look.title_source !== "ticker" && shown === symbol && listing.description) || shown);
  /** The layer row whose model is open, by binding. */
  const [modelOf, setModelOf] = useState<string | null>(null);
  /** The chevron folded the price's rows away: the window's alone. */
  const [folded, setFolded] = useState(false);
  useEffect(() => {
    if (symbol === shown) return;
    const focused = box.current?.closest(".pane")?.getAttribute("data-active") === "true";
    if (shown === null || !focused) return setShown(symbol);
    // A frame later: the flight commits through flushSync, which an effect may not call.
    const frame = requestAnimationFrame(() => flight(() => setShown(symbol)));
    return () => cancelAnimationFrame(frame);
  }, [symbol]);

  /** The rows of the bindings drawn in strip `k` (-1 the price), one per binding, each output keeping its colour slot `n`; the price's ends with the profile's. */
  const rowsIn = (k: number) => {
    const shown = byBinding(indicators).filter(({ outputs }) => strips[outputs[0]!.n] === k);
    const profiled = k < 0 && profile;
    if (shown.length === 0 && !profiled) return null;
    return (
      <div className="lg-ind" data-eid="pane.legend.indicators" data-titles={look.indicator_titles} data-inputs={look.indicator_inputs} data-values={look.indicator_values}>
        {shown.map(({ id, outputs }) => {
          const { indicator: first, n: slot } = outputs[0]!;
          // Until the bindings are read, the output's own name.
          const binding = sources?.find((one) => one.id === id)?.definition;
          const source = binding?.source || first.name;
          // The row and its acts read the kernel's name, its title and inputs.
          const meta = first.meta;
          const layer = layers.find((one) => one.id === id);
          // A binding that stopped: its batch holds no rows, so the row names the fault in place of values; a layer's builder or stream, its last shapes kept.
          // A layer a link would ready says so, in place of its read's refusal.
          const fault = meta?.fault ?? (layer?.need ? { message: layer.need } : layer?.error ? { message: layer.error } : undefined);
          const show = meta?.show;
          // Visibility unticks the chart's interval: the row greys, a crossed eye before its name, no values.
          const out = show?.interval === false;
          const valued = !first.valueless && !fault && !out && show?.values !== false;
          const { name, inputs } = titleOf(meta, source);
          const keys = inputKeys(meta);
          const colour = (_: Indicator, n: number) => looks[n]?.color ?? colours[n % colours.length]!;
          const off = hidden.has(id);
          const unit = k < 0 ? null : unitFormat(indicators, strips, k, price);
          const format = (value: number) => (banded.has(id) ? volume(value) : k < 0 ? price(value) : unit ? unit(value) : value.toFixed(2));
          const valueAt = (indicator: Indicator, at: number, rest: boolean) => (bricks ? null : indicator.v[placed(indicator, at, rest)]);
          const any = (at: number, rest: boolean) => outputs.some(({ indicator }) => typeof valueAt(indicator, at, rest) === "number");
          const cellAt = (indicator: Indicator, n: number, at: number, rest: boolean) =>
            valueCell(indicator, placed(indicator, at, rest), valueAt(indicator, at, rest), { precision: banded.has(id) ? undefined : meta?.precision, format, served: colour(indicator, n) });
          return (
            // A small pane hides `.nm` and `.iv`, so the swatch is all there
            // is: its words go on its tip, as the liveness chip's do.
            <Fragment key={id}>
              <div
                className={off ? "r hid" : out ? "r out" : "r"}
                data-name={name}
                data-id={id}
                data-tip={bricks ? "Indicators read time bars" : undefined} data-tip-side="bottom"
                ref={paints((el, at, rest) => {
                  if (bricks || !valued) return;
                  const values = outputs.flatMap(({ indicator, n }) => cellAt(indicator, n, at, rest)?.text ?? []);
                  el.dataset.tip = `${name} ${values.length === 0 ? "—" : values.join(" ")}`;
                })}
              >
                {!first.valueless && (
                  <i
                    className="sw"
                    style={{ background: colour(first, slot) }}
                    ref={paints((el, at) => (el.style.background = cssOf(first.colors?.[at] ?? first.plot?.colors?.[0]) ?? colour(first, slot)))}
                  />
                )}
                {/* The double-click on a row's title opens its settings. */}
                <span className="lg-t" onDoubleClick={(event) => (event.stopPropagation(), editIndicator(id))}>
                  {fault && <FaultKey fault={fault} name={name} asOf={asOf} need={!meta?.fault && !!layer?.need} />}
                  {out && (
                    <span className="lg-out" data-eid="pane.legend.interval_hidden" role="img" aria-label="Hidden on this interval">
                      <EyeOff size={14} strokeWidth={1.75} />
                    </span>
                  )}
                  <span className="nm">{name}</span>
                  {layer?.raster && (
                    <span className="lg-key" data-eid="pane.legend.raster">
                      {spanText(layer.raster.spanMs)} · {cellText(layer.raster.lo, layer.raster.unit, price)}–{cellText(layer.raster.hi, layer.raster.unit, price)}
                    </span>
                  )}
                  {((show?.inputs !== false && inputs.length > 0) || meta?.origin !== undefined) && (
                    <span className="lg-in">
                      {/* A hovered input is named above it: RSI's 14 is its Length. */}
                      {show?.inputs !== false &&
                        inputs.map((one, k) => (
                          <span key={k} data-tip={keys[k] ? wordsOf(keys[k]) : undefined} data-tip-side="top">
                            {one}
                          </span>
                        ))}
                      {meta?.origin !== undefined && <span data-eid="pane.legend.origin">from {asOf(meta.origin)}</span>}
                    </span>
                  )}
                  {meta?.provider && (
                    <span className="lg-key" data-eid="pane.legend.provider">
                      via {AND.format(meta.provider.map(providerName))}
                    </span>
                  )}
                  {layer?.note && (
                    <span className="lg-note" data-eid="pane.legend.note">
                      {`· ${layer.note}`}
                    </span>
                  )}
                  {layer?.delay != null && (
                    <span className="lg-pill" data-chip="delay" data-eid="pane.legend.delay">
                      {lagWords(layer.delay)}
                    </span>
                  )}
                  {layer?.newest != null && now - layer.newest > STALE_S && (
                    <span className="lg-pill" data-chip="problem" data-eid="pane.legend.stale">
                      {`as of ${asOf(layer.newest)}`}
                    </span>
                  )}
                  {meta?.drawings?.bars && <span className="lg-cap">{panelCaption(meta.drawings.bars)}</span>}
                  {layer && (
                    <span className="plug-badge" data-eid="pane.legend.plugin" data-dropped={layer.dropped || undefined}>
                      {layer.plugin}
                    </span>
                  )}
                  {layer?.model && (
                    <button
                      type="button"
                      className="lg-model"
                      data-eid="pane.legend.model"
                      aria-label={`${name} model`}
                      aria-expanded={modelOf === id}
                      aria-controls={`${chart}:${id}:model`}
                      onClick={(event) => (event.stopPropagation(), setModelOf(modelOf === id ? null : id))}
                    >
                      Model
                    </button>
                  )}
                </span>
                <span className="lg-v">
                  {valued && outputs.map(({ indicator, n }, m) => (
                    <span
                      className="iv"
                      key={m}
                      ref={paints((el, at, rest) => {
                        const cell = cellAt(indicator, n, at, rest);
                        shows(el, cell !== null);
                        if (!cell) return;
                        el.textContent = cell.text;
                        el.style.color = cell.color;
                      })}
                    />
                  ))}
                  {valued && (
                    <span className="iv" ref={paints((el, at, rest) => shows(el, !any(at, rest)))}>
                      —
                    </span>
                  )}
                  {/* The Hide, Settings, Remove and More, over the values while the row is hovered. */}
                  <span className="lg-acts">
                    <button
                      type="button"
                      className="lg-act"
                      data-eid="pane.legend.eye"
                      aria-label={`${off ? "Show" : "Hide"} ${name}`}
                      data-tip={off ? "Show" : "Hide"}
                      data-tip-side="top"
                      aria-pressed={off}
                      onClick={() => onHide(id)}
                    >
                      {off ? <G.EyeOff size={18} strokeWidth={1.5} /> : <G.Eye size={18} strokeWidth={1.5} />}
                    </button>
                    <IndicatorSettings chart={chart} id={id} name={name} indicators={indicators} />
                    <button
                      type="button"
                      className="lg-act"
                      data-eid="pane.legend.remove"
                      aria-label={`Remove ${name}`}
                      data-tip="Remove"
                      data-tip-side="top"
                      onClick={() => {
                        acted("indicator_remove");
                        void send(removeIndicator(chart, id));
                      }}
                    >
                      <G.Trash size={17} strokeWidth={1.6} />
                    </button>
                    <More name={name} moves={moves(id)} />
                  </span>
                </span>
              </div>
              {layer?.model && modelOf === id && (
                <p className="lg-model-note" id={`${chart}:${id}:model`} data-eid="pane.legend.model.note">
                  <b>Model.</b> {layer.model}
                </p>
              )}
            </Fragment>
          );
        })}
        {profiled && (
          <div className={bricks ? "r off" : "r"} data-name="Volume Profile" data-tip={bricks ? "Profile reads time bars" : "Volume Profile"} data-tip-side="bottom">
            <i className="sw vp" />
            <span className="lg-t">
              <span className="nm">Volume Profile</span>
            </span>
            <span className="lg-v">
              <span className="lg-acts">
                <button
                  type="button"
                  className="lg-act"
                  aria-label="Remove Volume Profile"
                  data-tip="Remove"
                  data-tip-side="top"
                  disabled={!!bricks}
                  onClick={() => void send(setView(chart, { profile: false }))}
                >
                  <G.Trash size={17} strokeWidth={1.6} />
                </button>
              </span>
            </span>
          </div>
        )}
      </div>
    );
  };

  return (
    <>
    <div className="pane-hud">
    <div className="legend" data-eid="pane.legend">
      <div className="lg-morph" ref={box}>
      <div className="lg-morph-content" ref={content}>
      <div className="lg-id" data-eid="pane.legend.identity">
        {/* The titles: hovered, a card whose symbol and interval words open the search and the Change interval box. */}
        <span className="lg-t">
          <button type="button" className="sym" data-eid="pane.legend.symbol" aria-label={`${title} Change symbol`.trim()} data-tip={head?.why ?? "Change symbol"} data-tip-side="top" data-symbol={shown ?? undefined} onClick={() => onTitle("symbol")}>
            {shown && look.logo && <Logo symbol={shown} cls={spec.class} size={18} />}
            {shown && look.title && <span className="lg-name">{head ? <>{head.text}{head.dim && <span className="lg-dim">{head.dim}</span>}</> : title}</span>}
          </button>
          {timeframe && look.title && (
            <button type="button" className="meta" data-eid="pane.legend.interval" aria-label={`Change interval, ${intervalWord(timeframe)}`} data-tip="Change interval" data-tip-side="top" onClick={() => onTitle("interval")}>
              {intervalWord(timeframe)}
            </button>
          )}
          {listing.exchange && shown === symbol && look.title && (
            <span className="meta" data-eid="pane.legend.exchange">
              {listing.exchange}
            </span>
          )}
        </span>
        {boxSize !== null && <BoxField box={boxSize} onBox={onBox} />}
        {/* Its end: the flag and the ⋯, shown while hovered or on the focused pane of several. */}
        {symbol && item && (
          <span className="lg-acts" data-eid="pane.legend.series.acts">
            <FlagKey desk={chart.split("/")[1]!} item={item} />
            <SymbolMore item={item} spec={spec} exchange={listing.exchange} />
          </span>
        )}
      </div>
      <Status sections={sections} words={words} shown={notLive} />
      <Limits chart={chart} source={source} liveness={liveness} segments={segments} gaps={gaps} draws={draws} providers={providers} pin={pin} zone={zone} />
      {rows.length > 0 && (look.ohlc || look.bar_change || look.volume || dayChange) && (
        <div className="lg-ohlc" data-eid="pane.legend.ohlc" ref={paints((el, at) => (el.dataset.dir = drawnAt(at).c < drawnAt(at).o ? "down" : "up"))}>
          {bricks && (
            <span>
              <i>{bricks}</i>
            </span>
          )}
          {/* A spread's bar is flat, its legs' net close: one reading. */}
          {!look.ohlc ? null : spread ? (
            <span data-eid="pane.legend.net">
              <i>net</i>
              <b ref={paints((el, at) => (el.textContent = price(rows[at]!.c)))} />
            </span>
          ) : (
            keys.map((key) => (
              <span key={key}>
                {keys.length > 1 && <i>{`${tag}${key.toUpperCase()}`}</i>}
                <b ref={paints((el, at) => (el.textContent = price(drawnAt(at)[key])))} />
              </span>
            ))
          )}
          {look.bar_change && (
          <span
            data-eid="pane.legend.change"
            ref={paints((el, at) => {
              const said = change(rows[at]!, rows[at - 1] ?? null, price, drawnAt(at));
              shows(el, said !== null);
              if (!said) return;
              el.className = said.down ? "down" : "up";
              el.textContent = said.text;
            })}
          />
          )}
          {/* Status line › Last day change values: the kernel's day, toned by its own sign, whatever bar is hovered. */}
          {dayChange && (
            <span data-eid="pane.legend.day" className={dayChange.down ? "down" : "up"}>
              {dayChange.text}
            </span>
          )}
          {/* Status line › Volume: the bar's volume, valued in its direction's colour. */}
          {look.volume && !spread && (
            <span data-eid="pane.legend.vol">
              <i>Vol</i>
              <b ref={paints((el, at) => (el.textContent = volume(rows[at]!.v)))} />
            </span>
          )}
        </div>
      )}
      </div>
      </div>
      {!folded && rowsIn(-1)}
      {!folded && legs.length > 0 && (
        <div className="lg-ind" data-eid="pane.legs">
          {legs.map(({ id, words, color, refused, closes }) => {
            const off = hidden.has(id);
            const reads = (at: number) => {
              const close = closes?.[at];
              return typeof close === "number" ? price(close) : "—";
            };
            return (
              <div
                className={refused ? "r off" : off ? "r hid" : "r"}
                key={id}
                data-eid="pane.legs.row"
                data-tip={refused ?? undefined} data-tip-side="bottom"
                ref={paints((el, at) => !refused && (el.dataset.tip = `${words} ${reads(at)}`))}
              >
                <i className="sw" style={{ background: color }} />
                <span className="lg-t">
                  <span className="nm">{words}</span>
                </span>
                <span className="lg-v">
                  {!refused && <span className="iv" ref={paints((el, at) => (el.textContent = reads(at)))} />}
                  <span className="lg-acts">
                    <button type="button" className="lg-act" data-eid="pane.legend.eye" aria-label={`${off ? "Show" : "Hide"} ${words}`} data-tip={off ? "Show" : "Hide"} data-tip-side="top" aria-pressed={off} onClick={() => onHide(id)}>
                      {off ? <G.EyeOff size={18} strokeWidth={1.5} /> : <G.Eye size={18} strokeWidth={1.5} />}
                    </button>
                  </span>
                </span>
              </div>
            );
          })}
        </div>
      )}
      {!folded && compares.length > 0 && (
        <div className="lg-ind" data-eid="pane.compare">
          {compares.map(({ item, symbol, color, refused, closes }) => {
            const id = compareKey(item);
            const off = hidden.has(id);
            const reads = (at: number) => {
              const change = closes ? changeAt(closes, zeroAt, at) : null;
              return change === null ? "—" : `${change < 0 ? MINUS : "+"}${Math.abs(change).toFixed(2)}%`;
            };
            return (
              <div
                className={refused ? "r off" : off ? "r hid" : "r"}
                key={item}
                data-eid="pane.compare.row"
                data-symbol={item}
                data-tip={refused ?? undefined} data-tip-side="bottom"
                ref={paints((el, at) => !refused && (el.dataset.tip = `${symbol} ${reads(at)}`))}
              >
                <span className="lg-t">
                  <Logo symbol={symbol} cls={spec.class} size={18} />
                  <span className="nm">{symbol}</span>
                </span>
                <span className="lg-v">
                  {!refused && <span className="iv" style={{ color }} ref={paints((el, at) => (el.textContent = reads(at)))} />}
                  <span className="lg-acts">
                    <button type="button" className="lg-act" data-eid="pane.compare.eye" aria-label={`${off ? "Show" : "Hide"} ${symbol}`} data-tip={off ? "Show" : "Hide"} data-tip-side="top" aria-pressed={off} onClick={() => onHide(id)}>
                      {off ? <G.EyeOff size={18} strokeWidth={1.5} /> : <G.Eye size={18} strokeWidth={1.5} />}
                    </button>
                    <button type="button" className="lg-act" data-eid="pane.compare.remove" aria-label={`Remove ${symbol}`} data-tip="Remove" data-tip-side="top" onClick={() => onUncompare(item)}>
                      <G.Trash size={17} strokeWidth={1.6} />
                    </button>
                  </span>
                </span>
              </div>
            );
          })}
        </div>
      )}
      {(indicators.some((_, n) => strips[n]! < 0) || profile || legs.length > 0 || compares.length > 0) && (
        <button
          type="button"
          className="lg-fold"
          data-eid="pane.legend.fold"
          aria-label={folded ? "Show indicator legend" : "Hide indicator legend"}
          data-tip={folded ? "Show indicator legend" : "Hide indicator legend"} data-tip-side="bottom"
          aria-expanded={!folded}
          onClick={() => setFolded((was) => !was)}
        >
          {folded ? <ChevronDown size={15} strokeWidth={1.5} /> : <ChevronUp size={15} strokeWidth={1.5} />}
        </button>
      )}
    </div>
    {children}
    </div>
    {bands.map((band, k) =>
      band.h > 0 ? (
        <div className="legend lg-strip" key={k} data-eid="pane.legend.strip" style={{ top: Math.round(band.top) + 2 }}>
          {rowsIn(k)}
        </div>
      ) : null,
    )}
    <ScriptTables indicators={indicators} strips={strips} bands={bands} hidden={hidden} price={price} />
    </>
  );
}

/** Where an output's value is read at bar `at`: there, but at rest (`rest`, no bar hovered) its far right where it draws bars on (a positive offset), past the last bar. */
export const placed = (indicator: Indicator, at: number, rest: boolean): number => (rest && (indicator.plot?.offset ?? 0) > 0 ? indicator.v.length - 1 : at);

/** An output's value cell at bar `at` reading `value`: its text at the binding's `precision`, else in `format`; in the
 *  bar's colour when painted, else `served`, either without its alpha (the value draws opaque at any plot
 *  transparency); null with no value. */
export function valueCell(
  indicator: Indicator,
  at: number,
  value: number | null | undefined,
  o: { precision: number | undefined; format: (v: number) => string; served: string },
): { text: string; color: string } | null {
  if (typeof value !== "number") return null;
  return { text: o.precision === undefined ? o.format(value) : value.toFixed(o.precision), color: valueColour(indicator, at, o.served) };
}

/** The kernel's fault (`meta.fault`) for its card: what stopped and where (`threw at <at>`, its instant in `asOf`'s zone;
 *  `compile`), the message, and the script's `line:column` when known. */
export function faultParts(f: Fault, asOf: (t: number) => string): { kind: string | null; message: string; line: string | null } {
  return {
    kind: f.kind === undefined ? null : f.at === undefined ? f.kind : `${f.kind} at ${asOf(f.at)}`,
    message: f.message,
    line: f.line === undefined ? null : f.column === undefined ? `${f.line}` : `${f.line}:${f.column}`,
  };
}

/** A faulted binding's red !, before its name; pressed, a card with the fault's kind, message and line. A layer's `need` is
 *  what a link readies it with, its card's act Connections. */
function FaultKey({ fault, name, asOf, need = false }: { fault: Fault; name: string; asOf: (t: number) => string; need?: boolean }) {
  const { kind, message, line } = faultParts(fault, asOf);
  return (
    <Popover.Root>
      <Popover.Trigger className="lg-fault" aria-label={need ? `What ${name} needs` : `Error in ${name}`} data-tip={message} data-tip-side="top" onDoubleClick={(event) => event.stopPropagation()}>
        !
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={6}>
          <Popover.Popup className="lg-fault-card" render={(props) => <Float {...props} />} data-eid="pane.legend.fault" data-need={need || undefined}>
            <FaultCard kind={kind} message={message} line={line} />
            {need && (
              <Act className="lg-fault-act" eid="pane.legend.connections" onClick={() => openView("connections")}>
                Connections
              </Act>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

export function FaultCard({ kind, message, line }: ReturnType<typeof faultParts>) {
  return (
    <>
      {kind && <div className="lg-fault-kind">{kind}</div>}
      <div className="lg-fault-msg">{message}</div>
      {line && <div className="lg-fault-line">Line {line}</div>}
    </>
  );
}

/** The flag's press on the Desk's `item` flagged `was`: clears a set flag, else sets red; the kernel's refusal in its
 *  words, else null. */
export async function flagAct(desk: string, item: string, was: Flag | null, post = verb): Promise<string | null> {
  const answer = await post(`desk/${desk}/watchlist/flag`, { symbol: item, flag: was ? null : "red" });
  return answer.status === 200 ? null : refusalLine(answer.status, answer.body);
}

/** The flag on the title row: the Desk's flag through the watchlist's own act, red when set,
 *  cleared when set; a flag lasts only while its
 *  symbol is listed, so an unlisted symbol's is disabled. A refusal is said beside it and is its tip until the next press. */
function FlagKey({ desk, item }: { desk: string; item: string }) {
  const symbol = textOf(item);
  const list = useNode<{ flags: Record<string, Flag>; rows: { symbol: string }[] }>(`desk/${desk}/watchlist`).data;
  const flag = list?.flags[item] ?? null;
  const listed = flag !== null || (list?.rows.some((row) => row.symbol === item) ?? false);
  const [saidItem, setSaidItem] = useState<string | null>(null);
  const [said, say] = useSaid();
  const line = saidItem === item ? said : null;
  return (
    <>
      <button
        type="button"
        className="lg-act lg-flag"
        data-eid="pane.legend.flag"
        aria-label={flag ? `Unflag ${symbol}` : `Flag ${symbol}`}
        aria-pressed={flag !== null}
        aria-disabled={!listed}
        data-tip={line?.text ?? (listed ? undefined : `Add ${symbol} to the watchlist to flag it`)}
        data-tip-side="top"
        onClick={() => {
          if (!listed) return;
          say(null);
          void flagAct(desk, item, flag).then((refused) => {
            if (refused) {
              setSaidItem(item);
              say(refused);
            }
          });
        }}
      >
        <FlagTab flag={flag} className="lg-flag-glyph" />
      </button>
      <Said role="alert" className="problem lg-flag-said" data-eid="pane.legend.flag.refused" said={line} />
    </>
  );
}

/** A legend row's More: Move to, the panes the binding can go to. */
function More({ name, moves }: { name: string; moves: { words: string; act: () => void }[] }) {
  // The More is on every row; with no pane to move to, its Move to is disabled.
  return (
    <Menu.Root>
      <Menu.Trigger className="lg-act" data-eid="pane.legend.more" aria-label={`More for ${name}`} data-tip="More" data-tip-side="top">
        <G.More size={18} strokeWidth={1.5} />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side="bottom" align="start">
          <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="pane.legend.more.menu">
            <div className="ctxbox">
              <Menu.SubmenuRoot>
                <Menu.SubmenuTrigger className="ctx" data-eid="pane.legend.move" disabled={moves.length === 0}>
                  <span className="ic" />
                  <span className="lb">Move to</span>
                  <span className="kb">
                    <ChevronRight size={14} strokeWidth={1.75} />
                  </span>
                </Menu.SubmenuTrigger>
                <Menu.Portal>
                  <Menu.Positioner className="presets-layer" side="right" align="start">
                    <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="pane.legend.move.menu">
                      <div className="ctxbox">
                        {moves.map(({ words, act }) => (
                          <Menu.Item className="ctx" key={words} onClick={act}>
                            <span className="ic" />
                            <span className="lb">{words}</span>
                          </Menu.Item>
                        ))}
                      </div>
                    </Menu.Popup>
                  </Menu.Positioner>
                </Menu.Portal>
              </Menu.SubmenuRoot>
            </div>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

/** The bar's change on the one before, the `+0.12 (+0.05%)`, toned as its OHLC by the `drawn` bar's own
 *  direction, as the whole row is (an up bar's −0.09 is green); null on the first bar. */
export function change(row: Row, previous: Row | null, price: (v: number) => string, drawn: Pick<Row, "o" | "c"> = row): { down: boolean; text: string } | null {
  if (!previous) return null;
  const delta = row.c - previous.c;
  return { down: drawn.c < drawn.o, text: moveText(delta, previous.c === 0 ? 0 : (delta / previous.c) * 100, price) };
}

/** A move as the legend writes it: `+0.12 (+0.05%)`, one sign for both. */
function moveText(delta: number, pct: number, price: (v: number) => string): string {
  const sign = delta < 0 ? MINUS : "+";
  return `${sign}${price(Math.abs(delta))} (${sign}${Math.abs(pct).toFixed(2)}%)`;
}

/** The box as a number field: Enter or leaving it applies, and the pane snaps it to the tick. */
function BoxField({ box, onBox }: { box: number; onBox: (box: number) => void }) {
  const [text, setText] = useState(String(box));
  useEffect(() => setText(String(box)), [box]);
  const apply = () => {
    const wanted = Number(text);
    // Shown as it stands until a changed box answers.
    setText(String(box));
    if (wanted > 0) onBox(wanted);
  };
  return (
    <input
      className="tf box num"
      data-eid="pane.style.box"
      aria-label="Box size"
      type="number"
      min={0}
      step="any"
      value={text}
      onChange={(event) => setText(event.target.value)}
      onBlur={apply}
      onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
    />
  );
}
