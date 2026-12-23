// The one page shell every SEC page shares, filling its pane, and the store saying which page shows.
import type { ReactNode } from "react";
import "../financials.css";
import "../news/news.css";
import { Unserved, type RowsBody } from "@taji/plugin";
import { openPane } from "@taji/plugin/window";
import PageHead from "@taji/kit/ui/PageHead";
import "./filings.css";
import { providersOf, rowsOf } from "@taji/kit/filings/rows";
import type { Shown } from "@taji/kit/filings/rows";
import Foot from "../Foot";
import { itemOf } from "@taji/kit/state/item";
import { subjectStore } from "../subject";

export const filingsSubject = subjectStore<Shown>(() => openPane("filings"));

/** An SEC page; non-null opens/focuses the filings pane. */
export function showFilings(next: Shown | null): void {
  filingsSubject.show(next);
}

/** The head (the symbol's logo, a name, the page's word, its acts) over the page's body, its foot naming who served `of`. */
export function Page({ eid, label, symbol, name, word, acts, of, after, children }: { eid: string; label: string; symbol?: string; name: ReactNode; word: ReactNode; acts?: ReactNode; of?: { product: string; data: RowsBody | undefined }; after?: ReactNode; children: ReactNode }) {
  return (
    <div className="nw-page fl-page gpage" data-eid={eid} role="region" aria-label={label}>
      <PageHead symbol={symbol} name={name} word={word} acts={acts} />
      <div className="fl-body">{children}</div>
      {of && <Foot eid={`${eid}.source`} product={of.product} item={symbol ? itemOf("equity", symbol) : undefined} by={providersOf(of.data)} />}
      {after}
    </div>
  );
}

/** A one-of-N row of the pills, each a query word. */
export function Pills<T extends string>({ picks, value, onPick, label }: { picks: readonly (readonly [T, string])[]; value: T; onPick: (one: T) => void; label: string }) {
  return (
    <div className="fn-pills" role="radiogroup" aria-label={label}>
      {picks.map(([id, name]) => (
        <button key={id} type="button" role="radio" className="fn-pill" aria-checked={value === id} onClick={() => onPick(id)}>
          {name}
        </button>
      ))}
    </div>
  );
}

/** The form as a chip: `10-Q`. */
export const Form = ({ form }: { form: string }) => <span className="fl-chip">{form}</span>;

export type Answer = { data: RowsBody | undefined; pending: boolean; error: Error | null };

/** A read's rows; `head` (its table's head, no rows) while it is read; `none` where it answered none, else (refused) its
 *  empty state naming `label`. */
export function Rows<T>({ answer, label, product, none, head, children }: { answer: Answer; label: string; product: string; none: string; head?: ReactNode; children: (rows: T[]) => ReactNode }) {
  const rows = rowsOf<T>(answer.data);
  if (answer.pending) return head ?? null;
  if (answer.data && !rows.length) return <p className="fl-purpose" data-eid="filings.none">{none}</p>;
  if (!rows.length) return <Unserved label={label} product={product} error={answer.error} eid="filings.unserved" />;
  return <>{children(rows)}</>;
}

/** A head figure: its caption over its value. */
export const Figure = ({ label, children, tone }: { label: string; children: ReactNode; tone?: "up" | "down" }) => (
  <div className="fl-fig">
    <span>{label}</span>
    <b data-tone={tone}>{children}</b>
  </div>
);
