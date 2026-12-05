// The Strategy finder's inputs: row 1 the prediction period and the expected price
// range, row 2 Strategy types, Volume, Spread width, Moneyness, Symmetric strikes and Bid-ask spread, each a dropdown
// opening its popover, each pick a word of `read/options/finder` (`finderPath`).
import { Calendar } from "lucide-react";
import { useState, type ReactNode } from "react";
import Switch from "@taji/kit/ui/Switch";
import { Check, Filter, Item, Manual, Title } from "./Filters";
import { numberOf, today } from "./model";

/** A `lo:hi` word's ends, either open. */
export type Band = [number | null, number | null];
export type Ask = {
  period: string | { from: string; to: string };
  range: [number, number];
  types: string[];
  volume: Band | null;
  width: Band | null;
  moneyness: string[];
  symmetric: boolean;
  spread: Band | null;
};
/** The defaults: Next month, +5% to +10%, every type; the route's own spread width (1:5) unsaid. */
export const ASK: Ask = { period: "next_month", range: [5, 10], types: [], volume: null, width: null, moneyness: [], symmetric: false, spread: null };

const PERIODS = [
  { id: "this_week", name: "This week" },
  { id: "this_month", name: "This month" },
  { id: "next_30_days", name: "Next 30 days" },
  { id: "next_45_days", name: "Next 45 days" },
  { id: "next_90_days", name: "Next 90 days" },
  { id: "next_month", name: "Next month" },
  { id: "next_quarter", name: "Next quarter" },
];
const RANGES: { band: [number, number]; sub: string }[] = [
  { band: [-20, -10], sub: "Bearish" },
  { band: [-10, -5], sub: "Slightly bearish" },
  { band: [-5, 5], sub: "Neutral" },
  { band: [5, 10], sub: "Slightly bullish" },
  { band: [10, 20], sub: "Bullish" },
];
const VOLUMES: { band: Band; name: string; sub: string }[] = [
  { band: [0, 100], name: "0 to 100", sub: "Very low" },
  { band: [100, 500], name: "100 to 500", sub: "Low" },
  { band: [500, 2000], name: "500 to 2 K", sub: "Medium" },
  { band: [2000, 10000], name: "2 K to 10 K", sub: "High" },
  { band: [10000, null], name: "Above 10 K", sub: "Very high" },
];
const WIDTHS: { band: Band; name: string; sub: string }[] = [
  { band: [1, 5], name: "1 to 5 strikes", sub: "Narrow" },
  { band: [5, 15], name: "5 to 15 strikes", sub: "Medium" },
  { band: [15, 25], name: "15 to 25 strikes", sub: "Wide" },
];
const SPREADS: { band: Band; name: string; sub: string }[] = [
  { band: [null, 1], name: "Below 1%", sub: "Tight" },
  { band: [1, 3], name: "1% to 3%", sub: "Medium" },
  { band: [3, null], name: "Above 3%", sub: "Wide" },
];
/** The finder's 24 types in the order, each the route's id. */
export const TYPES = [
  "Long Call", "Short Call", "Long Put", "Short Put", "Bull Call Spread", "Bear Call Spread", "Bull Put Spread", "Bear Put Spread",
  "Long Straddle", "Short Straddle", "Long Strangle", "Short Strangle", "Long Iron Butterfly", "Short Iron Butterfly",
  "Long Calls Butterfly", "Short Calls Butterfly", "Long Puts Butterfly", "Short Puts Butterfly", "Long Iron Condor",
  "Short Iron Condor", "Jade Lizard", "Reverse Jade Lizard", "Strip", "Strap",
].map((name) => ({ id: name.toLowerCase().replaceAll(" ", "_"), name }));
const MONEYNESS = [
  { id: "otm", name: "Out of the money" },
  { id: "atm", name: "At the money" },
  { id: "itm", name: "In the money" },
];
/** The `?` helps: Bid-ask spread's is its words, the rest say what the route does. */
const HELP = {
  period: "The expirations searched, from today in New York",
  range: "Where you expect the underlying at expiration, from its price now: Exp payoff averages each result across it",
  types: "None checked searches every type",
  volume: "Every leg's volume today",
  width: "Listed strikes between a result's legs",
  moneyness: "The centre strike against the price now; none checked keeps every one",
  symmetric: "Only results whose strike gaps read the same both ways",
  spread: "Average bid-ask spread across legs %",
};

const band = ([lo, hi]: Band) => `${lo ?? ""}:${hi ?? ""}`;
const signedPct = (n: number) => `${n > 0 ? "+" : n < 0 ? "−" : ""}${Math.abs(n)}%`;
const rangeName = ([lo, hi]: [number, number]) => `${signedPct(lo)} to ${signedPct(hi)}`;

/** `read/options/finder` for the underlying `item` (`equity:SPY`) under `ask`, in the route's words. */
export function finderPath(item: string, ask: Ask): string {
  const words: [string, string][] = [["symbols", encodeURIComponent(item)]];
  if (typeof ask.period === "string") words.push(["period", ask.period]);
  else {
    if (ask.period.from) words.push(["expiry_from", ask.period.from]);
    if (ask.period.to) words.push(["expiry_to", ask.period.to]);
  }
  words.push(["range", band(ask.range)]);
  if (ask.types.length > 0 && ask.types.length < TYPES.length) words.push(["types", ask.types.join(",")]);
  if (ask.volume) words.push(["volume", band(ask.volume)]);
  // The route's width is a whole `lo:hi` (it takes no open end): a half-typed one asks the default until both are set.
  if (ask.width && ask.width[0] !== null && ask.width[1] !== null) words.push(["width", band(ask.width)]);
  if (ask.moneyness.length > 0 && ask.moneyness.length < MONEYNESS.length) words.push(["moneyness", ask.moneyness.join(",")]);
  if (ask.symmetric) words.push(["symmetric", "1"]);
  if (ask.spread) words.push(["spread_pct", band(ask.spread)]);
  return `options/finder?${words.map(([key, value]) => `${key}=${value}`).join("&")}`;
}

/** A manual `lo:hi`: two number fields, `unit` beside each. */
function Fields({ value, unit, onChange }: { value: Band; unit: string; onChange: (band: Band) => void }) {
  return (
    <div className="ox-fields">
      {(["From", "To"] as const).map((name, i) => (
        <label key={name} className="ox-field ox-pct">
          <input aria-label={name} placeholder={name} type="number" value={value[i] ?? ""} onChange={(event) => onChange(i === 0 ? [numberOf(event.target.value), value[1]] : [value[0], numberOf(event.target.value)])} />
          {unit}
        </label>
      ))}
    </div>
  );
}

/** A popover of bands (`name`, `sub`) and a manual band. */
function BandFilter({ eid, label, help, bands, unit, value, onPick }: { eid: keyof typeof HELP; label: string; help: string; bands: { band: Band; name: string; sub: string }[]; unit: string; value: Band | null; onPick: (band: Band | null) => void }) {
  const [open, setOpen] = useState(false);
  const [manual, setManual] = useState(false);
  const same = (a: Band, b: Band | null) => b !== null && a[0] === b[0] && a[1] === b[1];
  const named = value === null ? null : (bands.find((one) => same(one.band, value))?.name ?? `${value[0] ?? "…"} to ${value[1] ?? "…"}${unit}`);
  return (
    <Filter eid={`finder.${eid}`} wide label={label} value={named} open={open} onOpen={(next) => (setOpen(next), next && setManual(value !== null && !bands.some((one) => same(one.band, value))))}>
      {manual ? (
        <>
          <Title help={help} onBack={() => setManual(false)}>
            {label}
          </Title>
          <Fields value={value ?? [null, null]} unit={unit} onChange={(next) => onPick(next[0] === null && next[1] === null ? null : next)} />
        </>
      ) : (
        <>
          <Title help={help}>{label}</Title>
          <hr className="ox-rule" />
          <div className="ox-items">
            {bands.map((one) => (
              <Item key={one.name} on={same(one.band, value)} sub={one.sub} onClick={() => (onPick(same(one.band, value) ? null : one.band), setOpen(false))}>
                {one.name}
              </Item>
            ))}
          </div>
          <Manual onClick={() => setManual(true)} />
        </>
      )}
    </Filter>
  );
}

/** A checkbox list with search and Select all; none checked means all. */
function CheckFilter({ eid, label, help, options, value, onPick }: { eid: keyof typeof HELP; label: string; help: string; options: { id: string; name: string }[]; value: string[]; onPick: (ids: string[]) => void }) {
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const listed = options.filter((one) => one.name.toLowerCase().includes(search.toLowerCase()));
  const all = value.length === options.length;
  return (
    <Filter eid={`finder.${eid}`} wide label={label} value={value.length === 0 || all ? null : String(value.length)} open={open} onOpen={setOpen}>
      <Title help={help}>{label}</Title>
      <input className="ox-field ox-search" aria-label="Search" placeholder="Search" value={search} onChange={(event) => setSearch(event.target.value)} />
      <div className="ox-list">
        {listed.map((one) => (
          <Check key={one.id} on={value.includes(one.id)} onChange={() => onPick(options.map((o) => o.id).filter((id) => (id === one.id ? !value.includes(id) : value.includes(id))))}>
            <span>{one.name}</span>
          </Check>
        ))}
      </div>
      <div className="ox-foot">
        <Check on={all} onChange={() => onPick(all ? [] : options.map((one) => one.id))}>
          <span>Select all</span>
        </Check>
      </div>
    </Filter>
  );
}

const plusDays = (day: string, n: number) => new Date(Date.parse(`${day}T12:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);

function PeriodFilter({ value, onPick }: { value: Ask["period"]; onPick: (period: Ask["period"]) => void }) {
  const [open, setOpen] = useState(false);
  const [manual, setManual] = useState(false);
  const named = typeof value === "string" ? PERIODS.find((one) => one.id === value)!.name : `${value.from || "…"} – ${value.to || "…"}`;
  const dates = typeof value === "string" ? { from: "", to: "" } : value;
  return (
    <Filter eid="finder.period" wide label={null} value={named} icon={<Calendar size={16} strokeWidth={1.75} />} open={open} onOpen={(next) => (setOpen(next), next && setManual(typeof value !== "string"))}>
      {manual ? (
        <>
          <Title help={HELP.period} onBack={() => setManual(false)}>
            Prediction period
          </Title>
          <div className="ox-fields">
            <input className="ox-field" type="date" aria-label="From" value={dates.from} onChange={(event) => onPick({ ...dates, from: event.target.value })} />
            <input className="ox-field" type="date" aria-label="To" value={dates.to} onChange={(event) => onPick({ ...dates, to: event.target.value })} />
          </div>
        </>
      ) : (
        <>
          <Title help={HELP.period}>Prediction period</Title>
          <hr className="ox-rule" />
          <div className="ox-items">
            {PERIODS.map((one) => (
              <Item key={one.id} on={value === one.id} onClick={() => (onPick(one.id), setOpen(false))}>
                {one.name}
              </Item>
            ))}
          </div>
          <Manual onClick={() => (setManual(true), typeof value === "string" && onPick({ from: today(), to: plusDays(today(), 30) }))} />
        </>
      )}
    </Filter>
  );
}

function RangeFilter({ value, onPick }: { value: [number, number]; onPick: (range: [number, number]) => void }) {
  const [open, setOpen] = useState(false);
  const [manual, setManual] = useState(false);
  const [held, setHeld] = useState<Band>(value);
  const listed = RANGES.some((one) => one.band[0] === value[0] && one.band[1] === value[1]);
  return (
    <Filter eid="finder.range" wide label="Expected price range" value={rangeName(value)} open={open} onOpen={(next) => (setOpen(next), next && (setManual(!listed), setHeld(value)))}>
      {manual ? (
        <>
          <Title help={HELP.range} onBack={() => setManual(false)}>
            Expected price range
          </Title>
          <Fields
            value={held}
            unit="%"
            onChange={(next) => {
              setHeld(next);
              if (next[0] !== null && next[1] !== null && next[0] <= next[1]) onPick([next[0], next[1]]);
            }}
          />
        </>
      ) : (
        <>
          <Title help={HELP.range}>Expected price range</Title>
          <hr className="ox-rule" />
          <div className="ox-items">
            {RANGES.map((one) => (
              <Item key={one.sub} on={one.band[0] === value[0] && one.band[1] === value[1]} sub={one.sub} onClick={() => (onPick(one.band), setOpen(false))}>
                {rangeName(one.band)}
              </Item>
            ))}
          </div>
          <Manual onClick={() => setManual(true)} />
        </>
      )}
    </Filter>
  );
}

function SymmetricFilter({ value, onPick }: { value: boolean; onPick: (on: boolean) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <Filter eid="finder.symmetric" wide label="Symmetric strikes" value={value ? "On" : null} open={open} onOpen={setOpen}>
      <Title help={HELP.symmetric}>Symmetric strikes</Title>
      <hr className="ox-rule" />
      <div className="fx-switch-row">
        <Switch eid="options.finder.symmetric.switch" label="On" caption on={value} onValueChange={onPick} />
      </div>
    </Filter>
  );
}

/** Both rows: `head` the underlying's button, then every input. */
export default function FinderInputs({ head, ask, onAsk }: { head: ReactNode; ask: Ask; onAsk: (ask: Ask) => void }) {
  const set = (patch: Partial<Ask>) => onAsk({ ...ask, ...patch });
  return (
    <div className="ox-filters fx-filters">
      {head}
      <PeriodFilter value={ask.period} onPick={(period) => set({ period })} />
      <RangeFilter value={ask.range} onPick={(range) => set({ range })} />
      <i className="fx-break" />
      <i className="fx-bar" />
      <CheckFilter eid="types" label="Strategy types" help={HELP.types} options={TYPES} value={ask.types} onPick={(types) => set({ types })} />
      <BandFilter eid="volume" label="Volume" help={HELP.volume} bands={VOLUMES} unit="" value={ask.volume} onPick={(volume) => set({ volume })} />
      <BandFilter eid="width" label="Spread width" help={HELP.width} bands={WIDTHS} unit="" value={ask.width} onPick={(width) => set({ width })} />
      <CheckFilter eid="moneyness" label="Moneyness" help={HELP.moneyness} options={MONEYNESS} value={ask.moneyness} onPick={(moneyness) => set({ moneyness })} />
      <SymmetricFilter value={ask.symmetric} onPick={(symmetric) => set({ symmetric })} />
      <BandFilter eid="spread" label="Bid-ask spread" help={HELP.spread} bands={SPREADS} unit="%" value={ask.spread} onPick={(spread) => set({ spread })} />
    </div>
  );
}
