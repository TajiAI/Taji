// The bottom bar, one under each chart pane (`Canvas`) acting on that pane's chart, where one stands
// for the layout: the chart's date-range presets and go to date at its left; at its right the clock in
// the display zone, which is the zone's pick, on a stock chart its session and ADJ, on a future its session, B-ADJ and SET
// (`chart/data.ts`), and with two charts or more Maximize chart.
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import { Dialog } from "@base-ui/react/dialog";
import { Tabs } from "@base-ui/react/tabs";
import { CalendarDays, Check, ChevronLeft, ChevronRight, Clock3, X } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { zoneName } from "./ChartSettings";
import { sessionRefusal, useDividends, useFutureData, useSession, type SessionControl } from "./data";
import type { Session as Hours } from "@taji/kit/state/item";
import { setVisibleRange } from "./acts";
import type { PaneApi } from "./Pane";
import RangeBar from "./RangeBar";
import { useBarsPick, useDisplayTz, useNode, verb } from "@taji/plugin";
import { setDisplayTz } from "@taji/plugin/window";
import * as G from "@taji/kit/shell/tbglyphs";
import { GoToDate } from "@taji/kit/ui/glyphs";
import { instantOn, offsetOf, wallOf, zonesFor } from "@taji/kit/shell/zones";
import Float from "@taji/kit/ui/Float";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Div, Item } from "@taji/kit/ui/bar";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

/** The bar width the tabs fold under: they show at 565, the menu at 563. */
const FOLD_PX = 565;

type ViewNode = { symbol?: string | null; timeframe?: string | null; visible_range?: { start_utc: number; end_utc: number } | null };

export default function BottomBar({
  chart,
  pane,
  maximized,
  onMaximize,
  active,
}: {
  /** The pane's chart node. */
  chart: string;
  pane: () => PaneApi | null;
  maximized: boolean;
  /** The Maximize chart, null where the layout holds one pane. */
  onMaximize: (() => void) | null;
  /** The pane is the focused one, where ⌥G acts. */
  active: boolean;
}) {
  useKeymap();
  const view = useNode<ViewNode>(`${chart}/view`).data;
  const rows = useBarsPick(chart, (node) => node?.rows);
  const session = useSession(chart);
  const dividends = useDividends(chart);
  const future = useFutureData(chart);

  // The tabs, Go to and the session fold into the Date Range menu below `FOLD_PX`, and wherever they
  // overflow; they unfold once the bar is as wide as it was when they folded.
  const bar = useRef<HTMLDivElement>(null);
  const [folded, setFolded] = useState<number | null>(null);
  const collapsed = folded !== null;
  const fit = () => {
    const el = bar.current;
    if (!el) return;
    const tight = el.clientWidth < FOLD_PX || el.scrollWidth > el.clientWidth;
    setFolded((at) => (at === null ? (tight ? Math.max(el.scrollWidth, FOLD_PX) : null) : el.clientWidth >= at ? null : at));
  };
  // Again when what the bar holds changes (the tabs arrive with the chart's bars, after it has its width), not on every
  // render: a read of the width forces a layout, and the bar renders on every tick.
  useLayoutEffect(() => {
    const el = bar.current!;
    fit();
    const sized = new ResizeObserver(fit);
    sized.observe(el);
    const held = new MutationObserver(fit);
    held.observe(el, { childList: true, subtree: true });
    return () => {
      sized.disconnect();
      held.disconnect();
    };
  }, []);

  return (
    <Toolbar.Root className="fr-bottom" aria-label="Date range and time zone" data-eid="bottom" data-folded={collapsed} ref={bar}>
      <RangeBar
        collapsed={collapsed}
        onGoTo={() => bar.current?.querySelector<HTMLElement>('[data-eid="bottom.date"]')?.click()}
        chart={chart}
        symbol={view?.symbol ?? null}
        timeframe={view?.timeframe ?? null}
        range={view?.visible_range ?? null}
        rows={rows}
        onRange={(status, from) => pane()?.onRange(status, from)}
      />
      <Div />
      <GoTo chart={chart} pane={pane} active={active} disabled={!rows} daily={/^\d*[DWM]$/.test(view?.timeframe ?? "")} />
      <span className="tb-sp" />
      <Clock />
      {session && <SessionMenu control={session} />}
      {dividends && (
        <>
          <Div />
          <Item
            className="bb-btn"
            data-eid="bottom.adj"
            aria-label="Adjust data for dividends, ADJ"
            aria-pressed={dividends.value}
            disabled={dividends.why !== null}
            focusableWhenDisabled
            data-tip={dividends.tip}
            data-tip-side="top"
            onClick={() => dividends.set(!dividends.value)}
          >
            ADJ
          </Item>
        </>
      )}
      {future && (
        <>
          <Div />
          {(
            [
              ["bottom.back-adjust", "B-ADJ", "Adjust for contract changes", future.backAdjust],
              ["bottom.settlement", "SET", "Use settlement as close on daily interval", future.settlement],
            ] as const
          ).map(([eid, word, name, why]) => (
            <Item key={eid} className="bb-btn" data-eid={eid} aria-label={`${name}, ${word}`} aria-pressed={false} disabled focusableWhenDisabled data-tip={`${name}: ${why}`} data-tip-side="top">
              {word}
            </Item>
          ))}
        </>
      )}
      {onMaximize && (
        <>
          <Div />
          <Item
            className="bb-btn bb-max"
            data-eid="bottom.maximize"
            aria-label={maximized ? "Restore chart" : "Maximize chart"}
            aria-pressed={maximized}
            data-tip={maximized ? "Restore chart" : "Maximize chart"}
            {...tipKeys("maximize", { here: active })}
            data-tip-side="top"
            onClick={onMaximize}
          >
            <G.Maximize on={maximized} />
          </Item>
        </>
      )}
    </Toolbar.Root>
  );
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
type When = { date: string; time: string };

/** The month grid under the fields: Monday first, days after `today` disabled, `from`..`to` marked as the range. */
export function Month({ month, setMonth, today, from, to, pick }: { month: string; setMonth: (month: string) => void; today: string; from: string; to: string | null; pick: (date: string) => void }) {
  const [y, m] = month.split("-").map(Number) as [number, number];
  const shift = (by: number) => setMonth(new Date(Date.UTC(y, m - 1 + by, 1)).toISOString().slice(0, 7));
  const lead = (new Date(Date.UTC(y, m - 1, 1)).getUTCDay() + 6) % 7;
  const count = new Date(Date.UTC(y, m, 0)).getUTCDate();
  const name = (by: number) => {
    const at = new Date(Date.UTC(y, m - 1 + by, 1));
    return `${MONTHS[at.getUTCMonth()]} ${at.getUTCFullYear()}`;
  };
  return (
    <div className="gd-cal" data-eid="bottom.go-date.calendar">
      <div className="gd-cal-head">
        <button type="button" className="gd-cal-nav" aria-label={`Previous month, ${name(-1)}`} onClick={() => shift(-1)}>
          <ChevronLeft size={18} strokeWidth={1.5} />
        </button>
        <span className="gd-cal-t">{name(0)}</span>
        <button type="button" className="gd-cal-nav" aria-label={`Next month, ${name(1)}`} disabled={month >= today.slice(0, 7)} onClick={() => shift(1)}>
          <ChevronRight size={18} strokeWidth={1.5} />
        </button>
      </div>
      <div className="gd-cal-days">
        {DAYS.map((day) => (
          <span key={day}>{day}</span>
        ))}
      </div>
      <div className="gd-cal-grid">
        {Array.from({ length: lead }, (_, at) => (
          <span key={`lead${at}`} />
        ))}
        {Array.from({ length: count }, (_, at) => {
          const date = `${month}-${String(at + 1).padStart(2, "0")}`;
          const end = date === from || date === to;
          const within = to !== null && date > from && date < to;
          return (
            <button
              type="button"
              key={date}
              className="gd-day"
              data-mark={end ? "end" : within ? "within" : undefined}
              data-today={date === today || undefined}
              aria-pressed={end || within}
              aria-label={new Date(`${date}T00:00:00Z`).toLocaleDateString("en-GB", { timeZone: "UTC", weekday: "long", day: "numeric", month: "long", year: "numeric" })}
              disabled={date > today}
              onClick={() => pick(date)}
            >
              {at + 1}
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** The Go to dialog (⌥G on a pane): a day and time centred on the chart, or a custom range framed exactly; it
 *  reopens on the tab used last. */
export function GoTo({ chart, pane, active, disabled, daily }: { chart: string; pane: () => PaneApi | null; active: boolean; disabled: boolean; daily: boolean }) {
  useKeymap();
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"date" | "range">("date");
  const [said, setSaid] = useState<string | null>(null);
  const [at, setAt] = useState<When>({ date: "", time: "00:00" });
  const [from, setFrom] = useState<When>({ date: "", time: "00:00" });
  const [to, setTo] = useState<When>({ date: "", time: "00:00" });
  const [month, setMonth] = useState("");
  /** Which of the range's ends a picked day sets: the field focused last. */
  const [end, setEnd] = useState<"from" | "to">("from");
  // The fields read the axis's zone; a daily bar's stamp is its session date's UTC midnight, so daily reads UTC.
  const display = useDisplayTz();
  const zone = daily ? "UTC" : display;
  const now = wallOf(Math.floor(Date.now() / 1000), display);
  const today = now.date;
  const instant = (when: When) => instantOn(when.date, daily ? "00:00" : when.time, zone);
  const opened = (next: boolean) => {
    setOpen(next);
    setSaid(null);
    if (!next) return;
    const start = wallOf(pane()?.start() ?? Math.floor(Date.now() / 1000), zone).date;
    setAt({ date: today, time: "00:00" });
    setFrom({ date: start, time: "00:00" });
    // To now, so the range keeps today's session so far.
    setTo({ date: today, time: daily ? "00:00" : now.time });
    setEnd("from");
    setMonth((tab === "date" ? today : start).slice(0, 7));
  };
  const switchTo = (next: "date" | "range") => {
    setTab(next);
    setSaid(null);
    setMonth((next === "date" ? at.date : from.date).slice(0, 7) || today.slice(0, 7));
  };
  const go = async () => {
    if (tab === "date") {
      const t = instant(at);
      if (!Number.isFinite(t)) return setSaid(daily ? "Enter the date as YYYY-MM-DD" : "Enter the date as YYYY-MM-DD, the time as HH:MM");
      const why = pane()?.goTo(t) ?? null;
      setSaid(why);
      if (why === null) setOpen(false);
      return;
    }
    const [start, stop] = [instant(from), instant(to)];
    if (!Number.isFinite(start) || !Number.isFinite(stop)) return setSaid(daily ? "Enter the dates as YYYY-MM-DD" : "Enter the dates as YYYY-MM-DD, the times as HH:MM");
    if (start >= stop) return setSaid("The range ends before it starts");
    const post = setVisibleRange(chart, start, stop);
    const status = (await verb(post.path, post.body)).status;
    pane()?.onRange(status, start);
    if (status === 200 || status === 202) setOpen(false);
    else setSaid("The chart refused that range");
  };
  const when = (label: string, value: When, set: (value: When) => void, focus?: () => void) => (
    <div className="gd-when">
      <label className="gd-field gd-date">
        <input type="text" inputMode="numeric" placeholder="YYYY-MM-DD" aria-label={`${label} date`} value={value.date} onFocus={focus} onChange={(event) => set({ ...value, date: event.currentTarget.value })} />
        <CalendarDays size={18} strokeWidth={1.5} />
      </label>
      <label className="gd-field gd-time" data-off={daily || undefined}>
        <input type="text" inputMode="numeric" placeholder="HH:MM" aria-label={`${label} time`} value={value.time} disabled={daily} onChange={(event) => set({ ...value, time: event.currentTarget.value })} />
        <Clock3 size={18} strokeWidth={1.5} />
      </label>
    </div>
  );
  const pickRange = (date: string) => {
    if (end === "from") {
      setFrom({ ...from, date });
      if (date > to.date) setTo({ ...to, date });
      setEnd("to");
    } else if (date < from.date) setFrom({ ...from, date });
    else setTo({ ...to, date });
  };
  return (
    <Dialog.Root open={open} onOpenChange={opened}>
      <Item render={<Dialog.Trigger />} className="bb-btn" data-eid="bottom.date" aria-label="Go to" data-tip="Go to" {...tipKeys("goTo", { here: active })} data-tip-side="top" disabled={disabled}>
        <GoToDate size={20} strokeWidth={1.4} />
      </Item>
      <Dialog.Portal>
        <Dialog.Popup className="sheet go-date" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="bottom.go-date" data-tab={tab}>
          <div className="dlg-head" data-drag>
            <Dialog.Title className="dlg-t">Go to</Dialog.Title>
            <Dialog.Close className="dlg-x" data-eid="bottom.go-date.close" aria-label="Close">
              <X size={18} strokeWidth={1.75} />
            </Dialog.Close>
          </div>
          <Tabs.Root className="sh-tabs" value={tab} onValueChange={switchTo}>
            <Tabs.List className="gd-tabs" aria-label="Go to" activateOnFocus>
              {(
                [
                  ["date", "Date"],
                  ["range", "Custom range"],
                ] as const
              ).map(([id, name]) => (
                <Tabs.Tab key={id} value={id} className="sh-tab" data-eid={`bottom.go-date.${id}`}>
                  {name}
                </Tabs.Tab>
              ))}
            </Tabs.List>
          </Tabs.Root>
          <form
            className="gd-body"
            onSubmit={(event) => {
              event.preventDefault();
              void go();
            }}
          >
            {tab === "date" ? (
              <>
                {when("Go to", at, setAt)}
                <Month month={month} setMonth={setMonth} today={today} from={at.date} to={null} pick={(date) => setAt({ ...at, date })} />
              </>
            ) : (
              <>
                {when("From", from, setFrom, () => setEnd("from"))}
                {when("To", to, setTo, () => setEnd("to"))}
                <Month month={month} setMonth={setMonth} today={today} from={from.date} to={to.date} pick={pickRange} />
              </>
            )}
            {said && <span className="said">{said}</span>}
            <button type="submit" hidden />
          </form>
          <div className="sh-foot">
            <Dialog.Close className="sh-btn" data-eid="bottom.go-date.cancel">
              Cancel
            </Dialog.Close>
            <button type="button" className="sh-btn sh-ok" data-eid="bottom.go-date.go" onClick={() => void go()}>
              Go to
            </button>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The session menu: the chart's session, the others disabled with the reason while it cannot switch. */
function SessionMenu({ control }: { control: SessionControl }) {
  const now = control.items.find((one) => one.id === control.value) ?? control.items[0]!;
  return (
    <Menu.Root>
      <Item render={<Menu.Trigger />} className="bb-btn" data-eid="bottom.session" aria-label={`${now.name}, ${now.word}`} data-tip={now.name} data-tip-side="top">
        {now.word}
      </Item>
      <MenuPop side="top" collisionAvoidance={{ side: "none", align: "none" }} className="sessions" data-eid="bottom.sessions">
        <Menu.Group className="tb-scroll">
          <Menu.GroupLabel className="sessions-head">SESSION</Menu.GroupLabel>
          <SessionRows control={control} />
        </Menu.Group>
      </MenuPop>
    </Menu.Root>
  );
}

/** The sessions as menu rows, the chart's checked; the session menu's and the phone's ⋯'s. */
export function SessionRows({ control }: { control: SessionControl }) {
  return (
    <Menu.RadioGroup value={control.value} onValueChange={(next) => control.set(next as Hours)}>
      {control.items.map((one) => (
        <Menu.RadioItem className="tb-item" key={one.id} value={one.id} closeOnClick disabled={sessionRefusal(control, one.id) !== undefined} data-tip={sessionRefusal(control, one.id)}>
          <span className="tb-label">{one.name}</span>
        </Menu.RadioItem>
      ))}
    </Menu.RadioGroup>
  );
}

/** UTC, then the zones by their offset at `now`, the display zone checked; the Timezone menu's and the phone's ⋯'s. */
export function ZoneRows({ now }: { now: Date }) {
  const zone = useDisplayTz();
  return (
    <Menu.RadioGroup value={zone}>
      {zonesFor(Intl.DateTimeFormat().resolvedOptions().timeZone, now).map((one) => (
        <Menu.RadioItem className="zone" key={one.id} value={one.id} data-zone={one.id} closeOnClick onClick={() => one.id !== zone && void setDisplayTz(one.id)}>
          <span className="zone-ic">{one.id === zone && <Check size={28} strokeWidth={1.5} viewBox="-2 -2 28 28" />}</span>
          <span className="zone-lb">{one.id === "UTC" ? "UTC" : zoneName(one.id, one.name, now)}</span>
        </Menu.RadioItem>
      ))}
    </Menu.RadioGroup>
  );
}

/**
 * The wall clock in the display zone, ticking alone so nothing else redraws; the Timezone menu over it: UTC,
 * then the zones by their offset, the display zone checked. It is the zone's pick: every time the window shows reads in
 * the one chosen here, as the time axis's menu and chart Settings set it.
 */
const Clock = memo(function Clock() {
  const zone = useDisplayTz();
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const beat = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(beat);
  }, []);
  const time = `${now.toLocaleTimeString("en-US", { timeZone: zone, hour12: false })} ${offsetOf(zone, now)}`;
  return (
    <Menu.Root>
      <Item render={<Menu.Trigger />} className="bb-btn bb-clock" data-eid="bottom.zone" data-zone={zone} aria-label={`Timezone, ${time}`} data-tip="Timezone" data-tip-side="top">
        <span className="num" data-eid="bottom.clock">
          {time}
        </span>
      </Item>
      <MenuPop side="top" collisionAvoidance={{ side: "none", align: "none" }} className="zones" data-eid="bottom.zones">
        <div className="tb-scroll">
          <ZoneRows now={now} />
        </div>
      </MenuPop>
    </Menu.Root>
  );
});
