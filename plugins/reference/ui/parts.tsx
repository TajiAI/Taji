// What several of the Financials' tabs draw with: the titled card, the Annual | Quarterly pick and the statement table.
import { ChevronDown, ChevronRight, FileText } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { addDays, stampIn } from "@taji/kit/calendar/rows";
import { figure, hue, type Unit } from "@taji/kit/financials/Chart";
import { signedPct, type Line, type Restated, type Table, type Vintage } from "@taji/kit/financials/rows";
import { named } from "@taji/kit/link/forms";
import Card from "@taji/kit/ui/Card";
import Float from "@taji/kit/ui/Float";
import { Refused, TAJI, useOverlay } from "@taji/plugin";
import "./financials.css";

export type Period = "annual" | "quarterly";

/** Whether a read broke, not that no provider serves it. */
export const broke = (error: Error | null) => error !== null && !(error instanceof Refused && (error.body as { error?: unknown } | null)?.error === "not_served");

/** New York's day, and the one five years before it. */
export function fiveYears(): { today: string; from: string } {
  const today = stampIn(Date.now(), "America/New_York").slice(0, 10);
  return { today, from: addDays(today, -1826) };
}

const MONTH = new Intl.DateTimeFormat("en-US", { month: "short", timeZone: "UTC" });

/** `Aug '26` off a `YYYY-MM-DD`. */
export const monthOf = (date: string) => `${MONTH.format(Date.parse(`${date}T00:00:00Z`))} '${date.slice(2, 4)}`;

/** A table's one line under its heads while its rows are read. */
export const Reading = ({ what }: { what: string }) => (
  <p className="pending-line" role="status">
    Reading {what}
  </p>
);

/** The Annual | Quarterly segment. */
export function PeriodPick({ period, onPeriod, eid }: { period: Period; onPeriod: (period: Period) => void; eid: string }) {
  return (
    <span className="fn-seg" role="radiogroup" aria-label="Period" data-eid={eid}>
      {(["annual", "quarterly"] as const).map((one) => (
        <button key={one} type="button" role="radio" aria-checked={period === one} onClick={() => onPeriod(one)}>
          {one === "annual" ? "Annual" : "Quarterly"}
        </button>
      ))}
    </span>
  );
}

/** A figure, naming its provider, or Taji where the kernel worked it out, on hover (the window's tooltip, `packages/kit/shell/Tip.tsx`). */
function Cell({ v, line, provider }: { v: number | null; line: Line; provider: string | null }) {
  const tip = v !== null && provider ? (provider === TAJI ? "Worked out by Taji" : `From ${named(provider)}`) : undefined;
  return (
    <span data-tip={tip} data-tip-side={tip && "top"} data-eid={tip && "financials.cell"}>
      {figure(v, line.unit)}
    </span>
  );
}

/** A filing's acceptance as its New York day. */
const FILED = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "America/New_York" });

const said = (word: string, one: Vintage, unit: Unit | undefined) => (
  <span>
    {word} <b>{figure(one.value, unit)}</b>, filed {FILED.format(one.known * 1000)}
    {one.accession && <span className="fn-acc">Accession {one.accession}</span>}
  </span>
);

/** A restated cell's note: the line as first reported and as restated, each with its filing. Above the cell where the
 *  table has room, else beside it, so it never covers the row below. */
function Note({ restated, unit }: { restated: Restated; unit: Unit | undefined }) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState<"above" | "beside">();
  useLayoutEffect(() => {
    const note = ref.current!;
    const top = note.closest(".fn-td")!.getBoundingClientRect().top - note.closest(".fn-table")!.getBoundingClientRect().top;
    setAt(top >= note.offsetHeight + 8 ? "above" : "beside");
  }, []);
  return (
    <Float ref={ref} className="fn-note" role="tooltip" data-at={at} data-eid="financials.restated">
      {said("First reported", restated.first, unit)}
      {said("Restated", restated.latest, unit)}
    </Float>
  );
}

/** The statement table: Metrics and its currency, a column per period (and the last column), highlighted rows
 *  for the charted lines with their YoY growth under them, chevron rows that open their parts; a restated cell's dot
 *  opens its note, and `onFiling` a document icon on each period head naming its filing. */
export function FinTable({ table, eid, label, tinted = true, onFiling, pending }: { table: Table; eid: string; label: string; tinted?: boolean; onFiling?: (i: number) => void; pending?: boolean }) {
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [note, setNote] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  // An open note closes on Esc and on a press outside it (its dot toggles it).
  useOverlay(() => setNote(null), note !== null);
  useEffect(() => {
    if (note === null) return;
    const away = (event: PointerEvent) => {
      if (!(event.target as Element).closest(".fn-note, .fn-restated")) setNote(null);
    };
    document.addEventListener("pointerdown", away, { capture: true });
    return () => document.removeEventListener("pointerdown", away, { capture: true });
  }, [note]);
  // A table opens on its latest periods, or on the one it names, the earlier ones scrolled off to the left.
  const opened = useRef<Table | null>(null);
  useLayoutEffect(() => {
    if (opened.current === table || !box.current) return;
    opened.current = table;
    const [label, ...cols] = box.current.querySelectorAll(".fn-thead > span");
    const first = table.opens === undefined ? undefined : cols[table.opens];
    box.current.scrollLeft = first && label ? box.current.scrollLeft + first.getBoundingClientRect().left - label.getBoundingClientRect().right : box.current.scrollWidth;
  });
  const cols = table.periods.length + (table.last ? 1 : 0);
  const row = (line: Line, depth: number): ReactNode => {
    if (line.group)
      return (
        <div key={line.name} className="fn-tr fn-group" role="row">
          <span className="fn-th" role="rowheader">
            {line.name}
          </span>
          {Array.from({ length: cols }, (_, i) => (
            <span key={i} role="cell" />
          ))}
        </div>
      );
    const lit = tinted && line.color !== undefined;
    const yoy = line.growth ?? null;
    const opened = open.has(line.name);
    return (
      <Fragment key={line.name}>
        <div className="fn-tr" role="row" data-lit={lit || undefined} data-grow={yoy ? true : undefined} style={lit ? { ["--bar" as string]: hue(line.color!) } : undefined}>
          <span className="fn-th" role="rowheader" style={{ paddingLeft: 16 + depth * 16 }}>
            {line.children ? (
              <button
                type="button"
                className="fn-open"
                aria-expanded={opened}
                onClick={() => setOpen((was) => new Set(was.has(line.name) ? [...was].filter((one) => one !== line.name) : [...was, line.name]))}
              >
                {opened ? <ChevronDown size={14} strokeWidth={1.75} /> : <ChevronRight size={14} strokeWidth={1.75} />}
                <span className="fn-name">{line.name}</span>
              </button>
            ) : (
              <span className="fn-name">{line.name}</span>
            )}
            {yoy && <em>YoY growth</em>}
          </span>
          {Array.from({ length: cols }, (_, i) => {
            const was = line.restated?.[i];
            const key = `${line.name}|${table.periods[i] ?? table.last}`;
            return (
              <span key={i} className="fn-td" role="cell">
                <span className="fn-cell">
                  {was && (
                    <button type="button" className="fn-restated" aria-label={`Restated: ${line.name} ${table.periods[i] ?? table.last}`} aria-expanded={note === key} onClick={() => setNote(note === key ? null : key)} />
                  )}
                  <Cell v={line.values[i] ?? null} line={line} provider={line.providers?.[i] ?? null} />
                </span>
                {yoy && i < table.periods.length && <em className={yoy[i] === null ? undefined : yoy[i]! >= 0 ? "fn-up" : "fn-down"}>{signedPct(yoy[i] ?? null)}</em>}
                {was && note === key && <Note restated={was} unit={line.unit} />}
              </span>
            );
          })}
        </div>
        {opened && line.children?.map((child) => row(child, depth + 1))}
      </Fragment>
    );
  };
  return (
    <div ref={box} className="fn-table" role="table" tabIndex={0} aria-label={label} data-eid={eid} data-pending={pending || undefined} style={{ ["--cols" as string]: cols }}>
      <div className="fn-tr fn-thead" role="row">
        <span className="fn-th" role="columnheader">
          <span>Metrics</span>
          <span>{pending || table.currency === null ? null : `Currency: ${table.currency ?? "USD"}`}</span>
        </span>
        {table.periods.map((period, i) => (
          <span key={table.dates?.[i] ?? period} className="fn-td" role="columnheader">
            <span>
              {onFiling && table.accessions?.[i] && (
                <button type="button" className="fn-doc" aria-label={`${period} filing`} data-eid="financials.filing" onClick={() => onFiling(i)}>
                  <FileText size={14} strokeWidth={1.75} />
                </button>
              )}
              {period}
            </span>
            {table.ends && <em>{table.ends[i]}</em>}
          </span>
        ))}
        {table.last && (
          <span className="fn-td" role="columnheader">
            {table.last}
          </span>
        )}
      </div>
      {table.lines.map((line) => row(line, 0))}
      {pending && (
        <div role="row">
          <div role="cell">
            <Reading what={`the ${label.toLowerCase()}`} />
          </div>
        </div>
      )}
    </div>
  );
}

/** A tab's titled card, its period pick at the head's right where it has one. */
export function Block({ title, period, onPeriod, eid, pending, children }: { title: string; period?: Period; onPeriod?: (period: Period) => void; eid: string; pending?: boolean; children: ReactNode }) {
  return (
    <Card className="fn-block" data-eid={eid} data-pending={pending || undefined}>
      <div className="fn-block-head">
        <h3>{title}</h3>
        {period && onPeriod && <PeriodPick period={period} onPeriod={onPeriod} eid={`${eid}.period`} />}
      </div>
      {children}
    </Card>
  );
}
