// The calendar's today view (`CalendarProps` `view: "today"`): a countdown to the New York day's next US release, the
// day's released headline rows and the named symbols' earnings newest first, and the regime a served column's sign states.
import { useMemo } from "react";
import { SourceMark, Unserved, unservedWords, useDisplayTz, useProduct, useRows, type Product } from "@taji/plugin";
import { useNow } from "@taji/kit/state/time";
import { addDays, earningsOf, economicOf, economicText, nextRelease, stampIn, type Economic } from "@taji/kit/calendar/rows";
import { servedBy } from "./served";
import "./calendar.css";

export type CalendarProps = {
  view?: "week" | "today";
  symbols?: string[];
  title?: string;
  regime?: { product: string; words?: Record<string, string>; column: string };
};

const NEW_YORK = "America/New_York";
type Entry = { key: string; at: number; time: string; kind: "Economic" | "Earnings"; text: string; pill: "beat" | "miss" | null };

const clock = (seconds: number) => [Math.floor(seconds / 3600), Math.floor((seconds % 3600) / 60), seconds % 60].map((n) => String(n).padStart(2, "0")).join(":");
const usd = (n: number) => `${n < 0 ? "-" : ""}$${Math.abs(n).toFixed(2)}`;

function Regime({ regime }: { regime: NonNullable<CalendarProps["regime"]> }) {
  const read = useProduct<{ rows?: Record<string, unknown>[] }>(regime.product as Product, new URLSearchParams(regime.words).toString());
  const latest = read.data?.rows?.reduce<Record<string, unknown> | null>((a, r) => (a === null || Number(r.ts_utc) >= Number(a.ts_utc) ? r : a), null);
  const value = latest?.[regime.column];
  if (value === undefined || value === null || !Number.isFinite(Number(value))) return null;
  const positive = Number(value) >= 0;
  return (
    <div className="cal-box" data-eid="calendar.regime">
      <span className="cal-label">Regime</span>
      <b className={positive ? "up" : "down"}>{positive ? "Positive gamma" : "Negative gamma"}</b>
      <span>{positive ? "Dealers sell rallies, buy dips" : "Dealers chase moves"}</span>
    </div>
  );
}

export default function Today({ symbols = [], title, regime }: CalendarProps) {
  const zone = useDisplayTz();
  const now = useNow(1000);
  const york = stampIn(now, NEW_YORK).slice(0, 10);
  const mine = stampIn(now, zone).slice(0, 10);
  const economicRead = useRows("economic", `from=${addDays(york, -1)}&to=${addDays(york, 1)}&countries=US`);
  const earningsRead = useRows("earnings", `class=equity&from=${addDays(york, -1)}&to=${addDays(york, 1)}`);
  const hm = (utc: number) => stampIn(utc * 1000, zone).slice(11);

  const { today, entries } = useMemo(() => {
    const economic = (economicOf(economicRead.data) ?? []).filter((row) => row.date === york);
    const out: Entry[] = economic
      .filter((row) => row.headline && row.actual !== null && row.timeUtc !== null)
      .map((row) => {
        const figure = (n: number | null) => economicText(n, row.unit, row.decimals);
        const est = figure(row.estimate);
        return { key: `e${row.date}${row.event}`, at: row.timeUtc!, time: "", kind: "Economic", text: `${row.title} ${figure(row.actual)}${est === null ? "" : ` vs ${est} est`}`, pill: row.verdict === "beat" || row.verdict === "miss" ? row.verdict : null };
      });
    const wanted = new Set(symbols);
    for (const row of earningsOf(earningsRead.data) ?? []) {
      if (!(wanted.has(row.symbol) || wanted.has(row.item)) || row.epsActual === null || row.knowableUtc === null) continue;
      const est = row.epsEstimate === null ? "" : ` vs ${usd(row.epsEstimate)} est`;
      const pill = row.epsSurprise === null || row.epsSurprise === 0 ? null : row.epsSurprise > 0 ? "beat" : "miss";
      out.push({ key: `s${row.date}${row.symbol}`, at: row.knowableUtc, time: "", kind: "Earnings", text: `${row.symbol} EPS ${usd(row.epsActual)}${est}`, pill });
    }
    return { today: economic, entries: out.sort((a, b) => b.at - a.at) };
  }, [economicRead.data, earningsRead.data, symbols, york]);

  const timed = today.filter((row): row is Economic & { timeUtc: number } => row.timeUtc !== null);
  const next = nextRelease(timed, now);
  const event = Number.isFinite(next) ? timed.find((row) => row.timeUtc === next) : undefined;
  const left = event ? clock(Math.max(0, Math.ceil((next * 1000 - now) / 1000))) : null;
  const zoneName = new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: "short" }).formatToParts(now).find((p) => p.type === "timeZoneName")?.value ?? zone;
  const reads = [
    { key: "economic", label: "The economic calendar", error: economicRead.error },
    { key: "earnings", label: "The earnings calendar", error: earningsRead.error },
  ];
  const refused = reads.filter((read) => read.error);

  return (
    <section className="calendar cal-today" data-eid="calendar.tape" aria-label={title ?? "Today"}>
      {event && left !== null && (
        <div className="cal-box">
          <span className="cal-label">{`${event.title} · ${hm(next)} ${zoneName}`}</span>
          <span className="cal-clock" role="timer" aria-label={`${left} to ${event.title}`}>
            {left}
          </span>
        </div>
      )}
      {refused.length === reads.length && !entries.length ? (
        <Unserved label="Today's calendar" error={refused[0]!.error} eid="calendar.unserved.today" />
      ) : (
        <>
          {refused.map((read) => (
            <span key={read.key} className="cal-label" data-eid={`calendar.tape.refused.${read.key}`}>
              {unservedWords(read.label, read.error, null, undefined).head}
            </span>
          ))}
          <ol className="cal-tape" aria-label="Today's tape">
            {entries.map((one) => (
              <li key={one.key}>
                <time>{stampIn(one.at * 1000, zone).slice(0, 10) < mine ? "Yest" : hm(one.at)}</time>
                <span className="cal-source">{one.kind}</span>
                <span className="cal-headline">{one.text}</span>
                {one.pill && <span className={`cal-pill ${one.pill === "beat" ? "up" : "down"}`}>{one.pill}</span>}
              </li>
            ))}
          </ol>
        </>
      )}
      {regime && <Regime regime={regime} />}
      <SourceMark eid="calendar.tape.source" product="economic" by={[economicRead, earningsRead].flatMap((read) => (read.error ? [] : servedBy(read.data)))} />
    </section>
  );
}
