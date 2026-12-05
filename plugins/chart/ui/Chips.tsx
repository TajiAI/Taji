// The chart's head on the phone (`compact`), in place of the pane's head and its bottom bar: one row of chips scrolling
// sideways (the interval, the bar's style, Indicators, Alert, Draw, ⋯, then the range presets), each but Indicators (its
// sheet, `IndicatorSheet.tsx`) opening what its window twin opens by the same handler, and while Draw is pressed the
// drawing strip as a row under it. ⋯ holds the head's and the bar's other acts; Expand, outside the scroll, takes the
// chart into the phone's theatre. Not drawn: the interval and style favourites.
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import { ChevronRight, Ellipsis, Expand } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { useBarsPick, useNode } from "@taji/plugin";
import { offered, SymbolSearch, undoChart, type Undoable } from "@taji/plugin/window";
import type { Style } from "@taji/kit/shell/tbglyphs";
import * as G from "@taji/kit/shell/tbglyphs";
import { Item } from "@taji/kit/ui/bar";
import { MenuPop } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { apiOf } from "./apis";
import { GoTo, SessionRows, ZoneRows } from "./BottomBar";
import { openSettings } from "./ChartSettings";
import { useDividends, useSession } from "./data";
import { StyleMenu } from "./Head";
import IndicatorSheet from "./IndicatorSheet";
import Intervals from "./Intervals";
import { DrawRow } from "./LeftStrip";
import RangeBar from "./RangeBar";
import { askCompare, useComparing } from "./toolbar";

/** How far a menu's glass reaches past it: its least distance from the screen's edge. */
const GLASS_REACH = 24;

type ViewNode = { symbol?: string | null; timeframe?: string | null; style?: Style; visible_range?: { start_utc: number; end_utc: number } | null };

export default function Chips({ deskId, chart, active, draw, onDraw, onExpand }: { deskId: string; chart: string; active: boolean; draw: boolean; onDraw: (on: boolean) => void; onExpand: (() => void) | null }) {
  const view = useNode<ViewNode>(`${chart}/view`).data;
  const rows = useBarsPick(chart, (node) => node?.rows);
  const undoable = useNode<Undoable>(`desk/${deskId}/undo`).data;
  const comparing = useComparing() === chart;
  const session = useSession(chart);
  const dividends = useDividends(chart);
  const [said, say] = useSaid();
  /** The Indicators sheet, mounted from its first open: a closed one's dialog would be a second `ph.sheet` on the page. */
  const [indicators, setIndicators] = useState<boolean | null>(null);
  const row = useRef<HTMLDivElement>(null);
  const pane = () => apiOf(chart);
  const timeframe = view?.timeframe ?? null;
  return (
    <div className="ch-top" data-draw={draw || undefined}>
      <div className="ch-row">
        <Toolbar.Root className="ch-chips" aria-label="Chart tools" data-eid="ph.chart.chips" ref={row}>
          <Intervals eid="ph.chart.interval" chart={chart} timeframe={timeframe} disabled={false} onRefusal={say} />
          <StyleMenu eid="ph.chart.style" chart={chart} style={view?.style ?? null} />
          <Item className="chip" data-eid="ph.chart.indicators" onClick={() => setIndicators(true)}>
            Indicators
          </Item>
          <Item className="chip" data-eid="ph.chart.alert" onClick={() => pane()?.alert()}>
            <G.Alert />
            Alert
          </Item>
          <Item className="chip" data-eid="ph.chart.draw" aria-pressed={draw} onClick={() => onDraw(!draw)}>
            Draw
          </Item>
          <Menu.Root>
            <Item render={<Menu.Trigger />} className="chip" data-eid="ph.chart.more" aria-label="More chart acts">
              <Ellipsis size={16} strokeWidth={1.75} aria-hidden="true" />
            </Item>
            <MenuPop className="ch-more" data-eid="ph.chart.more.menu" collisionPadding={GLASS_REACH}>
              <Menu.Item className="tb-item" data-eid="ph.chart.undo" disabled={!offered(undoable, false)} onClick={() => void undoChart(deskId, false)}>
                Undo
              </Menu.Item>
              <Menu.Item className="tb-item" data-eid="ph.chart.redo" disabled={!offered(undoable, true)} onClick={() => void undoChart(deskId, true)}>
                Redo
              </Menu.Item>
              <Menu.Item className="tb-item" data-eid="ph.chart.compare" onClick={() => askCompare(chart)}>
                Compare symbol…
              </Menu.Item>
              <Menu.Item className="tb-item" data-eid="ph.chart.settings" onClick={() => openSettings(chart)}>
                Chart settings…
              </Menu.Item>
              {/* The bottom bar's Go to, its trigger not drawn here (`chart.css`), as the bar's folded Date Range opens it. */}
              <Menu.Item className="tb-item" data-eid="ph.chart.goto" disabled={!rows} onClick={() => row.current?.querySelector<HTMLElement>('[data-eid="bottom.date"]')?.click()}>
                Go to date…
              </Menu.Item>
              <Menu.Separator className="tb-sep" />
              <Sub eid="ph.chart.zone" name="Time zone">
                <ZoneRows now={new Date()} />
              </Sub>
              {session && (
                <Sub eid="ph.chart.session" name="Session">
                  <SessionRows control={session} />
                </Sub>
              )}
              {dividends && (
                <Menu.CheckboxItem
                  className="tb-item tb-item--check"
                  data-eid="ph.chart.adj"
                  checked={dividends.value}
                  disabled={dividends.why !== null}
                  data-tip={dividends.tip}
                  closeOnClick
                  onCheckedChange={() => dividends.set(!dividends.value)}
                >
                  Adjust data for dividends
                </Menu.CheckboxItem>
              )}
            </MenuPop>
          </Menu.Root>
          <GoTo chart={chart} pane={pane} active={active} disabled={!rows} daily={/^\d*[DWM]$/.test(timeframe ?? "")} />
          <i className="ch-div" aria-hidden="true" />
          <RangeBar
            eid="ph.chart.range"
            chart={chart}
            symbol={view?.symbol ?? null}
            timeframe={timeframe}
            range={view?.visible_range ?? null}
            rows={rows}
            onRange={(status, from) => pane()?.onRange(status, from)}
          />
        </Toolbar.Root>
        {onExpand && (
          <button type="button" className="ch-expand" data-eid="ph.chart.expand" aria-label="Expand the chart" onClick={onExpand}>
            <Expand size={20} strokeWidth={1.75} aria-hidden="true" />
          </button>
        )}
      </div>
      {draw && <DrawRow />}
      {indicators !== null && <IndicatorSheet chart={chart} open={indicators} onClose={() => setIndicators(false)} />}
      <SymbolSearch chart={chart} item={null} compare open={comparing ? { key: "", n: 1 } : null} onClose={() => askCompare(null)} />
      <Said className="ch-said" data-eid="ph.chart.said" said={said} />
    </div>
  );
}

/** A row of ⋯ opening its own list beside it. */
function Sub({ eid, name, children }: { eid: string; name: string; children: ReactNode }) {
  return (
    <Menu.SubmenuRoot>
      <Menu.SubmenuTrigger className="tb-item" data-eid={eid}>
        {name}
        <ChevronRight size={18} strokeWidth={1.5} aria-hidden="true" />
      </Menu.SubmenuTrigger>
      <MenuPop className="ch-more" data-eid={`${eid}.menu`} collisionPadding={GLASS_REACH}>
        <div className="tb-scroll">{children}</div>
      </MenuPop>
    </Menu.SubmenuRoot>
  );
}
