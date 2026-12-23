// The Financials' Forecast tab: what analysts expect of a stock. The price target and the analysts' views
// (`get/fundamentals` `kind=analyst`), the consensus by period (`get/estimates`) and the firms' rating changes
// (`get/ratings`), a block each that says so where nothing serves it; every figure the kernel's.
import { useEffect, useEffectEvent, useMemo, useState, type ReactNode } from "react";
import { dayWords, rowsOf } from "@taji/kit/filings/rows";
import { figure } from "@taji/kit/financials/Chart";
import { actionWord, estimatesOf, gradeMove, priceTargetOf, ratingKey, targetMove, trackOf, viewsOf, type Estimate, type Move, type PriceTarget, type Rating, type View } from "@taji/kit/financials/forecast";
import { signedPct } from "@taji/kit/financials/rows";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import Table, { type Columns } from "@taji/kit/table/Table";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { Unserved, usePaneShown, useProduct, useQuote, useRows } from "@taji/plugin";
import Empty from "./Empty";
import { Block, broke, FinTable, Reading, type Period } from "./parts";

export const analystAsk = (item: string) => `${symbolsWord(item)}&kind=analyst`;
export const ratingsAsk = (item: string) => `${symbolsWord(item)}&limit=50`;

/** `item`'s streamed quote. The kernel's upside is off the last price as it answered, so while the pane is shown and the
 *  price streams, `reread` asks the analyst answer again each minute. */
export function useLastBeside(item: string, reread: () => void) {
  const quote = useQuote(item, true);
  const streams = usePaneShown() && quote.trade !== null && !quote.refused && !quote.lapsed;
  const again = useEffectEvent(reread);
  useEffect(() => {
    if (!streams) return;
    const every = setInterval(() => again(), 60_000);
    return () => clearInterval(every);
  }, [streams]);
  return quote;
}

const price = (n: number) => figure(n, "price");

/** A mark `at` percent along the track, its word held inside the track's ends. */
const Mark = ({ at, kind, children }: { at: number; kind: "mean" | "last"; children: ReactNode }) => (
  <span className="fo-at" data-mark={kind} style={{ transform: `translateX(${at}%)` }}>
    <i />
    <span style={{ transform: `translateX(${-at}%)` }}>{children}</span>
  </span>
);

const Figure = ({ name, children }: { name: string; children: ReactNode }) => (
  <div>
    <dt>{name}</dt>
    <dd>{children}</dd>
  </div>
);

/** The targets' track with the mean and the streamed last price on it, over the same prices as figures. */
function Target({ item, target, reread }: { item: string; target: PriceTarget; reread: () => void }) {
  const quote = useLastBeside(item, reread);
  const last = quote.trade?.price ?? null;
  const at = trackOf(target, last);
  const { low, mean, high, upside } = target;
  return (
    <>
      {at && (
        <div
          className="fo-track"
          role="img"
          data-eid="financials.forecast.track"
          aria-label={`Price targets run from ${price(low!)} to ${price(high!)}${mean === null ? "" : `, their mean ${price(mean)}`}${last === null ? "" : `; the last price is ${price(last)}`}.`}
        >
          <i className="fo-range" style={{ transform: `translateX(${at.low}%) scaleX(${(at.high - at.low) / 100})` }} />
          {at.mean !== null && <Mark at={at.mean} kind="mean">Mean</Mark>}
          {at.last !== null && <Mark at={at.last} kind="last">Last price</Mark>}
        </div>
      )}
      <dl className="fo-figures">
        {low !== null && <Figure name="Low">{price(low)}</Figure>}
        {mean !== null && (
          <Figure name="Mean">
            {price(mean)} {upside !== null && <span className={upside >= 0 ? "fn-up" : "fn-down"}>({signedPct(upside)})</span>}
          </Figure>
        )}
        {high !== null && <Figure name="High">{price(high)}</Figure>}
        {last !== null && (
          <Figure name="Last price">
            {price(last)} {quote.delay && <DelayedChip eid="financials.forecast.delayed" delay={quote.delay} short />}
          </Figure>
        )}
      </dl>
    </>
  );
}

/** A bar a view, its share of the analysts counted, and how many they are where every view is stated. */
export function Views({ views }: { views: View[] }) {
  const total = views.reduce((sum, one) => sum + one.count, 0);
  return (
    <>
      <div className="fo-views" role="img" aria-label={`Analysts' views: ${views.map((one) => `${one.count} ${one.name.toLowerCase()}`).join(", ")}.`} data-eid="financials.forecast.bars">
        {views.map(({ name, count }) => (
          <div key={name} data-view={name.toLowerCase()}>
            <span>{name}</span>
            <span className="fo-bar">
              <i style={{ width: `${total ? (count / total) * 100 : 0}%` }} />
            </span>
            <b>{count}</b>
          </div>
        ))}
      </div>
      {views.length === 3 && (
        <p className="fo-count">
          {total} {total === 1 ? "analyst" : "analysts"}
        </p>
      )}
    </>
  );
}

const TONES: Partial<Record<NonNullable<Rating["action"]>, string>> = { upgrade: "fn-up", downgrade: "fn-down" };

/** What it moved to over what it moved from, so a cut never hides the newer. */
const Moved = ({ move: { to, from } }: { move: Move }) => (
  <span className="fn-who" data-tip={from ? `${to} from ${from}` : to} data-tip-cut>
    <span>{to}</span>
    {from && <span className="t3">from {from}</span>}
  </span>
);

const COLUMNS: Columns<Rating> = [
  { id: "date", header: "Date", cell: ({ row }) => (row.original.date ? dayWords(row.original.date) : "—"), meta: { width: "120px" } },
  {
    id: "firm",
    header: "Firm",
    cell: ({ row }) => (
      <span className="fn-who" data-tip={[row.original.firm, row.original.analyst].filter(Boolean).join(", ")} data-tip-cut>
        <span>{row.original.firm}</span>
        {row.original.analyst && <span className="t3">{row.original.analyst}</span>}
      </span>
    ),
    meta: { width: "188px" },
  },
  { id: "action", header: "Action", cell: ({ row }) => <span className={row.original.action ? TONES[row.original.action] : undefined}>{actionWord(row.original.action)}</span>, meta: { width: "112px" } },
  { id: "rating", header: "Rating", cell: ({ row }) => <Moved move={gradeMove(row.original)} />, meta: { width: "172px" } },
  { id: "target", header: "Target", cell: ({ row }) => <Moved move={targetMove(row.original)} />, meta: { width: "128px", n: true } },
];

export default function Forecast({ item }: { item: string }) {
  const analyst = useProduct<unknown>("fundamentals", analystAsk(item));
  const estimates = useRows("estimates", symbolsWord(item));
  const ratings = useRows("ratings", ratingsAsk(item));
  const [period, setPeriod] = useState<Period>("annual");
  const target = useMemo(() => priceTargetOf(analyst.data), [analyst.data]);
  const views = useMemo(() => viewsOf(analyst.data), [analyst.data]);
  const table = useMemo(() => estimatesOf(rowsOf<Estimate>(estimates.data), period, new Date().toISOString().slice(0, 10)), [estimates.data, period]);
  const estimated = rowsOf<Estimate>(estimates.data).length > 0;
  const changes = rowsOf<Rating>(ratings.data);
  const reads = [estimates, analyst, ratings];
  if (!target && !views.length && !estimated && !changes.length && !reads.some((one) => one.pending))
    return <Empty item={item} label="The forecast" product="estimates" error={(reads.find((one) => broke(one.error)) ?? estimates).error} eid="financials.unserved" />;
  return (
    <>
      <div className="fn-cards fo-cards">
        <Block title="Price target" eid="financials.forecast.target" pending={analyst.pending}>
          {target ? <Target item={item} target={target} reread={analyst.reread} /> : analyst.pending ? <div className="fo-wait" /> : <Unserved label="The price target" product="fundamentals" kind="analyst" error={analyst.error} />}
        </Block>
        <Block title="Analysts' views" eid="financials.forecast.views" pending={analyst.pending}>
          {views.length ? <Views views={views} /> : analyst.pending ? <div className="fo-wait" /> : <Unserved label="The analyst rating" product="fundamentals" kind="analyst" error={analyst.error} />}
        </Block>
      </div>
      <Block title="Estimates" eid="financials.forecast.estimates" pending={estimates.pending} period={estimated ? period : undefined} onPeriod={setPeriod}>
        {table || estimates.pending ? (
          <FinTable table={table ?? { periods: [], lines: [] }} eid="financials.table.estimates" label="Estimates" pending={estimates.pending} />
        ) : estimated ? (
          <p className="fo-none">
            No {period} estimates for {textOf(item)}.
          </p>
        ) : (
          <Unserved label="The consensus estimate" product="estimates" error={estimates.error} />
        )}
      </Block>
      <Block title="Rating changes" eid="financials.forecast.ratings" pending={ratings.pending}>
        {changes.length || ratings.pending ? (
          <Table columns={COLUMNS} rows={changes} rowKey={ratingKey} empty={<Reading what="the rating changes" />} label="Rating changes" />
        ) : (
          <Unserved label="The rating history" product="ratings" error={ratings.error} />
        )}
      </Block>
    </>
  );
}
