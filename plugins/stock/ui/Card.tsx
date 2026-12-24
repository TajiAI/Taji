// `taji.card`: a stored study's card, a product's latest row or a custom indicator's source, as the kernel serves them. The study's grammar is counts
// (M3 decision 10): the lead and each horizon as "x of n" beside the base rate on the same n, paths and the moves'
// bins from the kernel's quantiles, what moves the odds, the most similar days and today
// against them, the cases singly under the floor or where the card leads with each event, then gaps, what was assumed, the lease's layers and the fixed line.
// The table a study was run over stands above its card, drawn before the study is read. A `part` shows one of those figures alone; a product's row the kernel marks `delayed` (one derived off a late read) its D. Linked to a chart, a many-symbol card draws the kernel's rows of the chart's
// symbol. The window words nothing with trading meaning of its own (0001).
import { DelayedChip, latestRow, Refused, useDisplayTz, useNode, useProduct, type PaneProps, type Product } from "@taji/plugin";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";
import { named } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/state/item";
import type { RowsBody } from "@taji/kit/state/rows";
import type { Period, Spec, StudyCard, StudyRow, StudyRun } from "@taji/kit/state/study";
import { asOfIn } from "@taji/kit/state/time";
import Table, { type Columns } from "@taji/kit/table/Table";
import { said } from "@taji/kit/trade/refusal";
import { useState } from "react";
import Caveats from "./Caveats";
import DistributionFigure, { baseWord, between, counted } from "./Distribution";
import { Like, Similar, levelWord } from "./Near";
import Odds, { pill, sameHorizon } from "./Odds";
import PathsFigure, { bars, day, pct } from "./Paths";
import Source from "./Source";
import { StockRows, type TableProps } from "./Table";
import "./card.css";

const PARTS = ["head", "distribution", "near", "today", "splits"] as const;
type Part = (typeof PARTS)[number];
type StudyProps = { study: string; table?: string; part?: Part };
type ProductProps = { product: string; words?: Record<string, string>; columns: string[] };
type IndicatorProps = { indicator: string };

/** The pane's props as one of `CardProps`' three forms; null where none is set. */
export function cardProps(props: unknown): StudyProps | ProductProps | IndicatorProps | null {
  const p = props as (Partial<ProductProps> & { study?: unknown; table?: unknown; part?: unknown; indicator?: unknown }) | null | undefined;
  if (typeof p?.study === "string")
    return {
      study: p.study,
      ...(typeof p.table === "string" && { table: p.table }),
      ...(PARTS.includes(p.part as Part) && { part: p.part as Part }),
    };
  if (typeof p?.indicator === "string") return { indicator: p.indicator };
  if (typeof p?.product === "string" && Array.isArray(p.columns)) return { product: p.product, words: p.words ?? {}, columns: p.columns };
  return null;
}

const told = (error: Error) => (error instanceof Refused ? said(error.body) : error.message);

export default function Card({ deskId, paneId, props, chart, linked }: PaneProps) {
  const card = cardProps(props);
  return (
    <div className="stock-pane" data-eid="stock.card.root">
      {card === null || deskId === null ? (
        <p className="stock-empty" data-eid="stock.card.empty">
          No study or product chosen for this card.
        </p>
      ) : "indicator" in card ? (
        <Source deskId={deskId} indicator={card.indicator} />
      ) : "study" in card ? (
        <>
          {card.table && !card.part && <Over key={card.table} deskId={deskId} paneId={paneId} table={card.table} chart={chart} />}
          <Study deskId={deskId} paneId={paneId} id={card.study} part={card.part} chart={linked ? chart : null} />
        </>
      ) : (
        <Latest {...card} />
      )}
    </div>
  );
}

/** The stored table a study was run over, as its own pane draws it; a sort is this look's alone, the pane's props being the card's. */
function Over({ deskId, paneId, table, chart }: { deskId: string; paneId: number; table: string; chart: string | null }) {
  const [props, setProps] = useState<TableProps>({ source: { table }, columns: [], sort: null });
  return <StockRows deskId={deskId} paneId={paneId} chart={chart} props={props} onProps={setProps} />;
}

/** `card` as drawn while its link group's chart shows `symbol`: that symbol's rows, count since Keep and splits, where
 *  the kernel measured it among others; else whole. */
function filtered(card: StudyCard, symbol: string | null): StudyCard & { of?: number } {
  const one = card.by_symbol.find((rows) => rows.symbol === symbol);
  return one ? { ...card, symbols: [one.symbol], rows: one.rows, since_kept: one.since_kept, splits: one.splits, of: card.symbols.length } : card;
}

function Study({ deskId, paneId, id, part, chart }: { deskId: string; paneId: number; id: string; part?: Part; chart: string | null }) {
  const run = useNode<StudyRun>(`desk/${deskId}/studies/${id}`);
  const symbol = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  if (run.error)
    return (
      <p className="stock-said" role="alert" data-eid="stock.card.said">
        {told(run.error)}
      </p>
    );
  if (!run.data)
    return (
      <p className="pending-line" role="status" data-eid="stock.card.pending">
        Reading the study
      </p>
    );
  const { state, card, spec, done, of, reason } = run.data;
  if (state === "failed")
    return (
      <p className="stock-said" role="alert" data-eid="stock.card.said">
        {reason}
      </p>
    );
  // A spec is null only on a stored study that no longer reads, whose read answers 409 above.
  if (!card || !spec)
    return (
      <p className="pending-line" role="status" data-eid="stock.card.pending">
        {`Read ${done} of ${of} symbols`}
      </p>
    );
  return <StudyView run={{ ...run.data, card: filtered(card, symbol), spec }} deskId={deskId} paneId={paneId} part={part} />;
}

/** One dot per period, `lit` of them filled; none past 100, which no eye counts and the lead already says. A null label: text beside it says the count. */
function Dots({ n, lit, tone, label }: { n: number; lit: number; tone: "hit" | "base"; label: string | null }) {
  if (n > 100) return null;
  return (
    <span className={`dots-row dots-${tone}`} {...(label === null ? { "aria-hidden": true } : { role: "img", "aria-label": label })}>
      {Array.from({ length: n }, (_, i) => (
        <i key={i} className={i < lit ? "dots-on" : "dots-off"} />
      ))}
    </span>
  );
}

/** The first row's lead, its hits as dots beside the base's on the same n, the kernel's verdict, and the first split's sides at its horizon. */
function Head({ run }: { run: StudyRun & { card: StudyCard; spec: Spec } }) {
  const row = run.card.rows[0];
  if (!row) return null;
  const { n, hits, test } = row.all;
  const base = test && { lit: test.base_hits, label: `${baseWord(run.spec.hit)}: ${of(test.base_hits, n)}` };
  const split = run.card.splits?.[0];
  return (
    <div className="stock-head" data-eid="stock.card.head">
      {run.card.narrowed && <p className="stock-only">{run.card.narrowed}</p>}
      <p className="stock-lead">{row.lead}</p>
      <Dots n={n} lit={hits} tone="hit" label={`${of(hits, n)} hit`} />
      {row.all.interval && <p className="stock-interval">{`95% interval: ${between(row.all)}`}</p>}
      {base && (
        <>
          <p className="dots-caption">{base.label}</p>
          <Dots n={n} lit={base.lit} tone="base" label={null} />
        </>
      )}
      <p className="stock-verdict">{row.verdict}</p>
      {split && (
        <ul className="odds-chips" data-eid="stock.card.chips">
          {split.rows
            .filter((side) => sameHorizon(side.horizon, row.horizon))
            .map((side) => (
              <li key={String(side.above)}>{`${split.sides[side.above ? 0 : 1]} · ${counted(side.all)} · ${pill(side.all)}`}</li>
            ))}
        </ul>
      )}
    </div>
  );
}

/** `1 day`, `20 days`, `Session`. */
function horizonOf(row: StudyRow, bar: string): string {
  return row.horizon === "session" ? "Session" : bars(row.horizon.bars, bar);
}

const of = (hits: number, n: number) => `${hits} of ${n}`;

/** A row's return at quantile `i` (10th, 25th, median, 75th, 90th) as a percent; empty under the floor, which has none. */
const quantile = (row: StudyRow, i: number) => (row.finding.state === "rate" ? pct(row.finding.quantiles[i]!) : "");

function horizonColumns(bar: string): Columns<StudyRow> {
  return [
    { id: "horizon", header: "Horizon", cell: ({ row }) => horizonOf(row.original, bar) },
    { id: "hits", header: "Hits", cell: ({ row }) => <>{of(row.original.all.hits, row.original.all.n)}{row.original.all.interval && <span className="odds-interval">{between(row.original.all)}</span>}</>, meta: { n: true } },
    { id: "base", header: "Base rate", cell: ({ row }) => (row.original.all.test ? of(row.original.all.test.base_hits, row.original.all.n) : ""), meta: { n: true } },
    { id: "median", header: "Median", cell: ({ row }) => quantile(row.original, 2), meta: { n: true } },
    { id: "spread", header: "10th to 90th", cell: ({ row }) => (row.original.finding.state === "rate" ? `${quantile(row.original, 0)} to ${quantile(row.original, 4)}` : ""), meta: { n: true } },
  ];
}

type Case = Period & { horizon: string };
const CASES: Columns<Case> = [
  { id: "at", header: "Entry", accessorFn: (row) => row.at, cell: ({ row }) => day(row.original.at) },
  { id: "events", header: "Events", accessorFn: (row) => row.events, cell: ({ row }) => row.original.events, meta: { n: true } },
  { id: "ret", header: "Return", accessorFn: (row) => row.ret, cell: ({ row }) => pct(row.original.ret), meta: { n: true } },
  { id: "implied", header: "Implied", accessorFn: (row) => row.implied, cell: ({ row }) => (row.original.implied == null ? "" : `±${(row.original.implied * 100).toFixed(1)}%`), meta: { n: true } },
  { id: "hit", header: "Hit", accessorFn: (row) => Number(row.hit), cell: ({ row }) => (row.original.hit ? "Hit" : "Missed") },
];

/** One part of the card alone, or the line saying the card has none. */
function PartView({ run, part }: { run: StudyRun & { card: StudyCard; spec: Spec }; part: Part }) {
  const { card } = run;
  const row = card.rows[0];
  const none = (line: string) => <p className="stock-empty">{line}</p>;
  switch (part) {
    case "head":
      return (
        <>
          <Kept card={card} />
          <Head run={run} />
        </>
      );
    case "distribution":
      return row?.distribution ? <DistributionFigure distribution={row.distribution} all={row.all} base={baseWord(run.spec.hit)} edge={row.edge} /> : none(row?.too_narrow ? narrow(row.too_narrow) : "No distribution on this card.");
    case "near":
      return card.near ? <Similar near={card.near} /> : none("This study matches no days.");
    case "today":
      return card.near ? <Like near={card.near} level={levelWord(run.spec)} /> : none("This study matches no days.");
    case "splits":
      return card.splits?.length && row ? <Odds splits={card.splits} whole={row} /> : none("This study names no splits.");
  }
}

const narrow = (bins: number) => `Moves need too many bins of ${bins}: widen bins.`;

function Kept({ card }: { card: StudyCard }) {
  return (
    card.since_kept && (
      <p className="stock-kept" data-eid="stock.card.kept">
        {card.since_kept.lead}
      </p>
    )
  );
}

/** What the study read, one line: each provider by the name a person reads, then each tool as the kernel says it; none on a card stored before it carried them. */
function Sources({ card }: { card: StudyCard }) {
  const { providers, tools } = card.sources;
  const parts = [providers.map(named).join(", "), ...tools.map((tool) => tool.said ?? tool.name)].filter(Boolean);
  return parts.length > 0 ? <p className="stock-about" data-eid="stock.card.sources">{`Sources: ${parts.join(" · ")}`}</p> : null;
}

function StudyView({ run, deskId, paneId, part }: { run: StudyRun & { card: StudyCard & { of?: number }; spec: Spec }; deskId: string; paneId: number; part?: Part }) {
  const { card } = run;
  if (part)
    return (
      <div className="stock-card" data-eid="stock.card" data-part={part} tabIndex={0}>
        <PartView run={run} part={part} />
      </div>
    );
  const pathed = card.rows.filter((row) => row.paths);
  const cases: Case[] = card.rows.flatMap((row) => (row.finding.state === "insufficient" || row.finding.state === "each_event" ? row.finding.cases.map((one) => ({ ...one, horizon: horizonOf(row, card.bar) })) : []));
  const grouped = new Set(cases.map((one) => one.horizon)).size > 1;
  const symbol = pathed.find((row) => row.paths!.today)?.paths!.today!.symbol ?? (card.symbols.length === 1 ? card.symbols[0]! : null);
  const span = card.from_utc !== null && card.to_utc !== null ? ` · ${day(card.from_utc)} to ${day(card.to_utc)}` : "";
  const others = card.on_focus > 0 ? ` · ${card.on_focus} other ${card.on_focus === 1 ? "study" : "studies"} on these symbols in the last 90 days` : "";

  return (
    // A tab stop: the card holds no control, and its pane's body scrolls, so a key can scroll it.
    <div className="stock-card" data-eid="stock.card" tabIndex={0}>
      {card.stated && <p className="stock-note">{card.stated}</p>}
      <Kept card={card} />
      <Head run={run} />
      <p className="stock-about">{`${card.of ? `${textOf(card.symbols[0]!)} of ${card.of} symbols measured` : card.symbols.length > 0 ? card.symbols.map(textOf).join(", ") : "No symbol measured"} · ${card.timeframe} bars${span} · variant ${card.variant} of ${card.variants}${others}`}</p>
      {card.recorded_from && (
        <p className="stock-note" data-eid="stock.card.recorded">
          {card.recorded_from}
        </p>
      )}
      {card.implied_moves && (
        <p className="stock-note" data-eid="stock.card.implied">
          {card.implied_moves}
        </p>
      )}
      <Sources card={card} />
      {card.listed && <p className="stock-about">{card.listed}</p>}
      <Table
        dense
        columns={horizonColumns(card.bar)}
        rows={card.rows}
        rowKey={(_, i) => `${i}`}
        empty="No horizon measured"
        label="Horizons"
        after={(row) => (
          <tr className="detail">
            <td colSpan={5}>{`${card.rows.length > 1 ? `${row.verdict}. ` : ""}Recent fifth: ${counted(row.recent)}; before it: ${counted(row.rest)}.`}
              <span className="stock-counts" data-eid="stock.card.counts">{`${row.events} events · ${row.days} days · ${row.all.n} periods`}</span>
            </td>
          </tr>
        )}
      />
      {pathed.map((row, i) => {
        const paths = row.paths!;
        return (
          <section key={i} className="stock-figs">
            <PathsFigure paths={paths} bar={card.bar} />
            {row.distribution ? (
              <DistributionFigure distribution={row.distribution} all={row.all} base={baseWord(run.spec.hit)} edge={row.edge} />
            ) : (
              row.too_narrow && <p className="stock-note">{narrow(row.too_narrow)}</p>
            )}
          </section>
        );
      })}
      {card.splits && card.splits.length > 0 && card.rows[0] && (
        <section className="stock-figs">
          <h3 className="stock-label">What moves the odds</h3>
          <Odds splits={card.splits} whole={card.rows[0]} />
        </section>
      )}
      {card.near && (
        <>
          <section className="stock-figs">
            <h3 className="stock-label">Most similar days</h3>
            <Similar near={card.near} />
          </section>
          <section className="stock-figs">
            <h3 className="stock-label">Like today</h3>
            <Like near={card.near} level={levelWord(run.spec)} />
          </section>
        </>
      )}
      {cases.length > 0 && (
        <section data-eid="stock.card.cases">
          <h3 className="stock-label">{`Cases, ${cases.length}`}</h3>
          <Table dense columns={cases.some((c) => c.implied != null) ? CASES : CASES.filter((c) => c.id !== "implied")} rows={cases} rowKey={(row, i) => `${row.horizon}/${i}`} empty={null} label="Cases" group={grouped ? (row) => row.horizon : undefined} />
        </section>
      )}
      <Caveats gaps={card.gaps} assumed={card.assumed} eid="stock.card" />
      {card.not_point_in_time && <p className="stock-note">{card.not_point_in_time}</p>}
      <p className="stock-note">{`${card.costs} ${card.survivorship}`}</p>
      <Leased deskId={deskId} paneId={paneId} symbol={symbol} timeframe={card.timeframe} />
      <p className="stock-fixed" data-eid="stock.card.fixed">
        {card.fixed}
      </p>
    </div>
  );
}

/** A `GET /read/plugins` row as far as its layers' names. */
type Listed = { layers?: { id: string; label: string }[] };

/** The layers an answer's lease draws on its chart, by name, and the symbol and bars that chart needs to draw them. */
function Leased({ deskId, paneId, symbol, timeframe }: { deskId: string; paneId: number; symbol: string | null; timeframe: string }) {
  const lease = useNode<LayoutNode>(`desk/${deskId}/layout`).data?.answers?.find((one: Answer) => one.pane_id === paneId)?.lease;
  const plugins = useNode<Listed[]>("plugins").data;
  if (!lease || lease.layers.length === 0) return null;
  const label = (id: string) => plugins?.flatMap((one) => one.layers ?? []).find((layer) => layer.id === id)?.label ?? id;
  const names = lease.layers.map((layer) => label(layer.definition)).join(", ");
  return (
    <p className="stock-note" data-eid="stock.card.lease">
      {symbol === null ? `On the chart: ${names}.` : `On the chart: ${names}, drawn while it shows ${textOf(symbol)} on ${timeframe} bars.`}
    </p>
  );
}

/** A cell as served: a number to at most four places, a null empty, never zero. */
const cellText = (value: unknown) => (value === null || value === undefined ? "" : typeof value === "number" ? value.toLocaleString("en-US", { maximumFractionDigits: 4 }) : String(value));

/** A product's latest row, `columns` of it, each value's source and time on focus. */
function Latest({ product, words, columns }: ProductProps) {
  const zone = useDisplayTz();
  const answer = useProduct<RowsBody>(product as Product, new URLSearchParams(words).toString());
  if (answer.error)
    return (
      <p className="stock-said" role="alert" data-eid="stock.card.said">
        {told(answer.error)}
      </p>
    );
  if (!answer.data)
    return (
      <p className="pending-line" role="status" data-eid="stock.card.pending">
        {`Reading ${product}`}
      </p>
    );
  const { rows, provider, computed_by, model } = answer.data;
  const row = latestRow(rows, { product, words });
  if (!row)
    return (
      <p className="stock-empty" data-eid="stock.card.empty">
        {`No ${product} row served.`}
      </p>
    );
  const asOf = asOfIn(zone);
  const at = (key: string) => (typeof row[key] === "number" ? asOf(row[key]) : null);
  const stamp = [
    provider ?? "Source unstated",
    computed_by && `computed by ${computed_by.plugin} ${computed_by.version}`,
    model,
    at("ts_utc") && `as of ${at("ts_utc")}`,
    at("knowable_utc") && `knowable ${at("knowable_utc")}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <div className="stock-card" data-eid="stock.card">
      <dl className="stock-values">
        {columns.map((column) => (
          <div key={column}>
            <dt>{column}</dt>
            <dd tabIndex={0} data-tip={stamp}>
              {cellText(row[column])}
            </dd>
          </div>
        ))}
      </dl>
      {row.delayed === true && <DelayedChip eid="stock.card.delayed" delay={{ provider: typeof row.provider === "string" ? row.provider : provider, delay_s: typeof row.delay_s === "number" ? row.delay_s : null }} />}
      <p className="stock-note">{stamp}</p>
    </div>
  );
}
