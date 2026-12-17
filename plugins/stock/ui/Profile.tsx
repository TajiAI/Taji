// The `taji.profile` pane (`stock_panes.rs` `ProfileProps`): a profile product's latest row as bars by price, the first
// list column left of the axis and the second right, marks at the prices a values product's latest row holds, and a foot.
// Each mark is a `pane.anchor` a takeaway can ring. An optional line is a second product's list column on the price scale.
// Where a chart of the source's symbol publishes its price window, every price sits at that chart's y for it.
import { useEffectEvent, useId, useLayoutEffect, useRef, useState } from "react";
import { usePrices, yOf } from "@taji/kit/chart/prices";
import { Unserved, useProduct, type PaneProps, type Product, type RowsBody } from "@taji/plugin";
import "./profile.css";

type Column = { column: string; label?: string; format?: "price" | "dollars" | "text" };
export type ProfileProps = {
  source: { product: string; words?: Record<string, string> };
  columns: string[];
  marks?: { product: string; words?: Record<string, string>; columns: Column[]; foot?: Column; aside?: Column };
  line?: { product: string; words?: Record<string, string>; column: string };
  title?: string;
};

type Row = Record<string, unknown>;

/** `raw` as the props' object, or null where the pane holds none. */
export const propsOf = (raw: unknown): ProfileProps | null => (raw !== null && typeof raw === "object" && "source" in raw && "columns" in raw ? (raw as ProfileProps) : null);

/** A served figure: a decimal arrives as its exact text. */
const figure = (value: unknown): number | null => {
  if (value === null || value === undefined || value === "") return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
};
const list = (row: Row | undefined, name: string): number[] => {
  const v = row?.[name];
  return Array.isArray(v) ? v.map((one) => figure(one) ?? 0) : [];
};

const TWO = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

/** `+$1.84B`: signed, compact, two decimals. */
export function dollars(value: number): string {
  const abs = Math.abs(value);
  const [scaled, unit] = abs >= 1e9 ? [abs / 1e9, "B"] : abs >= 1e6 ? [abs / 1e6, "M"] : abs >= 1e3 ? [abs / 1e3, "K"] : [abs, ""];
  return `${value < 0 ? "−" : "+"}$${TWO.format(scaled)}${unit}`;
}

/** A mark's tone from its column's name: a call level up, a put level down, any other accent. */
const toneOf = (name: string) => (name.startsWith("call") ? "up" : name.startsWith("put") ? "down" : "accent");
const printed = (c: Column, n: number) => (c.format === "dollars" ? dollars(n) : TWO.format(n));
const query = (words?: Record<string, string>) => new URLSearchParams(words ?? {}).toString();

export default function Profile({ props: raw }: PaneProps) {
  const gradient = useId();
  const props = propsOf(raw);
  const source = useProduct<RowsBody>((props?.source.product ?? "") as Product, props ? query(props.source.words) : null);
  const marks = useProduct<RowsBody>((props?.marks?.product ?? "") as Product, props?.marks ? query(props.marks.words) : null);
  const curve = useProduct<RowsBody>((props?.line?.product ?? "") as Product, props?.line ? query(props.line.words) : null);
  const error = source.error ?? marks.error ?? curve.error;
  const snap = source.data?.rows.at(-1) as Row | undefined;
  const values = marks.data?.rows.at(-1) as Row | undefined;
  const prices = list(snap, "price");
  const chart = usePrices(props?.source.words?.symbols ?? null);
  const barsRef = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ top: 0, h: 0 });
  const measure = useEffectEvent(() => {
    const r = barsRef.current?.getBoundingClientRect();
    if (r && (r.top !== box.top || r.height !== box.h)) setBox({ top: r.top, h: r.height });
  });
  useLayoutEffect(() => measure());
  const windowed = chart !== null && prices.length > 0;
  useLayoutEffect(() => {
    const el = barsRef.current;
    if (!el || !windowed) return;
    const observer = new ResizeObserver(() => measure());
    observer.observe(el);
    return () => observer.disconnect();
  }, [windowed]);

  if (!props || prices.length === 0) {
    return (
      <section className="pf" data-eid="stock.profile">
        {props && error ? (
          <Unserved label="This profile" product={props.source.product} error={error} eid="stock.profile.unserved" />
        ) : props && (source.pending || marks.pending) ? (
          <p className="pending-line" role="status" data-eid="stock.profile.pending">
            Reading the profile…
          </p>
        ) : (
          <p className="pf-empty" data-eid="stock.profile.empty">
            {props ? "No rows yet" : "No profile yet: ask your agent for one"}
          </p>
        )}
      </section>
    );
  }

  const [leftName, rightName] = props.columns;
  const left = list(snap, leftName!);
  const right = rightName ? list(snap, rightName) : [];
  const step = prices.length > 1 ? prices[1]! - prices[0]! : 1;
  const [lo, hi] = [prices[0]! - step / 2, prices.at(-1)! + step / 2];
  // A price's y and a price span's height: px under the chart's window once the bars are measured, else % of the strikes' own range.
  const [at, size, unit, span] = chart && box.h > 0
    ? [(p: number) => yOf(chart, p) - box.top, (dp: number) => (dp / (chart.p1 - chart.p0)) * (chart.bottom - chart.top), "px", box.h]
    : [(p: number) => ((hi - p) / (hi - lo)) * 100, (dp: number) => (dp / (hi - lo)) * 100, "%", 100];
  const top = (p: number) => `${at(p)}${unit}`;
  const most = Math.max(1e-12, ...left.map(Math.abs), ...right.map(Math.abs));
  const width = (v: number | undefined, room: number) => `${(Math.abs(v ?? 0) / most) * room}%`;

  const shown = (props.marks?.columns ?? []).flatMap((c) => {
    const at = figure(values?.[c.column]);
    return at === null ? [] : [{ at, price: String(at), word: c.label ?? TWO.format(at).replace(/\.00$/, ""), tone: toneOf(c.column) }];
  });
  const foot = props.marks?.foot;
  const net = foot ? figure(values?.[foot.column]) : null;
  const aside = props.marks?.aside;
  const extra = aside ? figure(values?.[aside.column]) : null;
  const flipAt = figure(values?.[props.marks?.columns.find((c) => c.column === "flip")?.column ?? ""]);
  const flip = flipAt === null ? null : { at: flipAt };
  const curveRow = curve.data?.rows.at(-1) as Row | undefined;
  const ys = props.line ? list(curveRow, "price") : [];
  const ls = props.line ? list(curveRow, props.line.column) : [];
  const reach = Math.max(1e-12, ...ls.map(Math.abs));
  const pts = ys.flatMap((p, i) => (i < ls.length ? [[40 + (ls[i]! / reach) * 40, at(p)] as const] : []));
  const path = pts.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(2)} ${y.toFixed(2)}`).join("");
  const split = flip ? (at(flip.at) / span) * 100 : null;
  const label = `${props.title ?? props.source.product}: ${shown.map((m) => `${m.word} ${TWO.format(m.at)}`).join(", ")}`;

  return (
    <section className="pf" data-eid="stock.profile">
      <div className="pf-body" role="img" aria-label={label}>
        <div ref={barsRef} className="pf-bars" data-eid="pane.axis" style={chart ? { overflow: "hidden" } : undefined}>
          {prices.map((p, i) => (
            <div key={p} className="pf-row" style={{ top: top(p + step / 2), height: `${size(step)}${unit}` }}>
              <i className="pf-left" style={{ width: width(left[i], 40) }} />
              <i className="pf-right" style={{ width: width(right[i], 45) }} />
            </div>
          ))}
          {pts.length > 1 && (
            <svg className="pf-line" viewBox={`0 0 100 ${span}`} preserveAspectRatio="none" aria-hidden="true" data-eid="stock.profile.line">
              {split !== null && (
                <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2={span}>
                  <stop offset={`${split}%`} stopColor="var(--up)" />
                  <stop offset={`${split}%`} stopColor="var(--down)" />
                </linearGradient>
              )}
              <path className="pf-fill" d={`${path}L${pts.at(-1)![0].toFixed(2)} ${pts.at(-1)![1].toFixed(2)}L40 ${pts.at(-1)![1].toFixed(2)}L40 ${pts[0]![1].toFixed(2)}Z`} fill={split !== null ? `url(#${gradient})` : "var(--accent)"} />
              <path className="pf-stroke" d={path} stroke={split !== null ? `url(#${gradient})` : "var(--accent)"} />
            </svg>
          )}
          {flip && <i className="pf-flip" data-eid="stock.profile.flip" style={{ top: top(flip.at) }} />}
          {shown.map((m) => (
            <span key={m.price} className={`pf-mark pf-${m.tone}`} data-eid="pane.anchor" data-price={m.price} style={{ top: top(m.at) }}>
              {m.word}
            </span>
          ))}
        </div>
        {((foot && net !== null) || (aside && extra !== null)) && (
          <div className="pf-foot" data-eid="stock.profile.foot">
            {foot && net !== null && (
              <span className="pf-fig">
                <span>{foot.label ?? foot.column}</span>
                <b className={net >= 0 ? "pf-up" : "pf-down"}>{printed(foot, net)}</b>
              </span>
            )}
            {aside && extra !== null && (
              <span className="pf-fig pf-aside" data-eid="stock.profile.aside">
                <span>{aside.label ?? aside.column}</span>
                <b className={extra >= 0 ? "pf-up" : "pf-down"}>{printed(aside, extra)}</b>
              </span>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
