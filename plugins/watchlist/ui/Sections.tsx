// The details pane's own: the head's sections menu (Financials and the SEC pages open through `reference`'s commands) and its `…`
// menu of section checkboxes, the checked store, and Key stats' rows. The sections themselves are `reference`'s fill of
// `details.sections@1`.
import { Menu } from "@base-ui/react/menu";
import { ChartColumn, ChevronDown, UserRound, Ellipsis, FileText, Gauge as GaugeIcon, Landmark, Layers, LayoutGrid, Newspaper, TrendingUp, Users, CalendarRange, ChartCandlestick } from "lucide-react";
import { Briefcase, Flag } from "lucide-react";
import { useState, useSyncExternalStore, type ReactNode } from "react";
import { Item, Sep } from "@taji/kit/chart/ctxmenu";
import { textOf } from "@taji/kit/state/item";
import { keep, run, setting } from "@taji/plugin";
import { NO_BONDS, NOT_YET, OPEN_OPTIONS } from "@taji/kit/financials/reasons";
import Float from "@taji/kit/ui/Float";

/** The `…` rows in its order, each with why Taji draws it not (`null`: drawn;
 *  Latest news is the NewsCard) and whether it starts on. */
const ROWS: [name: string, unbuilt: string | null, on: boolean][] = [
  ["Bid & Ask", NOT_YET, false],
  ["Volume", null, true],
  ["Price ranges", NOT_YET, false],
  ["Latest news", null, true],
  ["Notes", NOT_YET, false],
  ["Key stats", null, true],
  ["Valuation history", NOT_YET, false],
  ["Pricing model", NOT_YET, false],
  ["Earnings", null, false],
  ["Dividends", null, true],
  ["Holdings", null, true],
  ["Financials", null, true],
  ["Performance", null, true],
  ["Seasonals", null, true],
  ["Technicals", null, true],
  ["Analysts", null, true],
  ["Bonds", NO_BONDS, false],
  ["Community", "Community is not part of Taji", false],
  ["Profile", null, true],
  ["Options", null, true],
];
const KEY = "taji.details.sections";

function sectionsAtStart(): Set<string> {
  const held = setting<unknown>(KEY, null);
  if (Array.isArray(held)) return new Set(held.filter((one): one is string => typeof one === "string"));
  return new Set(ROWS.filter(([, unbuilt, on]) => unbuilt === null && on).map(([name]) => name));
}

let checked: Set<string> | null = null;
const now = () => (checked ??= sectionsAtStart());
const heard = new Set<() => void>();

function toggle(name: string): void {
  const was = now();
  checked = new Set(was.has(name) ? [...was].filter((one) => one !== name) : [...was, name]);
  keep(KEY, [...checked]);
  for (const hear of heard) hear();
}

const onChecked = (hear: () => void) => {
  heard.add(hear);
  return () => heard.delete(hear);
};
export const useChecked = () =>
  useSyncExternalStore(
    onChecked,
    now,
    now,
  );

const icon = (Icon: typeof ChartColumn) => () => <Icon size={20} strokeWidth={1.5} />;

/** The head's Metrics menu, `note` (its Add note), then its Settings menu of sections, right of the symbol in
 *  that order, and so its Tab order. */
export function DetailsMenus({ item, note }: { item: string; note: ReactNode }) {
  const symbol = textOf(item);
  const on = useChecked();
  return (
    <span className="ds-acts">
      <Menu.Root>
        <Menu.Trigger className="ds-btn" data-eid="details.sections" aria-label="Metrics" data-tip="Metrics">
          <LayoutGrid size={18} strokeWidth={1.5} />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer" side="bottom" align="start" sideOffset={2} collisionAvoidance={{ side: "none" }}>
            <Menu.Popup className="ctxmenu ds-menu" render={(props) => <Float {...props} />} data-eid="details.sections.menu">
              <div className="ctxbox">
                <div className="ctxhead">FUNDAMENTALS</div>
                <Item icon={icon(ChartColumn)} eid="details.sections.financials" onClick={() => void run("reference.showFinancials@1", { item })}>
                  Financials
                </Item>
                <Item icon={icon(FileText)} eid="details.sections.documents" onClick={() => void run("reference.showFilings@1", { page: "filings", symbol })}>
                  Documents
                </Item>
                <Item icon={icon(UserRound)} eid="details.sections.insiders" onClick={() => void run("reference.showFilings@1", { page: "insiders", symbol })}>
                  Insider trades
                </Item>
                <Item icon={icon(Briefcase)} eid="details.sections.holdings" onClick={() => void run("reference.showFilings@1", { page: "holdings", symbol })}>
                  Fund holdings
                </Item>
                <Item icon={icon(Flag)} eid="details.sections.stakes" onClick={() => void run("reference.showFilings@1", { page: "stakes", symbol })}>
                  Ownership stakes
                </Item>
                <Sep />
                <div className="ctxhead">ANALYSIS</div>
                {(
                  [
                    [GaugeIcon, "Technicals"],
                    [CalendarRange, "Seasonals"],
                    [Newspaper, "News"],
                    [TrendingUp, "Forecast"],
                    [Users, "Community"],
                  ] as const
                ).map(([Icon, name]) => (
                  <Item key={name} icon={icon(Icon)} disabled title={NOT_YET} onClick={() => {}}>
                    {name}
                  </Item>
                ))}
                <Sep />
                <div className="ctxhead">ASSETS</div>
                {(
                  [
                    [ChartCandlestick, "Options", OPEN_OPTIONS],
                    [Landmark, "Bonds", NO_BONDS],
                    [Layers, "ETFs", NOT_YET],
                  ] as const
                ).map(([Icon, name, why]) => (
                  <Item key={name} icon={icon(Icon)} disabled title={why} onClick={() => {}}>
                    {name}
                  </Item>
                ))}
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {note}
      <Menu.Root>
        <Menu.Trigger className="ds-btn" data-eid="details.more" aria-label="Details settings" data-tip="Settings">
          <Ellipsis size={18} strokeWidth={1.5} />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={2} collisionAvoidance={{ side: "none" }}>
            <Menu.Popup className="ctxmenu ds-menu" render={(props) => <Float {...props} />} data-eid="details.more.menu">
              <div className="ctxbox">
                {ROWS.map(([name, unbuilt]) => (
                  <Menu.CheckboxItem key={name} className="ctx ds-mi" checked={!unbuilt && on.has(name)} disabled={unbuilt !== null} data-tip={unbuilt ?? undefined} closeOnClick={false} onCheckedChange={() => toggle(name)}>
                    <span className="ic">
                      <i className="wl-box" data-on={!unbuilt && on.has(name)} />
                    </span>
                    <span className="lb">{name}</span>
                  </Menu.CheckboxItem>
                ))}
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </span>
  );
}

const Expand = ({ open, onToggle }: { open: boolean; onToggle: () => void }) => (
  <button type="button" className="ds-expand" aria-label={open ? "Show less" : "Show more"} aria-expanded={open} onClick={onToggle}>
    <ChevronDown size={16} strokeWidth={1.75} />
  </button>
);

/** The Key stats: the first four rows, a chevron showing the rest; `tips` a figure's own source, by its label. */
export function KeyRows({ rows, tips }: { rows: [string, string][]; tips: Record<string, string> }) {
  const [all, setAll] = useState(false);
  return (
    <>
      {(all ? rows : rows.slice(0, 4)).map(([k, v]) => (
        <div key={k} className="ds-row">
          <span className="ds-k">{k}</span>
          <span className="ds-v" data-tip={tips[k]} data-eid={tips[k] && "details.stat"}>
            {v}
          </span>
        </div>
      ))}
      {rows.length > 4 && <Expand open={all} onToggle={() => setAll(!all)} />}
    </>
  );
}
