// The price axis's currency label, the `USD ▾` at the axis's top, shown
// while the pointer is on the price axis. Its menu lists the Currencies; converting needs
// an FX source the data hub doesn't serve, so every other currency is disabled.
import { Popover } from "@base-ui/react/popover";
import { Search } from "lucide-react";
import { useState } from "react";
import Float from "@taji/kit/ui/Float";
import { PopoverTrigger } from "@taji/kit/ui/Pop";

const CURRENCIES: [string, string][] = [
  ["AUD", "Australian Dollar"],
  ["BTC", "Bitcoin"],
  ["CAD", "Canadian Dollar"],
  ["CHF", "Swiss Franc"],
  ["CNY", "Chinese Yuan"],
  ["ETH", "Ethereum"],
  ["EUR", "Euro"],
  ["GBP", "British Pound"],
  ["HKD", "Hong Kong Dollar"],
  ["JPY", "Japanese Yen"],
  ["USD", "US Dollar"],
  ["USDC", "USD Coin"],
  ["USDT", "Tether"],
];
const NO_FX = "Needs an FX source; Taji's data hub serves none yet";

/** The currency a symbol prices in: a pair's quote, else US dollars. */
export const unitOf = (symbol: string | null) => /\/([A-Z]+)$/.exec(symbol ?? "")?.[1] ?? "USD";

export default function UnitLabel({ unit, shown }: { unit: string; shown: boolean }) {
  const [find, setFind] = useState("");
  const name = CURRENCIES.find(([code]) => code === unit)?.[1] ?? unit;
  const q = find.trim().toLowerCase();
  const rows = CURRENCIES.filter(([code, words]) => code !== unit && (!q || code.toLowerCase().includes(q) || words.toLowerCase().includes(q)));
  return (
    <Popover.Root onOpenChange={(open) => !open && setFind("")}>
      <PopoverTrigger className="axis-unit" data-eid="pane.unit" data-shown={shown} aria-label={`${unit}, Currency`} data-tip="Currency">
        <span className="row">
          <span>{unit}</span>
          <svg viewBox="0 0 7 5" width="7" height="5" aria-hidden>
            <path d="M1 1.25 3.5 3.75 6 1.25" fill="none" stroke="currentColor" strokeWidth="1.2" />
          </svg>
        </span>
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="end" sideOffset={-1}>
          <Popover.Popup className="unitmenu" render={(props) => <Float {...props} />} data-eid="pane.unit.menu">
            <div className="head">Currencies</div>
            <label className="search">
              <Search size={18} strokeWidth={1.5} aria-hidden />
              <input className="find" data-eid="pane.unit.find" aria-label="Search currencies" placeholder="Search" value={find} onChange={(event) => setFind(event.target.value)} />
            </label>
            <ul>
              <li aria-current data-eid="pane.unit.on">
                <b>{unit}</b>
                <span>{name}</span>
              </li>
              <li className="sep" aria-hidden />
              {rows.map(([code, words]) => (
                <li key={code} aria-disabled data-tip={NO_FX}>
                  <b>{code}</b>
                  <span>{words}</span>
                </li>
              ))}
            </ul>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
