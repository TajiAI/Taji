// The details pane's fundamentals: each checked section in the order, title and height, `reference`'s
// fill of `details.sections@1` (the checked store and the menus are `desk/Sections.tsx`). The figures are useFinancials', and a section
// no read serves is the empty state (`Unserved.tsx`). A fund has its largest holdings in place of statements and ratings.
import { ChevronDown } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { isFund } from "@taji/kit/advanced/rows";
import { Unserved, useDetails, useProduct } from "@taji/plugin";
import { Chart } from "@taji/kit/financials/Chart";
import { AheadUnread, Amounts, NoDividends, PastUnread, useDividends } from "./Dividends";
import { NoReports, PerShare, useReports } from "./Earnings";
import { performance, showFinancials, useFinancials, type Read } from "./Financials";
import { analystAsk, useLastBeside, Views } from "./Forecast";
import { Largest, NoHoldings, useHoldings } from "./Holdings";
import Options from "./Options";
import { PeriodPick } from "./parts";
import { NOT_YET } from "@taji/kit/financials/reasons";
import { viewsOf } from "@taji/kit/financials/forecast";
import { signedPct, targetOf, type Target, type Tab } from "@taji/kit/financials/rows";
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
  const fund = isFund(useDetails(item).data?.kind);
  return <SectionsOf item={item} keyStats={keyStats} shown={shown} read={useFinancials(fund ? null : item)} fund={fund} />;
}

function PriceTarget({ item, target: { price, upside }, reread }: { item: string; target: Target; reread: () => void }) {
  useLastBeside(item, reread);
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
const Unread = ({ title, eid }: { title: string; eid: string }) => (
  <Section title={title} eid={eid}>
    <Unserved label={title} />
  </Section>
);

/** The last reports' earnings per share. */
function Reported({ item }: { item: string }) {
  const { rows, pending, error } = useReports(item);
  return (
    <Section title="Earnings" eid="details.earnings" more={rows.length ? { label: "More earnings", tab: "Earnings", item } : undefined}>
      {rows.length ? <PerShare rows={rows} shown={5} /> : pending ? <div className="fn-plot-empty" /> : <NoReports item={item} error={error} />}
    </Section>
  );
}

/** The last dividends a share. */
function Paid({ item }: { item: string }) {
  const { rows, pending, error, aheadError } = useDividends(item);
  return (
    <Section title="Dividends" eid="details.dividends" more={rows.length ? { label: "More dividends", tab: "Dividends", item } : undefined}>
      {pending ? <div className="fn-plot-empty" /> : error ? rows.length ? <PastUnread error={error} /> : <Unserved label="Dividends" product="corporate_actions" error={error} /> : rows.length ? <Amounts rows={rows} shown={5} /> : <NoDividends item={item} />}
      {!pending && !error && aheadError && <AheadUnread error={aheadError} />}
    </Section>
  );
}

/** What analysts say of a stock: their mean target with the kernel's upside, and how many hold each view. */
function Rated({ item }: { item: string }) {
  const { data, pending, error, reread } = useProduct<unknown>("fundamentals", analystAsk(item));
  const [target, views] = useMemo(() => [targetOf(data), viewsOf(data)], [data]);
  const served = target !== null || views.length > 0;
  return (
    <Section title="Analyst rating" eid="details.analysts" more={served ? { label: "See forecast", tab: "Forecast", item } : undefined}>
      {target && <PriceTarget item={item} target={target} reread={reread} />}
      {views.length > 0 && <Views views={views} />}
      {!served && (pending ? <div className="ds-row" /> : <Unserved label="Analyst rating" product="fundamentals" kind="analyst" error={error} />)}
    </Section>
  );
}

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
  const { income, pending, error } = read;
  const [period, setPeriod] = useState<"annual" | "quarterly">("annual");
  const show = (name: string) => on.has(name) && (fund ? !["Earnings", "Financials", "Analysts"].includes(name) : name !== "Holdings");
  if (on.size === 0) return null;
  return (
    <div className="ds" data-eid="details.fundamentals">
      {!pending && keyStats && show("Key stats") && <Unread title="Key stats" eid="details.keystats" />}
      {show("Earnings") && <Reported item={item} />}
      {show("Dividends") && <Paid item={item} />}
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
      {show("Analysts") && <Rated item={item} />}
      {show("Options") && <Options item={item} />}
      {!pending && show("Profile") && <Unread title="Profile" eid="details.profile" />}
    </div>
  );
}
