// What moves the odds: each split's two sides at the whole's horizon, a bar of the side's hit share against a tick at
// the whole's, its count and the kernel's verdict as a pill.
import type { CSSProperties } from "react";
import type { SplitCard, StudyRow, Tally } from "@taji/kit/state/study";
import { between, counted, sign, usd } from "./Distribution";

/** The kernel's verdict on a tally in a word; under the floor it is only listed. */
export function pill(t: Tally): string {
  if (!t.test) return "listed";
  return { more_often: "more often", usual: "usual", less_often: "less often" }[t.test.verdict];
}

export function sameHorizon(a: StudyRow["horizon"], b: StudyRow["horizon"]): boolean {
  return a === "session" || b === "session" ? a === b : a.bars === b.bars;
}

const share = (t: Tally) => (t.n > 0 ? t.hits / t.n : 0);

export default function Odds({ splits, whole }: { splits: SplitCard[]; whole: StudyRow }) {
  const tick = whole.all.n > 0 ? share(whole.all) : null;
  const rows = splits.map((split) => split.rows.filter((row) => sameHorizon(row.horizon, whole.horizon)).map((row) => ({ row, side: split.sides[row.above ? 0 : 1] })));
  const listed = rows.some((sides) => sides.some(({ row }) => !row.all.test));
  return (
    <figure className="stock-fig odds" data-eid="stock.card.splits">
      {rows.map((sides, i) => (
        <div key={i} className="odds-split">
          {sides.map(({ row, side }) => (
            <div key={String(row.above)} className="odds-row" data-row={side}>
              <span className="odds-side" data-tip={side} data-tip-cut="">
                {side}
              </span>
              <span className={`odds-bar odds-${row.all.test?.verdict ?? "listed"}`} aria-hidden style={{ "--v": share(row.all) } as CSSProperties}>
                {tick !== null && <i className="odds-tick" style={{ "--at": tick } as CSSProperties} />}
              </span>
              <span className="odds-of">
                {`${row.all.hits} of ${row.all.n}${row.all.n > 0 ? ` · ${Math.round((100 * row.all.hits) / row.all.n)}%` : ""}`}
                {row.all.interval && <span className="odds-interval">{` (${between(row.all)})`}</span>}
              </span>
              <span className="odds-pill">{pill(row.all)}</span>
              <span className={`odds-ev ${row.edge?.usd ? sign(row.edge.usd) : ""}`}>{row.edge?.usd != null && usd(row.edge.usd)}</span>
              <span className="stock-counts odds-counts">{`${row.events} events · ${row.days} days · ${row.all.n} periods`}</span>
            </div>
          ))}
        </div>
      ))}
      <figcaption>{`Tick: all, ${counted(whole.all)}.${listed ? " Listed: too few cases to rate." : ""}`}</figcaption>
    </figure>
  );
}
