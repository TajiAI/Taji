// What a stored study or table could not measure and what Taji defaulted, as the kernel's text form says them.
import { textOf } from "@taji/kit/state/item";
import type { Assumed, Gap } from "@taji/kit/state/study";
import { day } from "./Paths";

/** A gap as the kernel's text form says it: the symbol and why, each provider tried, those that would serve it. */
function gapLine({ symbol, why, tried, would }: Gap): string {
  const parts = [symbol === null ? why : `${textOf(symbol)}: ${why}`];
  if (tried.length > 0) parts.push(`tried ${tried.map((one) => `${one.provider} (${one.why})`).join(", ")}`);
  if (would.length > 0) parts.push(`${would.join(", ")} would serve it`);
  return `${parts.join("; ")}.`;
}

/** A defaulted parameter's value: a word as given, bar counts listed, a UTC second its date. */
const assumedValue = ({ value }: Assumed) => (typeof value === "number" ? day(value) : Array.isArray(value) ? value.join(", ") : value);

/** A defaulted parameter's name: a span bound (`from_utc`, `to_utc`) as its word. */
const assumedName = ({ param }: Assumed) => param.replace(/_utc$/, "");

/** The gaps under "Not measured" and the assumed parameters in one line, each only where there is one; `eid` prefixes their test ids. */
export default function Caveats({ gaps, assumed, eid }: { gaps: Gap[]; assumed: Assumed[]; eid: string }) {
  return (
    <>
      {gaps.length > 0 && (
        <section data-eid={`${eid}.gaps`}>
          <h3 className="stock-label">Not measured</h3>
          <ul className="stock-list">
            {gaps.map((gap, i) => (
              <li key={i}>{gapLine(gap)}</li>
            ))}
          </ul>
        </section>
      )}
      {assumed.length > 0 && <p className="stock-note" data-eid={`${eid}.assumed`}>{`Assumed: ${assumed.map((one) => `${assumedName(one)} ${assumedValue(one)}`).join(", ")}.`}</p>}
    </>
  );
}
