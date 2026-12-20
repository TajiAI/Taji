// The legend's status, the pill: the market's session (a sun while
// open, a sunrise in pre-market, a moon in post-market, overnight or closed) off its hours (sessions.ts),
// then a chip for a feed that is not real-time (`D` delayed, `!` stale or
// down) or bars with a gap (`!`), Taji's simulated bars in the same chip shape; in words, a delayed feed's delay and, in session, a feed that streams nothing. A click opens its card:
// each chip's title and words, the feed and when it last ticked.
import { Popover } from "@base-ui/react/popover";
import { Sun } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { sentence } from "@taji/kit/book/rows";
import { Moon, Sunrise } from "@taji/kit/ui/glyphs";
import { hoursOf, marketAt, nowPath, tradingHours, type CalendarNode, type DayLine, type Market, type MarketEvent } from "./sessions";
import type { Cls } from "@taji/kit/chart/instrument";
import { useNode, type DownProvider, type Segment } from "@taji/plugin";
import Act from "@taji/kit/ui/Act";
import { feedLines } from "@taji/kit/chart/feed";
import Float from "@taji/kit/ui/Float";
import { named } from "@taji/kit/link/forms";
import { lateLine } from "@taji/kit/ui/DelayedChip";
import type { Delay } from "@taji/kit/state/quote";

export type Chip = Market | "delay" | "problem" | "down" | "sim";
export type Section = { chip: Chip | null; title: string; lines: string[]; bold?: string; day?: DayLine; act?: { label: string; run: () => void } };

/** The card's words per market state: the session's name, then what trades in it. */
const MARKET: Record<Market, [title: string, line: string]> = {
  open: ["Market open", "Regular trading hours."],
  pre: ["Pre-market", "Extended hours before the open."],
  post: ["Post-market", "Extended hours after the close."],
  overnight: ["Overnight", "Extended hours overnight."],
  closed: ["Market closed", "No trading until the next session."],
};
/** A down provider's title by who acts: a state is never "feed broken". */
const DOWN: Record<DownProvider["state"], string> = { starting: "Starting", sign_in: "Needs sign-in", retrying: "Reconnecting", stopped: "Stopped" };
const NEXT: Record<MarketEvent, (left: string) => string> = {
  post: (left) => `Post-market in ${left}.`,
  close: (left) => `Closes in ${left}.`,
  open: (left) => `Opens in ${left}.`,
  pre: (left) => `Pre-market in ${left}.`,
};
/** Overnight's end and pre-market's: pre-market starts, regular hours start. */
const PRE_STARTS = (left: string) => `Pre-market in ${left}.`;
const OPENS_FULLY = (left: string) => `Regular hours in ${left}.`;

const count = (n: number, unit: string) => `${n} ${unit}${n === 1 ? "" : "s"}`;
/** The remaining time: `4 hours and 17 minutes`, `2 days and 3 hours`, `9 minutes`. */
export function remaining(seconds: number): string {
  const minutes = Math.max(1, Math.ceil(seconds / 60));
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60)];
  if (days > 0) return hours > 0 ? `${count(days, "day")} and ${count(hours, "hour")}` : count(days, "day");
  if (hours > 0) return minutes % 60 > 0 ? `${count(hours, "hour")} and ${count(minutes % 60, "minute")}` : count(hours, "hour");
  return count(minutes, "minute");
}

const GAPS_SHOWN = 3;
/** Who supplied the history (`A until T, then B`, off a second provider) and the spans no source vouches for, in the kernel's order. */
function spanLines({ segments, gaps, at }: { segments: Segment[]; gaps: [number, number][]; at: (t: number) => string }): string[] {
  const [first, ...rest] = segments;
  const lines: string[] = [];
  if (first && rest.length > 0) lines.push(`History: ${named(first.provider)}${rest.map((one) => ` until ${at(one.from_utc)}, then ${named(one.provider)}`).join("")}.`);
  for (const [from, to] of gaps.slice(0, GAPS_SHOWN)) lines.push(`No source has bars from ${at(from)} to ${at(to)}.`);
  if (gaps.length > GAPS_SHOWN) lines.push(`${count(gaps.length - GAPS_SHOWN, "more gap")}.`);
  return lines;
}

/**
 * The card's sections, the market's first: `market` off the calendar (null for
 * a class with no hours), the feed's liveness word, `late` a delayed feed's lag in words (`15 minutes`),
 * `why` the plan behind it, `feed` its provider's name and `tick` when it last
 * ticked, in words; `day` the market's timeline, `venue` the overnight venue
 * the quotes name (the `via BOATS`), null when they name none; `down` each provider the kernel says is down, after the data.
 */
export function statusOf(o: {
  market: ReturnType<typeof marketAt> | null;
  day: DayLine | null;
  venue: string | null;
  now: number;
  liveness: string | null;
  simulated: boolean;
  late: string | null;
  why: string | null;
  feed: string | null;
  symbol: string;
  tick: string | null;
  /** The feed's refusal or lapse, the kernel's words, and its `ReadError` tag. */
  error?: string | null;
  /** Who serves the symbol's quote delayed and how late, where the bars are not delayed themselves. */
  quoteDelay?: Delay | null;
  code?: string | null;
  /** The bars' `segments` (who supplied each stretch) and `gaps` (spans no source vouches for), `at` stamping a time;
   *  given only where the rate-limit card, which draws them, renders nothing (Legend.tsx). */
  spans?: { segments: Segment[]; gaps: [number, number][]; at: (t: number) => string };
  /** The bars' `gaps`, given always: while any lasts the pill shows a problem chip. */
  gaps?: [number, number][];
  /** Each down provider: its name, the kernel's reason, who acts (`state`), and its Reopen, null where it has none. */
  down?: { name: string; reason: string; state: DownProvider["state"]; reopen: (() => void) | null }[];
}): Section[] {
  // Simulated bars are not a market: no session to state.
  if (o.simulated) return [{ chip: "sim", title: "Simulated by Taji", lines: ["Simulated bars Taji generated, not a market. Nothing here can be sent."] }];
  const sections: Section[] = [];
  const down = (o.down ?? []).map(({ name, reason, state, reopen }): Section => {
    const label = state === "retrying" ? "Retry now" : state === "starting" ? null : "Reopen";
    return { chip: "down", title: `${name}: ${DOWN[state]}`, lines: [`${reason}.`], act: reopen && label ? { label, run: reopen } : undefined };
  });
  if (o.market) {
    const { market, event, at } = o.market;
    const [title, line] = MARKET[market];
    const via = market === "overnight" && o.venue;
    const next = market === "overnight" ? PRE_STARTS : market === "pre" ? OPENS_FULLY : event && NEXT[event];
    sections.push({
      chip: market,
      title: via ? `${title} via ${via}` : title,
      lines: via ? [line, `Quotes in this session come from ${via}.`] : [line],
      bold: next && at !== null ? next(remaining(at - o.now)) : undefined,
      day: o.day ?? undefined,
    });
  }
  if (o.quoteDelay)
    sections.push({ chip: "delay", title: "Quote is delayed", lines: [lateLine(o.quoteDelay), `To get real-time data for ${o.symbol}, link a real-time source in Connections.`] });
  if (o.gaps?.length) sections.push({ chip: "problem", title: "Bars missing", lines: [`This chart has ${count(o.gaps.length, "gap")} no source has filled yet.`] });
  if (!o.liveness && !o.error) return [...sections, ...down];
  const from = o.feed ?? "the feed";
  // A feed that is not live names its provider and why, in the kernel's words.
  const why = o.error ? feedLines(o.error, o.code, o.symbol) : [`Bars from ${from}.`];
  const data: Section =
    o.liveness === "live"
      ? { chip: null, title: o.feed ?? "Live", lines: [`Real-time data for ${o.symbol} is provided by ${from}.`] }
      : o.liveness === "delayed"
        ? {
            chip: "delay",
            title: "Data is delayed",
            lines: [
              `${o.symbol} data is delayed${o.late ? ` by ${o.late}` : ""}${o.why ? ` because of ${o.feed ? `${o.feed}'s ` : ""}${o.why}` : ""}.`,
              `To get real-time data for ${o.symbol}, link a real-time source in Connections.`,
            ],
          }
        : o.liveness === "historical"
          ? { chip: null, title: "Historical", lines: [`Bars from ${from}; no live feed.`] }
          : { chip: o.liveness === "stale" ? "problem" : "down", title: o.liveness ? sentence(o.liveness) : "No data", lines: why };
  if (o.spans) data.lines.push(...spanLines(o.spans));
  if (o.tick) data.lines.push(`Last update at ${o.tick}`);
  return [...sections, data, ...down];
}

/** A chip: the market's sun, sunrise or moon, else its letter. */
function Mark({ chip }: { chip: Chip }) {
  return (
    <span className="st-chip" data-chip={chip}>
      {chip === "open" ? (
        <Sun size={14} strokeWidth={1.75} />
      ) : chip === "pre" ? (
        <Sunrise size={18} />
      ) : chip === "post" || chip === "overnight" || chip === "closed" ? (
        <Moon size={18} />
      ) : (
        { delay: "D", problem: "!", down: "!", sim: "S" }[chip]
      )}
    </span>
  );
}

const pct = (f: number) => `${f * 100}%`;

/** The session timeline under the market's words: the day's spans with now's line (or `week`'s days, the
 *  others dimmed, Symbol info's All sessions), the edges of now's span under it, the zone. */
export function Timeline({ day, week }: { day: DayLine; week?: DayLine[] }) {
  const [first, last] = [day.marks[0], day.marks.at(-1)];
  const width = first && last ? last.at - first.at : 0;
  return (
    <div className="st-day" data-eid="pane.legend.card.day">
      {(week ?? [day]).map((one) => (
        <div className="st-row" key={one.day} data-dim={one.day !== day.day || undefined}>
          <span className="wd">{one.day}</span>
          <div className="spans">
            {one.spans.map((span) => (
              <i
                key={span.from}
                data-kind={span.kind}
                data-start={span.start || undefined}
                data-end={span.end || undefined}
                data-small={span.to - span.from < 0.03 || undefined}
                style={{ left: pct(span.from), width: span.to - span.from < 0.03 ? `calc(${pct(span.to - span.from)} + 2px)` : pct(span.to - span.from) }}
              />
            ))}
            <b className="now" style={{ left: pct(one.now) }} />
          </div>
        </div>
      ))}
      {first && (
        <div className="st-row">
          <span className="wd" />
          <div className="marks">
            {/* Edges more than 12% apart sit centred on their ends; closer, they sit together around the span. */}
            <div data-ends={width > 0.12 || undefined} style={{ left: pct(first.at), width: pct(width) }}>
              {day.marks.map((mark) => (
                <span key={mark.at}>{mark.title}</span>
              ))}
            </div>
          </div>
        </div>
      )}
      <div className="tz">Exchange timezone: {day.zone}</div>
    </div>
  );
}

export function StatusCard({ sections }: { sections: Section[] }) {
  return (
    <>
      {sections.map((one) => (
        <div className="st-sec" key={one.title} data-chip={one.chip ?? undefined}>
          <span className="st-icon">{one.chip && <Mark chip={one.chip} />}</span>
          <div className="st-desc">
            <span className="st-title">{one.title}</span>
            <p className="st-text">
              {one.lines.map((line) => (
                <span key={line}>{line} </span>
              ))}
              {one.bold && <b>{one.bold}</b>}
            </p>
            {one.day && <Timeline day={one.day} />}
            {one.act && (
              <Act className="lg-fault-act" eid="pane.legend.reopen" onClick={one.act.run}>
                {one.act.label}
              </Act>
            )}
          </div>
        </div>
      ))}
    </>
  );
}

/** The market at the minute, off `nowPath`'s calendar read as `tradingHours` or the class's own `hoursOf` (`calendar`); null for a class with no hours. */
export function useMarket(cls: Cls, symbol = ""): { market: ReturnType<typeof marketAt> | null; now: number; calendar: CalendarNode | undefined } {
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    const timer = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 60_000);
    return () => clearInterval(timer);
  }, []);
  // A day's read: the path moves with the New York date, not the minute.
  const read = useNode<CalendarNode>(nowPath(now, cls, symbol)).data;
  const own = useMemo(() => hoursOf(now, cls), [now, cls]);
  const held = useMemo(() => read && tradingHours(read, cls), [read, cls]);
  const calendar = own ?? held;
  return { market: calendar ? marketAt(now, cls, calendar) : null, now, calendar };
}

/** The pill and its card; the liveness word stays for a reader, and is drawn when `shown`. */
export default function Status({ sections, words, shown = false }: { sections: Section[]; words: string; shown?: boolean }) {
  // A stale feed and a gap share the problem chip: drawn once.
  const chips = [...new Set(sections.flatMap((one) => (one.chip ? [one.chip] : [])))];
  const titles = sections.map((one) => one.title).join(" · ");
  if (chips.length === 0) return null;
  // Drawn words lead the name, so a voice user says what they see (WCAG 2.5.3).
  const name = shown ? `${words} · ${titles}` : titles;
  return (
    <span className="lg-status" data-eid="pane.legend.liveness">
      <Popover.Root>
        <Popover.Trigger className="pill" data-eid="pane.legend.status" aria-label={name} data-tip={titles} data-tip-side="bottom">
          <span className="st-chips">
            {chips.map((chip) => (
              <Mark key={chip} chip={chip} />
            ))}
          </span>
          <span className="words" data-shown={shown || undefined}>{words}</span>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={7} alignOffset={-15}>
            <Popover.Popup className="st-card" render={(props) => <Float {...props} />} data-eid="pane.legend.card">
              <StatusCard sections={sections} />
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </span>
  );
}
