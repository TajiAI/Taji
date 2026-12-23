// The details pane's fundamentals: each checked section in the order, title and height, `reference`'s
// fill of `details.sections@1` (the checked store and the menus are `desk/Sections.tsx`). The figures are useFinancials', and a section
// no read serves is the empty state (`Unserved.tsx`). A fund has its largest holdings in place of statements and ratings.
import { ChevronDown } from "lucide-react";
import { useState, type ReactNode } from "react";
import { isFund } from "@taji/kit/advanced/rows";
import { symbolsWord } from "@taji/kit/state/item";
import { Unserved, useProduct, type DetailsRow } from "@taji/plugin";
import { Chart } from "@taji/kit/financials/Chart";
import { performance, showFinancials, useFinancials, type Read } from "./Financials";
import { Largest, NoHoldings, useHoldings } from "./Holdings";
import Options from "./Options";
import { PeriodPick } from "./parts";
import { NOT_YET } from "@taji/kit/financials/reasons";
import { signedPct, type Target, type Tab } from "@taji/kit/financials/rows";
import Seasonals from "./Seasonals";

/** A section: its title, its body, its More pill opening its Financials tab, else disabled saying `why`. */
export function Section({ title, eid, more, children }: { title: ReactNode; eid: string; more?: { label: string; tab?: Tab; item: string; why?: string }; children: ReactNode }) {
  return (
    <div className="dt-sec ds-sec" data-eid={eid}>
      <div className="dt-sec-title ds-head">
        {title}
      </div>
      {children}
      {more && (
        <button type="button" className="ds-cta" disabled={!more.tab} data-tip={more.tab ? undefined : (more.why ?? NOT_YET)} onClick={() => more.tab && showFinancials(more.item, more.tab)}>
          {more.label}
        </button>
      )}
    </div>
  );
}

/** The checked sections for the equity `item`; Key stats only where the kernel stated none (`keyStats`). */
export function DetailsSections({ item, keyStats, shown }: { item: string; keyStats: boolean; shown: ReadonlySet<string> }) {
  const fund = isFund(useProduct<DetailsRow | null>("details", symbolsWord(item)).data?.kind);
  return <SectionsOf item={item} keyStats={keyStats} shown={shown} read={useFinancials(fund ? null : item)} fund={fund} />;
}

function PriceTarget({ price, upside }: Target) {
  return (
    <div className="ds-row">
      <span className="ds-k">1 year price target</span>
      <span className="ds-v">
        {price.toFixed(2)} <span className={upside >= 0 ? "fn-up" : "fn-down"}>({signedPct(upside)})</span>
      </span>
    </div>
  );
}

/** A section nothing serves: its title over the empty state. */
const Unread = ({ title, eid, product = null, error = null }: { title: string; eid: string; product?: string | null; error?: unknown }) => (
  <Section title={title} eid={eid}>
    <Unserved label={title} product={product} error={error} />
  </Section>
);

/** A fund's ten largest holdings. */
function Held({ item }: { item: string }) {
  const { rows, pending, error } = useHoldings(item, 10);
  return (
    <Section title="Holdings" eid="details.holdings" more={rows.length ? { label: "More holdings", tab: "Holdings", item } : undefined}>
      {rows.length || pending ? <Largest rows={rows} pending={pending} /> : <NoHoldings error={error} />}
    </Section>
  );
}

export function SectionsOf({ item, keyStats, shown: on, read, fund = false }: { item: string; keyStats: boolean; shown: ReadonlySet<string>; read: Read; fund?: boolean }) {
  const { income, target, pending, error } = read;
  const [period, setPeriod] = useState<"annual" | "quarterly">("annual");
  const show = (name: string) => on.has(name) && (fund ? name !== "Financials" && name !== "Analysts" : name !== "Holdings");
  if (on.size === 0) return null;
  return (
    <div className="ds" data-eid="details.fundamentals">
      {!pending && keyStats && show("Key stats") && <Unread title="Key stats" eid="details.keystats" />}
      {!pending && show("Earnings") && <Unread title="Earnings" eid="details.earnings" product="earnings" />}
      {!pending && show("Dividends") && <Unread title="Dividends" eid="details.dividends" />}
      {show("Holdings") && <Held item={item} />}
      {!pending && show("Financials") && (
        <Section
          title={
            <span className="ds-title">
              Income statement <ChevronDown size={14} strokeWidth={1.75} />
            </span>
          }
          eid="details.financials"
          more={income ? { label: "More financials", tab: "Overview", item } : undefined}
        >
          {income ? (
            <>
              <PeriodPick period={period} onPeriod={setPeriod} eid="details.financials.period" />
              <Chart key={period} periods={income[period].periods.map((one) => one.replace(/^20/, "'"))} shown={5} series={performance(income[period])} />
            </>
          ) : (
            <Unserved label="The income statement" product="fundamentals" kind="income" error={error} />
          )}
        </Section>
      )}
      {!pending && show("Performance") && <Unread title="Performance" eid="details.performance" />}
      {show("Seasonals") && <Seasonals item={item} />}
      {!pending && show("Technicals") && <Unread title="Technicals" eid="details.technicals" />}
      {!pending && show("Analysts") && (
        <Section title="Analyst rating" eid="details.analysts" more={target ? { label: "See forecast", tab: "Forecast", item } : undefined}>
          {target ? <PriceTarget {...target} /> : <Unserved label="Analyst rating" product="fundamentals" kind="analyst" error={error} />}
        </Section>
      )}
      {show("Options") && <Options item={item} />}
      {!pending && show("Profile") && <Unread title="Profile" eid="details.profile" />}
    </div>
  );
}
