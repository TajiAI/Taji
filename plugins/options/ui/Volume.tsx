// The pane's Volume mode off `read/options/surface`'s `volume`, today's per strike and
// expiry: the toolbar (underlying, Heatmap | By expiration | By strike, the interval, Display, strikes, Snapshot and
// Maximize chart), the heatmap (strikes × expiries, Calls | Puts tinted by volume), By strike's bars for one expiry and
// By expiration's grouped bars, each with its hover. The interval reaches back a week to all; no provider
// serves volume by strike over time, so Taji's is today's and the menu says why.
import { Tabs } from "@base-ui/react/tabs";
import { Camera, Maximize2 } from "lucide-react";
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { NOT_YET } from "@taji/kit/financials/reasons";
import { textOf } from "@taji/kit/state/item";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import { Filter, Title } from "./Filters";
import { aroundName, DASH, shortDate, strikeText, today } from "./model";
import { Underlying } from "./parts";
import { around, columnsOf, DISPLAYS, heat, rowKey, seriesKey, seriesOf, seriesText, ticks, valueOf, volumeText, type Column, type Display, type Series } from "./surface";
import { surfacePath, type VolumeRow } from "@taji/kit/options/surface";
import { Frame, Said, useBox, useSurface } from "./Volatility";

type View = "heatmap" | "expiry" | "strike";
const VIEWS: { id: View; name: string }[] = [
  { id: "heatmap", name: "Heatmap" },
  { id: "expiry", name: "By expiration" },
  { id: "strike", name: "By strike" },
];
const STRIKES: { n: number | null; name: string; label: string }[] = [
  ...[10, 20, 30].map((n) => ({ n, name: aroundName(n), label: `±${n} strikes` })),
  { n: null, name: "All strikes", label: "All strikes" },
];
export const NO_HISTORY = "Volume history: no provider serves it by strike";
const HUE: Record<Column["id"], string> = { calls: "var(--up)", puts: "var(--down)", sum: "var(--accent)" };
const AXIS = 70;
const ROW = 41;
const YEAR = today().slice(0, 4);

/** A Dropdown whose face is the pick's short label. */
function ShortDropdown<T extends string | number | null>({ eid, caption, value, items, onPick }: { eid: string; caption: string; value: T; items: { id: T; name: string; label?: string }[]; onPick: (id: T) => void }) {
  const on = items.find((one) => one.id === value)!;
  return (
    <Dropdown
      eid={`options.volume.${eid}`}
      listEid={`options.pop.volume.${eid}`}
      caption={caption}
      label={caption}
      value={String(value)}
      face={on.label ?? on.name}
      options={items.map((one) => ({ value: String(one.id), label: one.name }))}
      onValueChange={(picked) => onPick(items.find((one) => String(one.id) === picked)!.id)}
    />
  );
}

const dateText = (d: string) => shortDate(d, YEAR);

/** By strike's one expiry, a Specific dates pick. */
function ExpiryOne({ series, value, onPick }: { series: Series[]; value: Series; onPick: (key: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <Filter eid="volume.expiry" label="Specific dates" value={seriesText(value, series, dateText)} open={open} onOpen={setOpen}>
      <Title>Expiration</Title>
      <div className="ox-items ox-list">
        {series.map((one) => (
          <button key={one.key} type="button" aria-current={one.key === value.key || undefined} className="ox-item" onClick={() => (onPick(one.key), setOpen(false))}>
            {seriesText(one, series, dateText)}
          </button>
        ))}
      </div>
    </Filter>
  );
}

function Heatmap({ rows, series, strikes, columns, spot }: { rows: Map<string, VolumeRow>; series: Series[]; strikes: number[]; columns: Column[]; spot: number }) {
  const most = useMemo(() => Math.max(1, ...series.flatMap((e) => strikes.flatMap((k) => columns.map((c) => valueOf(rows.get(rowKey(e.key, k)), c.id) ?? 0)))), [rows, series, strikes, columns]);
  const scroller = useRef<HTMLDivElement | null>(null);
  const { ref: region, ...scrolls } = useScrollRegion<HTMLDivElement>("Volume by strike and expiration");
  const heated = useCallback((node: HTMLDivElement | null) => ((scroller.current = node), region(node)), [region]);
  // Only the rows in view are drawn: SPY's every strike and expiry is about 30,000 cells.
  const { h: viewH } = useBox(scroller);
  const [top, setTop] = useState(0);
  const first = Math.max(0, Math.floor(top / ROW) - 4);
  const last = Math.min(strikes.length, Math.ceil((top + viewH) / ROW) + 4);
  // Open on spot's row, near the money, and again whenever the strikes shown change (±10 to
  // All); a refresh of the same strikes, a new array, leaves the scroll where it is.
  const held = useRef(strikes);
  if (held.current.length !== strikes.length || held.current.some((k, i) => k !== strikes[i])) held.current = strikes;
  const shown = held.current;
  useLayoutEffect(() => {
    const el = scroller.current;
    const at = shown.findIndex((k) => k >= spot);
    if (el && at > 0) el.scrollTop = Math.max(0, at * ROW - (el.clientHeight - 2 * ROW) / 2);
  }, [shown]);
  const cellW = 75;
  return (
    <div className="vx-heat" data-eid="options.volume.heatmap" ref={heated} {...scrolls} onScroll={(event) => setTop(event.currentTarget.scrollTop)}>
      <div className="vx-table" style={{ width: 84 + series.length * columns.length * cellW }}>
        <div className="vx-hrow vx-h1">
          <div className="vx-k" />
          {series.map((e) => (
            <div key={e.key} className="vx-hcell" style={{ width: columns.length * cellW }}>
              {seriesText(e, series, dateText)}
            </div>
          ))}
        </div>
        <div className="vx-hrow vx-h2">
          <div className="vx-k">Strikes</div>
          {series.flatMap((e) =>
            columns.map((c) => (
              <div key={`${e.key}${c.id}`} className="vx-hcell" data-eid="options.volume.sub" style={{ width: cellW }}>
                {c.name}
              </div>
            )),
          )}
        </div>
        <div style={{ height: first * ROW }} />
        {strikes.slice(first, last).map((k) => (
          <div key={k} className="vx-row">
            <div className="vx-k">{strikeText(k)}</div>
            {series.flatMap((e) =>
              columns.map((c) => {
                const v = valueOf(rows.get(rowKey(e.key, k)), c.id);
                const a = v === null || v === 0 ? 0 : heat(v, most);
                return (
                  <div
                    key={`${e.key}${c.id}`}
                    className={`vx-cell${v === null ? " none" : ""}${a === 1 ? " most" : ""}`}
                    data-eid="options.volume.cell"
                    data-expiry={e.expiry}
                    data-root={e.root}
                    data-strike={String(k)}
                    data-side={c.id}
                    style={{ width: cellW, "--heat": a } as CSSProperties}
                  >
                    {v === null ? DASH : volumeText(v)}
                  </div>
                );
              }),
            )}
          </div>
        ))}
        <div style={{ height: (strikes.length - last) * ROW }} />
      </div>
    </div>
  );
}

/** Bars per category (a strike, an expiry), a bar per column side by side; spot dashed at its fractional place. */
function Bars({ eid, label, groups, columns, spot }: { eid: string; label: string; groups: { key: string; label: string; values: (number | null)[] }[]; columns: Column[]; spot: number | null }) {
  const box = useRef<HTMLDivElement>(null);
  const { w, h: boxH } = useBox(box);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const h = Math.max(120, boxH - 40);
  const plotW = w - AXIS;
  const slot = plotW / Math.max(1, groups.length);
  const ys = ticks(0, Math.max(1, ...groups.flatMap((g) => g.values.map((v) => v ?? 0))), 8);
  const top = ys.at(-1)!;
  const py = (v: number) => 8 + (1 - v / top) * (h - 8);
  const bar = Math.max(1, Math.min(10, (slot * 0.7) / columns.length));
  // A label every so many slots, its words clear of the next (about 7px a character at 12px).
  const every = Math.max(1, Math.ceil((7 * Math.max(...groups.map((g) => g.label.length)) + 16) / slot));
  const near = at && Math.min(groups.length - 1, Math.max(0, Math.floor(at.x / slot)));
  return (
    <div className="vx-bars" ref={box}>
      {w > 0 && (
        <Frame
          eid={eid}
          label={label}
          w={w}
          h={h}
          ys={ys.slice(1).map((v) => ({ at: py(v), v }))}
          yText={volumeText}
          xs={groups.flatMap((g, i) => (i % every ? [] : [{ at: (i + 0.5) * slot, label: g.label }]))}
          tip={
            near === null
              ? null
              : {
                  x: (near + 0.5) * slot,
                  y: at!.y,
                  body: (
                    <div data-eid="options.volume.tip">
                      {columns.map((c, j) => (
                        <div key={c.id} className="ox-tip-row">
                          <i style={{ background: HUE[c.id] }} />
                          <span>{c.id === "sum" ? "Calls and puts" : c.name}</span>
                          <b>{volumeText(groups[near]!.values[j] ?? null)}</b>
                        </div>
                      ))}
                      <div className="vx-tip-at">{groups[near]!.label}</div>
                    </div>
                  ),
                }
          }
          onMove={(x, y) => setAt(x === null ? null : { x, y })}
        >
          {near !== null && <rect className="vx-lit" x={near * slot} y={0} width={slot} height={h} />}
          {groups.flatMap((g, i) =>
            g.values.map((v, j) =>
              v === null || v === 0 ? null : <rect key={`${g.key}${j}`} className="vx-bar" x={(i + 0.5) * slot - (columns.length * bar) / 2 + j * bar} y={py(v)} width={Math.max(1, bar - 1)} height={h - py(v)} rx={Math.min(2, bar / 3)} fill={HUE[columns[j]!.id]} />,
            ),
          )}
          {spot !== null && <line className="vx-spot" x1={spot * slot} x2={spot * slot} y1={0} y2={h} />}
          <line className="vx-base" x1={0} x2={plotW} y1={h} y2={h} />
        </Frame>
      )}
    </div>
  );
}

export default function Volume({ chart, underlying: item, onUnderlying }: { chart: string | null; underlying: string; onUnderlying: (item: string) => void }) {
  const underlying = textOf(item);
  const [view, setView] = useState<View>("heatmap");
  const [display, setDisplay] = useState<Display>("both");
  const [count, setCount] = useState<number | null>(null);
  // By expiration sums every strike, so it reads them all; the strike views ask the kernel for the ± count alone.
  const { answer, error } = useSurface(item, surfacePath(item, [], view === "expiry" ? null : count));
  const [expiry, setExpiry] = useState<string | null>(null);

  const volume = answer?.volume;
  const spot = Number(answer?.spot ?? NaN);
  // Memoised on the answer: the heatmap's scroll re-renders this per frame, and SPY's rows are thousands.
  const { series, allStrikes, rows } = useMemo(() => {
    const all = volume ?? [];
    return {
      series: seriesOf(all),
      allStrikes: [...new Set(all.map((one) => Number(one.strike)))].sort((a, b) => a - b),
      rows: new Map(all.map((one) => [rowKey(seriesKey(one.expiry, one.root), Number(one.strike)), one])),
    };
  }, [volume]);
  const strikes = useMemo(() => around(allStrikes, spot, count), [allStrikes, spot, count]);
  const columns = useMemo(() => columnsOf(display), [display]);
  const one = series.find((s) => s.key === expiry) ?? series[0] ?? null;
  // Spot's place among the strikes, as a fraction of their slots.
  const spotAt = (() => {
    const i = strikes.findIndex((k) => k >= spot);
    if (i <= 0) return null;
    const [a, b] = [strikes[i - 1]!, strikes[i]!];
    return i - 0.5 + (spot - a) / (b - a);
  })();

  return (
    <Tabs.Root className="vx-volume" data-eid="options.volume" value={view} onValueChange={(next: View) => setView(next)}>
      <div className="vx-bar-row">
        <Underlying chart={chart} underlying={item} onUnderlying={onUnderlying} />
        <Tabs.List className="vx-tabs" aria-label="Volume view" activateOnFocus>
          {VIEWS.map((one) => (
            <Tabs.Tab key={one.id} value={one.id} className="vx-tab" data-eid={`options.volume.view.${one.id}`}>
              {one.name}
            </Tabs.Tab>
          ))}
        </Tabs.List>
        {view === "strike" && one !== null ? (
          <ExpiryOne series={series} value={one} onPick={setExpiry} />
        ) : (
          <button type="button" className="select ox-filter" data-eid="options.volume.interval" disabled data-tip={NO_HISTORY}>
            <span className="select-v">Today</span>
            <Updown />
          </button>
        )}
        <ShortDropdown eid="display" caption="Display" value={display} items={DISPLAYS} onPick={setDisplay} />
        {view !== "expiry" && <ShortDropdown eid="strikes" caption="Strikes" value={count} items={STRIKES.map((s) => ({ id: s.n, name: s.name, label: s.label }))} onPick={setCount} />}
        <button type="button" className="ox-btn" aria-label="Take a snapshot" data-eid="options.volume.snapshot" data-tip={NOT_YET} disabled>
          <Camera size={16} strokeWidth={1.75} />
        </button>
        <button type="button" className="ox-btn" aria-label="Maximize chart" data-eid="options.volume.maximize" data-tip={NOT_YET} disabled>
          <Maximize2 size={16} strokeWidth={1.75} />
        </button>
      </div>
      <Said answer={answer} error={error} />
      {answer && !error && (series.length === 0 ? (
        <p className="ox-said">No volume for {underlying} today</p>
      ) : view === "heatmap" ? (
        <Heatmap rows={rows} series={series} strikes={strikes} columns={columns} spot={spot} />
      ) : view === "strike" ? (
        <Bars eid="options.volume.strike" label="Volume by strike" groups={strikes.map((k) => ({ key: String(k), label: strikeText(k), values: columns.map((c) => valueOf(one ? rows.get(rowKey(one.key, k)) : undefined, c.id)) }))} columns={columns} spot={spotAt} />
      ) : (
        <Bars
          eid="options.volume.expiry"
          label="Volume by expiry"
          groups={series.map((e) => ({
            key: e.key,
            label: seriesText(e, series, dateText),
            values: columns.map((c) => {
              const all = allStrikes.map((k) => valueOf(rows.get(rowKey(e.key, k)), c.id)).filter((v): v is number => v !== null);
              return all.length ? all.reduce((s, v) => s + v, 0) : null;
            }),
          }))}
          columns={columns}
          spot={null}
        />
      ))}
    </Tabs.Root>
  );
}
