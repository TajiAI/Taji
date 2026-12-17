import { named } from "../link/forms";
import type { Delay } from "../state/quote";
import "../book/mark.css";

/** A chip's dot alone is an image named by its words; with its word shown, the word is its name. */
const dotOnly = (short: boolean | undefined, words: string) => (short ? ({ role: "img", "aria-label": words } as const) : {});

const minutes = (delay: Delay | undefined) => (delay?.delay_s ? Math.round(delay.delay_s / 60) : null);

/** A delayed quote's sentence, off the kernel's provider and delay: `Delayed data: Yahoo Finance is 10 min delayed`, or
 *  `Delayed data from Yahoo Finance` where it states no delay; `on`, the classes it is late on where not all, ends it
 *  ` on futures`. */
export function delayedWords(delay?: Delay, on?: string): string {
  const [who, min] = [delay?.provider ? named(delay.provider) : null, minutes(delay)];
  const where = on ? ` on ${on.toLowerCase()}` : "";
  if (min === null) return (who ? `Delayed data from ${who}` : "Delayed data") + where;
  return (who ? `Delayed data: ${who} is ${min} min delayed` : `Delayed data: ${min} min delayed`) + where;
}

/** Under a title that already says delayed, who runs how late: `Yahoo Finance runs 10 min late.` */
export function lateLine(delay?: Delay): string {
  const [who, min] = [delay?.provider ? named(delay.provider) : "Its source", minutes(delay)];
  return min === null ? `${who} runs late.` : `${who} runs ${min} min late.`;
}

/** The one mark of data the kernel says is delayed (a quote, its row, the chart's bars): the orange `D` the legend's
 *  status pill draws, its sentence as its tip and name, shown too by a tap (a finger has no hover); with `· Delayed 10m`
 *  beside it, `· Futures 10m` where `on` names the classes it is late on, or `short` the letter alone, which a keyboard
 *  reaches to show its tip. */
export default function DelayedChip({ eid, delay, short, on }: { eid: string; delay?: Delay; short?: boolean; on?: string }) {
  const words = delayedWords(delay, on);
  const min = minutes(delay);
  return (
    <span className="chip delayed" data-eid={eid} data-tip={words} data-tip-tap {...dotOnly(short, words)} {...(short ? { tabIndex: 0 } : {})}>
      <span className="mk-chip" data-chip="delay" aria-hidden="true">
        D
      </span>
      {short ? null : `· ${on ?? "Delayed"}${min === null ? "" : ` ${min}m`}`}
    </span>
  );
}

/** A quote that is not live: its stream refused (`Not live`) or its upstream lapsed (`Disconnected`), the kernel's
 *  words as its title; the word whole or, `short`, its dot alone. */
export function OffChip({ eid, lapsed, why, short }: { eid: string; lapsed: boolean; why: string; short?: boolean }) {
  const word = lapsed ? "Disconnected" : "Not live";
  return (
    <span className={lapsed ? "chip stale" : "chip notconn"} data-eid={eid} data-tip={why} {...dotOnly(short, `${word}: ${why}`)}>
      <span className="d" aria-hidden="true">●</span>
      {short ? null : word}
    </span>
  );
}
