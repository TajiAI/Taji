// The trading parts of `@taji/plugin/kit`: each reads the product its `of` or `value` names and draws it. The window's `taji.view`
// and a pane in a frame run this one copy: what differs between them (a read, a draft, a question) differs under `@taji/plugin`.
import { useMemo, type CSSProperties, type ReactNode } from "react";
import type { SurfaceAnswer } from "@taji/kit/options/surface";
import { OffChip } from "@taji/kit/ui/DelayedChip";
import Segmented from "@taji/kit/ui/Segmented";
import Tick from "@taji/kit/ui/Tick";
import { Grid, Stack, Stat, TakeawayRow } from "@taji/kit/ui/view/index";
import { Chart } from "../../chart/index";
import { Act, ask, classOf, decimalNumber, DelayedChip, draft, INDICATIVE, providerName, Refused, refusalLine, say, setChartSymbol, STAGE_LOADING, textOf, trackTerms, Unserved, useDisplayTz, useNode, usePickedAccount, useQuotes, useRows, useStage, type RowsBody } from "../../index";
import { axisTicks, plain, printed, type Format } from "./figures";

export type Row = Record<string, unknown>;

export type Source = { product: string; words?: Record<string, string> };

/** A column of a product's latest row or, inside `Each`, of its `row`. */
export type Binding = { product?: string; words?: Record<string, string>; row?: Row; column: string };

/** The view's own words: a caption, a read under way, an empty answer. */
const NOTE: CSSProperties = { margin: 0, fontSize: "var(--fs-dense)", lineHeight: "var(--lh-dense)", color: "var(--ink-2)" };

export function useSource(of: Source | null) {
  return useRows((of?.product ?? "") as Parameters<typeof useRows>[0], of && new URLSearchParams(of.words).toString());
}

/** The figures of a day's quote, streamed; any other column of `quotes` is read once. */
const STREAMED = ["last", "prev_close", "change", "change_pct", "session_close", "session_change", "session_change_pct"];

const NOTHING: Binding = { row: {}, column: "" };

/** Who served `body`: a provider, else the plugin that computed it. */
export const servedBy = (body: RowsBody | undefined) => (body?.provider ? providerName(body.provider) : (body?.computed_by?.plugin ?? null));

/** `binding`'s value as served, with who served it and when; `lapsed` why a streamed one is only the last known. */
export function useFigure({ product = "", words = {}, row, column }: Binding) {
  const symbol = words.symbols ?? "";
  const live = !row && product === "quotes" && STREAMED.includes(column) && symbol !== "" && !symbol.includes(",");
  const quote = useQuotes(live ? [symbol] : [])[0];
  const read = useSource(row || live ? null : { product, words });
  if (live) {
    const value = (quote as Row | undefined)?.[column] ?? null;
    return { value, error: value === null && quote?.refused ? new Error(quote.refused) : null, pending: !quote, by: null, at: quote?.as_of ?? null, delay: quote?.delayed ? (quote.delay ?? { provider: null, delay_s: null }) : null, lapsed: quote?.lapsed ?? null };
  }
  const { data, error, pending } = read;
  const from = row ?? data?.rows.at(-1);
  return { value: from?.[column] ?? null, error, pending, by: row ? null : servedBy(data), at: row ? null : (decimalNumber(from?.knowable_utc) ?? decimalNumber(from?.ts_utc)), delay: null, lapsed: null };
}

/** A figure with its change, who served it and when. */
export function Figure({ label, value, format, delta, deltaFormat }: { label: string; value: Binding; format?: Format; delta?: Binding; deltaFormat?: Format }) {
  const zone = useDisplayTz();
  const figure = useFigure(value);
  const change = useFigure(delta ?? NOTHING);
  if (figure.error) return <Unserved label={label} product={value.product} error={figure.error} />;
  return (
    <Stat
      label={label}
      value={figure.pending ? "…" : printed(figure.value, format, zone)}
      delta={printed(change.value, deltaFormat, zone)}
      source={figure.lapsed !== null ? <OffChip eid="view.off" lapsed why={figure.lapsed} /> : figure.delay ? <DelayedChip eid="view.delayed" delay={figure.delay} /> : figure.by}
      asOf={printed(figure.at, "date", zone)}
    />
  );
}

/** A figure whose moves flash. */
export function Live({ value, format }: { value: Binding; format?: Format }) {
  const zone = useDisplayTz();
  const figure = useFigure(value);
  if (figure.error) return <Unserved label={value.column} product={value.product} error={figure.error} />;
  return (
    <span className="num" style={{ fontSize: "var(--fs-title)", fontWeight: 600 }}>
      <Tick value={decimalNumber(figure.value)}>{figure.pending ? "…" : (printed(figure.value, format, zone) ?? "—")}</Tick>
      {figure.lapsed !== null ? <OffChip eid="view.off" lapsed why={figure.lapsed} short /> : figure.delay && <DelayedChip eid="view.delayed" delay={figure.delay} short />}
    </span>
  );
}

/** `of`'s figures handed to `children` in its order, each read by a hook of its own. */
export function Figures({ of: [first, ...rest], read = [], children }: { of: Binding[]; read?: ReturnType<typeof useFigure>[]; children: (figures: ReturnType<typeof useFigure>[]) => ReactNode }): ReactNode {
  const figure = useFigure(first ?? NOTHING);
  if (!first) return children(read);
  return (
    <Figures of={rest} read={[...read, figure]}>
      {children}
    </Figures>
  );
}

/** What stands where `of` has nothing to draw yet: why, that it is being read, or that it is empty. */
export function Waiting({ label, of, error, pending }: { label: string; of: Source; error: Error | null; pending: boolean }) {
  if (error) return <Unserved label={label} product={of.product} error={error} />;
  return (
    <p style={NOTE} role="status">
      {pending ? `Reading ${label.toLowerCase()}…` : "No rows yet"}
    </p>
  );
}

const MOST_ROWS = 24;

/** `children` once per row `of` serves. */
export function Each({ of, children }: { of: Source; children: (row: Row) => ReactNode }) {
  const { data, error, pending } = useSource(of);
  const rows = data?.rows ?? [];
  if (rows.length === 0) return <Waiting label="The rows" of={of} error={error} pending={pending} />;
  return (
    <Stack gap="s">
      <Grid min={200}>
        {rows.slice(0, MOST_ROWS).map((row, i) => (
          <TakeawayRow key={`${row.symbol}@${row.ts_utc ?? i}`} row={String(row.symbol ?? i + 1)}>
            {children(row)}
          </TakeawayRow>
        ))}
      </Grid>
      {rows.length > MOST_ROWS && (
        <p style={NOTE}>
          The first {MOST_ROWS} of {rows.length} rows
        </p>
      )}
    </Stack>
  );
}

/** Taji's series colours (`--series-1` to `--series-5`), as a chart takes them. */
const SERIES = [0x6494f2ff, 0xd667a3ff, 0xb48cffff, 0xaa9200ff, 0xc27ad8ff];

/** `[lo, hi]` over `values`, `room` of itself wider at each end, opened where they are all one. */
function spanOf(values: number[], room = 0): [number, number] {
  const [lo, hi] = values.reduce(([lo, hi], v) => [Math.min(lo, v), Math.max(hi, v)], [Infinity, -Infinity]);
  const pad = lo === hi ? Math.abs(lo) * 0.05 || 1 : (hi - lo) * room;
  return [lo - pad, hi + pad];
}

/** A chart in its box with round values along both axes. */
function Axes({ x, y, xText, yText, children }: { x: [number, number]; y: [number, number]; xText: (v: number) => string; yText: (v: number) => string; children: ReactNode }) {
  const up = axisTicks(...y, 4);
  const at = (v: number, [lo, hi]: [number, number]) => ((v - lo) / (hi - lo)) * 100;
  const tick: CSSProperties = { position: "absolute", fontSize: "var(--fs-micro)", color: "var(--ink-2)", whiteSpace: "nowrap" };
  return (
    <div className="num" style={{ display: "grid", gridTemplate: "160px 16px / auto minmax(0, 1fr)", gap: "var(--sp-4) var(--sp-8)" }}>
      <div aria-hidden style={{ position: "relative", width: `${Math.max(...up.map((v) => yText(v).length))}ch`, fontSize: "var(--fs-micro)" }}>
        {up.map((v) => (
          <span key={v} style={{ ...tick, right: 0, top: `${100 - at(v, y)}%`, transform: "translateY(-50%)" }}>
            {yText(v)}
          </span>
        ))}
      </div>
      {children}
      <div aria-hidden style={{ position: "relative", gridColumn: 2 }}>
        {axisTicks(...x, 5).map((v) => (
          <span key={v} style={{ ...tick, left: `${at(v, x)}%`, transform: `translateX(-${at(v, x)}%)` }}>
            {xText(v)}
          </span>
        ))}
      </div>
    </div>
  );
}

type Curve = { label: string; points: [number, number][]; dashed?: boolean };

const MOST_DOTS = 200;

/** Curves over one pair of axes, each point its own tip while they are few; `zero` draws the line at 0. */
function Curves({ label, curves, xText, yText, zero = false }: { label: string; curves: Curve[]; xText: (v: number) => string; yText: (v: number) => string; zero?: boolean }) {
  const points = useMemo(() => curves.flatMap((curve, i) => curve.points.map(([x, y]) => ({ x, y, i }))), [curves]);
  const rows = useMemo(() => {
    const dots = points.length > MOST_DOTS ? [] : points;
    return { length: dots.length, Line: dots.map((dot) => curves[dot.i]!.label), At: dots.map((dot) => xText(dot.x)), Value: dots.map((dot) => yText(dot.y)) };
  }, [points, curves, xText, yText]);
  if (points.length === 0) return <p style={NOTE}>No rows yet</p>;
  const x = spanOf(points.map((point) => point.x), 0.02);
  const y = spanOf([...points.map((point) => point.y), ...(zero ? [0] : [])], 0.04);
  const inkOf = (i: number) => SERIES[i % SERIES.length]!;
  return (
    <Stack gap="s">
      <Axes x={x} y={y} xText={xText} yText={yText}>
        <Chart<{ Line: string; At: string; Value: string }>
          label={label}
          rows={rows}
          shapes={({ w, h }, tokens) => {
            const across = (v: number) => ((v - x[0]) / (x[1] - x[0])) * w;
            const down = (v: number) => ((y[1] - v) / (y[1] - y[0])) * h;
            const dots = points.slice(0, rows.length);
            return {
              lines: [
                ...(zero ? [{ points: Float64Array.of(0, down(0), w, down(0)), rgba: tokens.muted, width: 1 }] : []),
                ...curves.map((curve, i) => ({ points: Float64Array.from(curve.points.flatMap(([px, py]) => [across(px), down(py)])), rgba: inkOf(i), width: 2, dashed: curve.dashed, label: curve.label })),
              ],
              scatter: {
                x: Float64Array.from(dots, (dot) => across(dot.x)),
                y: Float64Array.from(dots, (dot) => down(dot.y)),
                r: Float64Array.from(dots, () => 3),
                rgba: Uint32Array.from(dots, (dot) => inkOf(dot.i)),
                row: Uint32Array.from(dots, (_, i) => i),
              },
            };
          }}
        />
      </Axes>
      {curves.length > 1 && (
        <Stack row gap="s" style={NOTE}>
          {curves.map((curve, i) => (
            <span key={curve.label}>
              <span aria-hidden style={{ display: "inline-block", width: 16, marginRight: "var(--sp-4)", verticalAlign: "middle", borderTop: `2px ${curve.dashed ? "dashed" : "solid"} var(--series-${(i % SERIES.length) + 1})` }} />
              {curve.label}
            </span>
          ))}
        </Stack>
      )}
    </Stack>
  );
}

export type Column = { column: string; label?: string; format?: Format };

/** Columns of `of`'s rows as lines, in the order served. */
export function Lines({ of, columns }: { of: Source; columns: Column[] }) {
  const zone = useDisplayTz();
  const { data, error, pending } = useSource(of);
  const format = columns[0]?.format;
  const drawn = useMemo(() => {
    const rows = data?.rows ?? [];
    const day = new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric" });
    return {
      curves: columns.map(({ column, label }) => ({ label: label ?? column, points: rows.flatMap((row, i): [number, number][] => (decimalNumber(row[column]) === null ? [] : [[i, decimalNumber(row[column])!]])) })),
      xText: (at: number) => {
        const ts = decimalNumber(rows[at]?.ts_utc);
        return ts !== null ? day.format(ts * 1000) : Number.isInteger(at) && rows[at] ? String(at + 1) : "";
      },
    };
  }, [data, zone, columns]);
  const yText = useMemo(() => (v: number) => (format ? (printed(v, format, zone) ?? "") : plain(v)), [format, zone]);
  if (!data?.rows.length) return <Waiting label="The lines" of={of} error={error} pending={pending} />;
  return <Curves label={drawn.curves.map((curve) => curve.label).join(", ")} curves={drawn.curves} xText={drawn.xText} yText={yText} />;
}

/** How often `column` fell where, over the rows `of` serves. */
export function Histogram({ of, column }: { of: Source; column: string }) {
  const { data, error, pending } = useSource(of);
  const drawn = useMemo(() => {
    const values = (data?.rows ?? []).map((row) => decimalNumber(row[column])).filter((value) => value !== null);
    if (values.length === 0) return null;
    const [lo, hi] = spanOf(values);
    const count = Math.min(30, Math.max(5, Math.ceil(Math.sqrt(values.length))));
    const bins = Array.from({ length: count }, (_, i) => ({ from: lo + (i * (hi - lo)) / count, to: lo + ((i + 1) * (hi - lo)) / count, n: 0 }));
    for (const value of values) bins[Math.min(count - 1, Math.floor(((value - lo) / (hi - lo)) * count))]!.n += 1;
    const rows = { length: count, Range: bins.map((bin) => `${plain(bin.from)} to ${plain(bin.to)}`), Rows: Float64Array.from(bins, (bin) => bin.n) };
    return { lo, hi, bins, rows, n: values.length, most: Math.max(...bins.map((bin) => bin.n)) };
  }, [data, column]);
  if (!drawn) return <Waiting label="The distribution" of={of} error={error} pending={pending} />;
  const { lo, hi, bins, rows, n, most } = drawn;
  return (
    <Stack gap="s">
      <Axes x={[lo, hi]} y={[0, most]} xText={plain} yText={(v) => (Number.isInteger(v) ? String(v) : "")}>
        <Chart<{ Range: string; Rows: number }>
          label={`${column}, ${printed(n, "int", "UTC")} rows`}
          rows={rows}
          units={{ Rows: "count" }}
          shapes={({ w, h }) => ({
            rects: {
              x0: Float64Array.from(bins, (_, i) => (i * w) / bins.length),
              x1: Float64Array.from(bins, (_, i) => ((i + 1) * w) / bins.length - 1),
              y0: Float64Array.from(bins, (bin) => h - (bin.n / most) * h),
              y1: Float64Array.from(bins, () => h),
              rgba: Uint32Array.from(bins, () => SERIES[0]!),
              row: Uint32Array.from(bins, (_, i) => i),
            },
          })}
        />
      </Axes>
      <p style={NOTE}>
        {column}, {printed(n, "int", "UTC")} {n === 1 ? "row" : "rows"}
      </p>
    </Stack>
  );
}

/** Who serves an options answer, and how far it is from the market. */
type Feed = { provider: string | null; feed: string | null; delayed?: boolean; delay_s?: number | null };

function Served({ provider, feed, delayed = feed === "delayed", delay_s = null }: Feed) {
  return (
    <p style={NOTE}>
      {[provider && providerName(provider), feed === "indicative" && INDICATIVE].filter(Boolean).join(" · ")} {delayed && <DelayedChip eid="view.delayed" delay={{ provider, delay_s }} />}
    </p>
  );
}

type PayoffAnswer = Feed & {
  payoff: { vertices: [string, string][]; current: [string, string][]; what_ifs: { days: number; iv_shift_pct: string | number; curve: [string, string][] }[]; breakevens: string[]; max_gain: string | null; max_loss: string | null };
};

const pairs = (points: readonly (readonly [string, string])[]): [number, number][] => points.map(([x, y]) => [Number(x), Number(y)]);

const dollarText = (n: number) => printed(n, "dollars", "UTC") ?? "";

const plusText = (n: number) => (n > 0 ? `+${n}` : String(n));

/** An option position's profit by price: at expiry, today and under each what-if. */
export function Payoff({ of }: { of: Source }) {
  const { data, error, pending } = useNode<PayoffAnswer>(`${of.product}?${new URLSearchParams(of.words)}`);
  const payoff = data?.payoff;
  const curves = useMemo(
    () =>
      payoff && [
        { label: "At expiry", points: pairs(payoff.vertices) },
        ...(payoff.current.length ? [{ label: "Now", points: pairs(payoff.current) }] : []),
        ...payoff.what_ifs.map((one) => ({ label: `${plusText(one.days)}d, IV ${plusText(Number(one.iv_shift_pct))} pts`, points: pairs(one.curve), dashed: true })),
      ],
    [payoff],
  );
  if (!payoff || !curves) return <Waiting label="The payoff" of={of} error={error} pending={pending} />;
  if (payoff.vertices.length === 0) return <p style={NOTE}>No payoff: a leg has no price or implied volatility yet</p>;
  return (
    <Stack gap="s">
      <Curves label="Profit and loss by price" curves={curves} xText={plain} yText={dollarText} zero />
      <Grid min={100}>
        <Stat label="Max gain" value={payoff.max_gain === null ? "Unlimited" : dollarText(Number(payoff.max_gain))} />
        <Stat label="Max loss" value={payoff.max_loss === null ? "Unlimited" : dollarText(-Math.abs(Number(payoff.max_loss)))} />
        <Stat label="Break-even" value={payoff.breakevens.map((one) => plain(Number(one))).join(", ")} />
      </Grid>
      <Served {...data} />
    </Stack>
  );
}

const ivText = (iv: number) => `${plain(Number((iv * 100).toFixed(2)))}%`;

const daysText = (days: number) => `${plain(days)}d`;

/** Implied volatility by strike, a curve per expiry; with `tenors`, the nearest expiries' and at the money by days to expiry. */
export function Smile({ of, tenors = false }: { of: Source; tenors?: boolean }) {
  const asked = (words?: Record<string, string>) => `${of.product}?${new URLSearchParams({ ...of.words, ...words })}`;
  const { data: one, error, pending } = useNode<SurfaceAnswer>(asked());
  // Asked for no expiry, the kernel serves one smile: a surface asks again for the nearest it listed.
  const expiries = tenors && !of.words?.expiries && one ? [...new Set(one.atm.map((at) => at.expiry))].slice(0, SERIES.length).join(",") : "";
  const data = useNode<SurfaceAnswer>(expiries ? asked({ expiries }) : null).data ?? one;
  const smiles = useMemo(() => data?.smiles.map((smile) => ({ label: `${smile.expiry} ${smile.root}`, points: pairs(smile.points) })), [data]);
  const atm = useMemo(() => data && [{ label: "At the money", points: data.atm.map((one): [number, number] => [one.dte, Number(one.iv)]) }], [data]);
  if (!data || !smiles || !atm) return <Waiting label="Implied volatility" of={of} error={error} pending={pending} />;
  return (
    <Stack gap="s">
      <p style={NOTE}>Implied volatility by strike{smiles.length === 1 && `, ${smiles[0]!.label}`}</p>
      <Curves label="Implied volatility by strike" curves={smiles} xText={plain} yText={ivText} />
      {tenors && <p style={NOTE}>At the money, by days to expiry</p>}
      {tenors && <Curves label="At-the-money implied volatility by days to expiry" curves={atm} xText={daysText} yText={ivText} />}
      <Served provider={data.provider} feed={data.feed} />
    </Stack>
  );
}

/** An act a view offers, with what it carries beside it. */
export function Do({ eid, note, onClick, children }: { eid: string; note?: string; onClick: () => void; children: ReactNode }) {
  return (
    <Stack row gap="s" style={{ alignItems: "center" }}>
      <Act eid={eid} onClick={onClick}>
        {children}
      </Act>
      {note && <span style={NOTE}>{note}</span>}
    </Stack>
  );
}

/** Moves the chart this pane is linked to. */
export async function showOnChart(symbol: string) {
  try {
    await setChartSymbol(symbol);
  } catch (refused) {
    say(refused instanceof Refused ? refusalLine(refused.status, refused.body) : String(refused));
  }
}

/** Shows `symbol` on the chart this pane is linked to, or by `onShow`. */
export function Show({ symbol, onShow = showOnChart }: { symbol: string; onShow?: (symbol: string) => unknown }) {
  return (
    <Do eid="view.set_symbol" onClick={() => void onShow(symbol)}>
      Show {textOf(symbol)}
    </Do>
  );
}

/** Drafts `text` to your agent, with the row it stands on; you send it. */
export function AskAgent({ text, row }: { text: string; row?: Row }) {
  const go = async () => {
    try {
      const answer = await ask({ text, ...(row && { rows: [row] }) });
      if (answer === "none") say("No conversation is open here to draft in");
      if (answer === "kept") say("Your own draft stands: the question was not added");
    } catch (refused) {
      say(refused instanceof Error ? refused.message : String(refused));
    }
  };
  return (
    <Do eid="view.ask_draft" note={text} onClick={() => void go()}>
      Ask your agent
    </Do>
  );
}

/** Fills the ticket with an order (at `price`, else the last) for you to check; it places nothing. */
export function DraftOrder({ symbol, side, qty, price }: { symbol: string; side: "buy" | "sell"; qty?: string; price?: string }) {
  const stage = useStage();
  const account = usePickedAccount(classOf(symbol));
  const quote = useQuotes([symbol])[0];
  // A lapsed quote keeps its old price, which no order may start from.
  const last = quote?.lapsed === undefined ? (quote?.last ?? null) : null;
  const at = price ?? last;
  const go = async () => {
    if (!stage) return say(STAGE_LOADING);
    if (!account) return say(`No ${stage} account trades ${textOf(symbol)}`);
    if (!at) return say(`${textOf(symbol)} has no live price`);
    const answer = await draft(account.id, "stage", { symbol, side, order_type: "limit", price: at, spot: last ?? at, ...(qty && { qty }), live: stage === "live", ...(!price && trackTerms()) });
    say(answer.status === 200 ? `${textOf(symbol)} is in your ticket, not sent` : refusalLine(answer.status, answer.body));
  };
  return (
    <Do eid="view.stage_draft" onClick={() => void go()}>
      Draft {side} {qty} {textOf(symbol)}
    </Do>
  );
}

/** One of `options`, under its label. */
export function Choice({ label, options, value, onChange }: { label: string; options: { value: string; label: string }[]; value: string; onChange: (value: string) => void }) {
  return (
    <Stack gap="s" style={{ overflowX: "auto" }}>
      <span aria-hidden style={NOTE}>
        {label}
      </span>
      <Segmented aria-label={label} options={options} value={value} onValueChange={onChange} />
    </Stack>
  );
}
