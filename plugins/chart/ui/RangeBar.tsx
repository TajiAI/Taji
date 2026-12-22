// The bottom bar's date ranges over the focused chart: each preset posts the timeframe,
// then the window, as an agent posts them (the timeframe only when it
// changes), and reads pressed while the pane's view still matches it.
import { Menu } from "@base-ui/react/menu";

import { useEffect, useRef, useState } from "react";
import { symbolsWord } from "@taji/kit/state/item";
import { onFrame, read, useBarsPick, useNode, verb, type Row } from "@taji/plugin";
import { send, type Post } from "@taji/plugin/window";
import { setTimeframe, setVisibleRange } from "./acts";
import { specOf, type Cls } from "@taji/kit/chart/instrument";
import { calendarPath, type CalendarNode, type Session } from "./sessions";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Updown } from "@taji/kit/ui/Select";
import { Item } from "@taji/kit/ui/bar";
import { keyLabel, useKeymap } from "@taji/kit/shell/keymap";

/** Each preset's timeframe and window. */
export const PRESETS = [
  { id: "1D", timeframe: "1m" },
  { id: "5D", timeframe: "5m" },
  { id: "1M", timeframe: "30m" },
  { id: "3M", timeframe: "1h" },
  { id: "6M", timeframe: "2h" },
  { id: "YTD", timeframe: "D" },
  { id: "1Y", timeframe: "D" },
  { id: "5Y", timeframe: "W" },
  { id: "All", timeframe: "M" },
] as const;
export type Preset = (typeof PRESETS)[number]["id"];

/** Each preset's tooltip, the words (All says its month, not the 4 hours {@link allTimeframe} falls back to). */
const TIPS: Record<Preset, string> = {
  "1D": "1 day in 1 minute intervals",
  "5D": "5 days in 5 minutes intervals",
  "1M": "1 month in 30 minutes intervals",
  "3M": "3 months in 1 hour intervals",
  "6M": "6 months in 2 hours intervals",
  YTD: "Year to day in 1 day intervals",
  "1Y": "1 year in 1 day intervals",
  "5Y": "5 years in 1 week intervals",
  All: "All data in 1 month intervals",
};

const DAY = 86_400;

/** Where `preset`'s window starts when the newest bar is at `last` (UTC seconds): 1D its session open (UTC day for crypto), 5D the fifth session back, All the earliest. */
export function startOf(preset: Preset, last: number, sessions?: readonly Session[], cls?: Cls): number {
  const day = last - (last % DAY);
  const opens =
    cls !== "crypto" && sessions?.length
      ? sessions.map((s) => s.ext_open_utc ?? s.open_utc).toSorted((a, b) => a - b)
      : null;
  const sessionIdx = () => {
    if (!opens) return -1;
    let i = opens.length - 1;
    while (i >= 0 && opens[i]! > last) i--;
    return i;
  };
  const back = (months: number) => {
    const at = new Date(last * 1000);
    at.setUTCMonth(at.getUTCMonth() - months);
    return at.getTime() / 1000;
  };
  switch (preset) {
    case "1D": {
      const idx = sessionIdx();
      return idx >= 0 ? opens![idx]! : day;
    }
    case "5D": {
      const idx = sessionIdx();
      if (idx >= 4) return opens![idx - 4]!;
      let [at, weekdays] = [day, 0];
      while (weekdays < 4) {
        at -= DAY;
        if (![0, 6].includes(new Date(at * 1000).getUTCDay())) weekdays++;
      }
      return at;
    }
    case "1M":
      return back(1);
    case "3M":
      return back(3);
    case "6M":
      return back(6);
    case "YTD":
      return Date.UTC(new Date(last * 1000).getUTCFullYear(), 0, 1) / 1000;
    case "1Y":
      return back(12);
    case "5Y":
      return back(60);
    case "All":
      return 0;
  }
}

/** One series `GET /held?product=bars` lists for a symbol. */
type Held = { timeframe: string };
/** A `data/coverage` source row. */
type Source = { class: string; linked: boolean; intervals: string[] };
/** What All takes where M cannot be served: the coarsest a 1m series makes. */
type All = "M" | "4h";
/** A preset posted on another timeframe, and the rows held when it was. */
type Waiting = { preset: Preset; timeframe: string; rows: Row[] | undefined };

/**
 * The timeframe All takes for a symbol of class `cls` whose series `held` lists: M where
 * one is daily (`timeframe` `D`) or a linked source serves the class daily, else 4h where
 * it holds a 1m series. Nothing held stays M, whose answer names the missing link.
 */
export function allTimeframe(held: Held[], cls: string, sources: Source[]): All {
  const daily = held.some((row) => row.timeframe === "D");
  const linked = sources.some((row) => row.class === cls && row.linked && row.intervals.includes("D"));
  return daily || linked || held.length === 0 ? "M" : "4h";
}

/** {@link allTimeframe} off the kernel's reads; M where either fails. */
async function allOf(item: string, cls: string): Promise<All> {
  try {
    const [held, coverage] = await Promise.all([read(`held?product=bars&${symbolsWord(item)}`), read("data/coverage")]);
    return allTimeframe(held as Held[], cls, (coverage as { data: Source[] }).data);
  } catch {
    return "M";
  }
}

/** A pane whose daily-or-coarser load failed (a persisted All on a 1m cache) moves to what All takes, so it shows bars. */
export async function unstrand(chart: string, item: string, cls: string, timeframe: string, source: string | null | undefined): Promise<void> {
  if (source !== "failed" || !["D", "W", "M"].includes(timeframe)) return;
  const to = await allOf(item, cls);
  if (to === "M") return;
  const post = setTimeframe(chart, to);
  await verb(post.path, post.body);
}

const timeframeOf = (preset: Preset, all: All) => (preset === "All" ? all : PRESETS.find((one) => one.id === preset)!.timeframe);

/** The two posts a preset makes, in order: the timeframe (All's `all`), then the window to `last`. */
export const presetPosts = (chart: string, preset: Preset, last: number, all: All = "M", sessions?: readonly Session[], cls?: Cls): Post[] => [
  setTimeframe(chart, timeframeOf(preset, all)),
  setVisibleRange(chart, startOf(preset, last, sessions, cls), last),
];

/** How long All waits on its history load's answer. */
const LOAD_WAIT_MS = 30_000;

/** The last bar at or before `t`, the first when none is. */
function atOrBefore(rows: Row[], t: number): number {
  let [low, high] = [0, rows.length - 1];
  while (low < high) {
    const mid = (low + high + 1) >> 1;
    if (rows[mid]!.t <= t) low = mid;
    else high = mid - 1;
  }
  return low;
}

/** The preset the view holds: its timeframe (All's `all`, checked first), a window reaching the newest bar, and its start within a bar of the preset's. */
export function pressed(
  timeframe: string | null,
  range: { start_utc: number; end_utc: number } | null,
  rows: Row[],
  all: All = "M",
  sessions?: readonly Session[],
  cls?: Cls,
): Preset | null {
  if (!range || rows.length < 2) return null;
  const last = rows.length - 1;
  if (atOrBefore(rows, range.end_utc) < last - 1) return null;
  const start = atOrBefore(rows, range.start_utc);
  const hit = [PRESETS.at(-1)!, ...PRESETS.slice(0, -1)].find(
    (preset) => timeframeOf(preset.id, all) === timeframe && Math.abs(atOrBefore(rows, startOf(preset.id, rows[last]!.t, sessions, cls)) - start) <= 1,
  );
  return hit?.id ?? null;
}

export default function RangeBar({
  chart,
  symbol,
  timeframe,
  range,
  rows,
  onRange,
  collapsed = false,
  onGoTo,
  eid = "bottom.range",
}: {
  /** Too narrow for the tabs: the Date Range menu, Go to… at its foot. */
  collapsed?: boolean;
  onGoTo?: () => void;
  /** The presets' eid, each `<eid>.<preset>`: the bottom bar's, or the phone's chip row's. */
  eid?: string;
  chart: string;
  /** The pane's item. */
  symbol: string | null;
  timeframe: string | null;
  range: { start_utc: number; end_utc: number } | null;
  /** Undefined while the pane's bars are unread: the bar stays mounted, so a preset's window still waiting outlives a timeframe switch. */
  rows: Row[] | undefined;
  /** The window's answer and its start: 202 while older history loads. */
  onRange: (status: number, from: number) => void;
}) {
  useKeymap();
  const [all, setAll] = useState<All>("M");
  const first = useBarsPick(chart, (node) => node?.extent?.first_utc);
  const cls = useBarsPick(chart, (_, wire) => specOf(wire).class);
  const sessions = useNode<CalendarNode>(rows?.length ? calendarPath(rows, cls, symbol ?? "") : null).data?.sessions;
  const on = rows ? pressed(timeframe, range, rows, all, sessions, cls) : null;
  /**
   * All's window from 0 loads every bar the sources hold (202), and the kernel
   * never clamps it, so once the load answers `range_unavailable` the window
   * goes again from the first bar it reached: `ended`, the series that load was of and the window's end. The oldest
   * bars can land after that answer, so it goes again as they do.
   */
  const series = `${symbol}|${timeframe}`;
  const shows = useRef({ series, onRange });
  shows.current = { series, onRange };
  const [ended, setEnded] = useState<{ series: string; last: number } | null>(null);
  useEffect(() => {
    if (!ended || first === undefined) return;
    if (ended.series !== series) return setEnded(null);
    const window = setVisibleRange(chart, first, ended.last);
    void verb(window.path, window.body).then((answer) => shows.current.onRange(answer.status, first));
  }, [chart, ended, first, series]);
  const frame = async (preset: Preset, last: number) => {
    const view = `${chart}/view`;
    let stop = () => {};
    if (preset === "All") {
      const timer = setTimeout(() => stop(), LOAD_WAIT_MS);
      const unhear = onFrame((event, { path, err }) => {
        if (event !== "failed" || path !== view) return;
        stop();
        if (err === "range_unavailable") setEnded({ series: shows.current.series, last });
      });
      stop = () => (clearTimeout(timer), unhear());
    }
    const window = presetPosts(chart, preset, last, all, sessions, cls)[1]!;
    const status = (await verb(window.path, window.body)).status;
    if (status !== 202) stop();
    onRange(status, (window.body as { from: number }).from);
  };
  /**
   * A preset on another timeframe, posted and waiting for its bars, all of them (a load's first frames can end before the
   * newest), and its 200: the window goes once both land, as
   * the pane frames an echoed window on the bars it holds. The timeframe shows before the kernel switches (`send`),
   * so bars the window already holds for it can land first, and a window posted then could reach the kernel before
   * the switch.
   */
  const waiting = useRef<Waiting | null>(null);
  /** The wait whose switch the kernel answered 200. */
  const [switched, setSwitched] = useState<Waiting | null>(null);
  const whole = useBarsPick(chart, (node) => node?.whole ?? false);
  useEffect(() => {
    if (!switched || waiting.current !== switched || timeframe !== switched.timeframe || rows === switched.rows || !rows?.length || !whole) return;
    waiting.current = null;
    setSwitched(null);
    void frame(switched.preset, rows.at(-1)!.t);
  }, [timeframe, rows, whole, switched]);
  const go = async (preset: Preset) => {
    setEnded(null);
    const last = rows?.at(-1)?.t;
    if (last === undefined) return;
    const to = preset === "All" && symbol ? await allOf(symbol, cls) : "M";
    if (preset === "All") setAll(to);
    const tf = presetPosts(chart, preset, last, to, sessions, cls)[0]!;
    const want = timeframeOf(preset, to);
    if (timeframe === want) return frame(preset, last);
    const wait = { preset, timeframe: want, rows };
    waiting.current = wait;
    const answer = await send(tf);
    if (waiting.current !== wait) return;
    if (answer.status !== 200) waiting.current = null;
    else setSwitched(wait);
  };
  if (!rows) return <span className="rangebar" />;
  if (collapsed)
    return (
      <Menu.Root>
        <Item render={<Menu.Trigger />} className="select rangebar-menu" data-eid="bottom.ranges">
          <span className="select-v">Date Range</span>
          <Updown />
        </Item>
        <MenuPop side="top" className="ranges-menu" data-eid="bottom.ranges.menu">
          {PRESETS.map(({ id }) => (
            <Menu.Item key={id} className="tb-item" data-eid={`bottom.ranges.${id}`} onClick={() => void go(id)}>
              <span className="tb-label">{TIPS[id]}</span>
            </Menu.Item>
          ))}
          <div className="tb-gap">
            <Menu.Separator className="tb-sep" />
          </div>
          <Menu.Item className="tb-item" data-eid="bottom.ranges.goto" onClick={onGoTo}>
            <span className="tb-label">Go to…</span>
            <span className="tb-kb">{keyLabel("goTo")}</span>
          </Menu.Item>
        </MenuPop>
      </Menu.Root>
    );
  return (
    <div className="rangebar" data-eid={eid} role="group" aria-label="Date range">
      {PRESETS.map(({ id }) => (
        <Item key={id} className="foot" data-eid={`${eid}.${id}`} data-on={on === id} aria-pressed={on === id} data-tip={TIPS[id]} data-tip-side="top" onClick={() => void go(id)}>
          <span>{id}</span>
        </Item>
      ))}
    </div>
  );
}
