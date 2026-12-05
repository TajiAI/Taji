// The Alerts panel over the desk's watches, its two tabs: Alerts (+, Search, Sort, More, the list, a row's
// hover acts, tooltip and right-click menu) and Log (Clear log, Mark all as read, Options with Download log as CSV, the
// fires by day). Every act posts what the agent's tools post (`list.ts`); the view's picks
// are kept by the kernel (`ui/settings`).
import { ContextMenu } from "@base-ui/react/context-menu";
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import {
  ArrowDownNarrowWide,
  ArrowUpNarrowWide,
  BrushCleaning,
  Check,
  CheckCheck,
  ChevronUp,
  CirclePause,
  CirclePlay,
  Copy,
  Download,
  Ellipsis,
  Plus,
  Search,
  Settings,
  Trash2,
  X,
  type LucideIcon,
} from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cloneAlerts, pauseAlert, removeAlert } from "../acts";
import { setSymbol, type DockProps, useDisplayTz, useNode } from "@taji/plugin";
import { openAlert } from "../AlertDialog";
import { levelWords, STOPPED } from "../alerts";
import { conditionWords, plotsOf, plotTitle, watchMessage, type Watch, badge, unread } from "@taji/kit/chart/alerts";
import { openSettings } from "../ChartSettings";
import { Item, Sep } from "@taji/kit/chart/ctxmenu";
import { useFocused } from "../focus";
import { useListing } from "../listing";
import { download } from "@taji/kit/desk/listfile";
import { textOf } from "@taji/kit/state/item";
import Logo from "@taji/kit/ui/Logo";
import { clearLog, cloneRefusal, csvName, deleteInactive, eventsOf, inactive, keepPrefs, listed, logCsv, logged, logOf, markAllRead, markRead, narrowed, NO_WATCHLIST, pauseAll, PREFS, readPrefs, restart, restartInactive, shown, SORTS, ticked, typeCount, TYPES, type Focus, type Prefs, type Sort, type Types } from "./list";
import "./alerts.css";
import Float from "@taji/kit/ui/Float";
import { focusShows, inside } from "@taji/kit/shell/Tip";
import { Unserved } from "@taji/plugin";
import { send as sendPost, type Post } from "@taji/plugin/window";
import Act from "@taji/kit/ui/Act";

const send = (...posts: Post[]) => posts.forEach((post) => void sendPost(post));
const GLYPH = { size: 24, strokeWidth: 1.5, absoluteStrokeWidth: true };
const ACT = { size: 18, strokeWidth: 1.5 };

/** The Edit alert dialog on `watch`, at its own price's digits. */
function edit(deskId: string, watch: Watch) {
  const digits = Math.max(2, String(typeof watch.price === "number" ? watch.price : (watch.spot ?? 0)).split(".")[1]?.length ?? 0);
  openAlert({ deskId, symbol: watch.symbol, price: typeof watch.price === "number" ? watch.price : (watch.spot ?? 0), digits, step: 10 ** -digits, watch });
}

/** A row's Restart: the alert re-armed as it stands; an expired one opens Edit, which takes its new expiry. */
function restartOne(deskId: string, watch: Watch) {
  if (watch.state === "expired") edit(deskId, watch);
  else send(restart(deskId, watch));
}

/** The date and time: `Tue 30 Sep '26  15:45:00`. */
function stamp(utc: number, zone: string): string {
  const parts = Object.fromEntries(
    new Intl.DateTimeFormat("en-US", { timeZone: zone, weekday: "short", day: "2-digit", month: "short", year: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" })
      .formatToParts(utc * 1000)
      .map((part) => [part.type, part.value]),
  );
  return `${parts.weekday} ${parts.day} ${parts.month} '${parts.year}  ${parts.hour}:${parts.minute}:${parts.second}`;
}
const clock = (utc: number, zone: string) => new Intl.DateTimeFormat("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(utc * 1000);

/** An alert the window was asked to show (an import page's ref): the panel opens its Alerts tab on that row, lit and
 *  scrolled to, shown even where a filter would hide it, until a row is clicked. Unclaimed, it lapses after `WANT_MS`,
 *  as a drawing's does (`wantSelected`), so a panel opened later never lights it. */
const WANT_MS = 5000;
let wanted: string | null = null;
let lapse: ReturnType<typeof setTimeout> | undefined;
const wanting = new Set<() => void>();
export function wantAlert(id: string | null): void {
  clearTimeout(lapse);
  if (id !== null) lapse = setTimeout(() => wantAlert(null), WANT_MS);
  if (wanted === id) return;
  wanted = id;
  for (const wake of wanting) wake();
}
const onWantedAlert = (wake: () => void) => {
  wanting.add(wake);
  return () => wanting.delete(wake);
};
const useWantedAlert = () =>
  useSyncExternalStore(
    onWantedAlert,
    () => wanted,
  );

export default function AlertsPanel({ deskId, chart }: DockProps) {
  const watchesRead = useNode<Watch[]>(deskId ? `desk/${deskId}/watches` : null);
  const watches = watchesRead.data;
  const view = useNode<{ symbol: string | null; timeframe?: string | null }>(chart ? `${chart}/view` : null).data;
  const focus: Focus = { symbol: view?.symbol ?? null, interval: view?.timeframe ?? null };
  const [tab, setTab] = useState<"alerts" | "log">("alerts");
  const asked = useWantedAlert();
  const [lit, setLit] = useState(asked);
  useEffect(() => {
    if (asked === null) return;
    setLit(asked);
    setTab("alerts");
    wantAlert(null);
  }, [asked]);
  const [prefs, setPrefs] = useState(readPrefs);
  const keep = (next: Prefs) => {
    setPrefs(next);
    keepPrefs(next);
  };
  const fires = unread(watches ?? []);
  const show = (to: string) => {
    if (!chart || to === focus.symbol) return;
    void send(setSymbol(chart, to));
  };
  return (
    <Tabs.Root className="ot ap" data-eid="alertspanel" value={tab} onValueChange={(next: "alerts" | "log") => setTab(next)}>
      <div className="ot-head">
        <Tabs.List className="ot-switch" aria-label="Alerts and log" activateOnFocus>
          <Tabs.Tab value="alerts" className="ot-tab" data-eid="alertspanel.tab.alerts">
            Alerts
          </Tabs.Tab>
          <Tabs.Tab value="log" className="ot-tab ap-logtab" data-eid="alertspanel.tab.log">
            <span className="ap-logword">Log</span>
            {fires > 0 && (
              <span className="ap-badge" data-eid="alertspanel.tab.badge" aria-hidden="true">
                {badge(fires)}
              </span>
            )}
          </Tabs.Tab>
        </Tabs.List>
      </div>
      {deskId &&
        watches &&
        (tab === "alerts" ? (
          <AlertsTab deskId={deskId} chart={chart} watches={watches} focus={focus} prefs={prefs} keep={keep} show={show} lit={lit} onUnlit={() => setLit(null)} />
        ) : (
          <LogTab deskId={deskId} chart={chart} watches={watches} focus={focus} prefs={prefs} keep={keep} show={show} />
        ))}
      {deskId && !watches && watchesRead.error && <Unserved label="This desk's alerts" error={watchesRead.error} eid="alertspanel.refused" />}
    </Tabs.Root>
  );
}

type TabProps = { deskId: string; chart: string | null; watches: Watch[]; focus: Focus; prefs: Prefs; keep: (next: Prefs) => void; show: (symbol: string) => void };

/** A 38px header button. */
function Btn({ eid, label, icon: Icon, onClick, pressed, disabled }: { eid: string; label: string; icon: LucideIcon; onClick: () => void; pressed?: boolean; disabled?: boolean }) {
  return (
    <button type="button" className="ap-btn" data-eid={eid} aria-label={label} data-tip={label} aria-pressed={pressed} disabled={disabled} onClick={onClick}>
      <Icon {...GLYPH} />
    </button>
  );
}

/** A menu's trigger in the header row; `count` the types ticked in it, beside it. */
function MenuBtn({ eid, label, icon: Icon, children, width, count }: { eid: string; label: string; icon: LucideIcon; children: ReactNode; width?: boolean; count?: number }) {
  return (
    <Menu.Root>
      {count ? (
        <span className="ap-ticked" data-eid={`${eid}.count`}>
          {count}
        </span>
      ) : null}
      <Menu.Trigger className="ap-btn" data-eid={eid} aria-label={label} data-tip={label}>
        <Icon {...GLYPH} />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={0} collisionPadding={6}>
          <Menu.Popup className="ctxmenu ap-menu" render={(props) => <Float {...props} />} data-wide={width || undefined} data-eid={`${eid}.menu`}>
            <div className="ctxbox ap-scroll">{children}</div>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

/** A menu section under the folding title, which is a menu row (a menu holds nothing but its items). */
function Section({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(true);
  return (
    <Menu.Group aria-label={name}>
      <Menu.Item className="ap-head" data-slim aria-expanded={open} closeOnClick={false} onClick={() => setOpen(!open)}>
        {name}
        <ChevronUp size={16} strokeWidth={1.5} />
      </Menu.Item>
      {open && children}
    </Menu.Group>
  );
}

function CheckRow({ label, on, onChange, n, disabled, why }: { label: string; on: boolean; onChange: (on: boolean) => void; n?: number; disabled?: boolean; why?: string }) {
  return (
    <Menu.CheckboxItem className="ctx" checked={on} closeOnClick={false} disabled={disabled} data-tip={why} onCheckedChange={onChange}>
      <span className="ic">
        <span className="ap-box" data-on={on || undefined}>
          {on && <Check size={14} strokeWidth={2.5} />}
        </span>
      </span>
      <span className="lb">{label}</span>
      {n !== undefined && <span className="ap-n">{n}</span>}
    </Menu.CheckboxItem>
  );
}

/** Show alerts / events by type: Price and Technicals ticked to include, Watchlist disabled; `counts` beside each. */
function TypeRows({ types, onChange, counts }: { types: Types; onChange: (types: Types) => void; counts?: Record<keyof Types, number> }) {
  return (
    <>
      {TYPES.map(([id, label]) => (
        <CheckRow key={id} label={label} on={types[id]} n={counts?.[id]} onChange={(on) => onChange({ ...types, [id]: on })} />
      ))}
      <CheckRow label="Watchlist" on={false} n={counts ? 0 : undefined} disabled why={NO_WATCHLIST} onChange={() => undefined} />
    </>
  );
}

/** A menu row's glyph at the 1.5 stroke. */
const glyph = (Icon: LucideIcon) => () => <Icon size={20} strokeWidth={1.5} />;

/** The bulk acts, More's first rows and the row menu's last. */
function Bulk({ deskId, watches, icons }: { deskId: string; watches: Watch[]; icons: boolean }) {
  return (
    <>
      <Item icon={icons ? glyph(CirclePlay) : undefined} onClick={() => send(...restartInactive(deskId, watches))}>
        Restart all inactive
      </Item>
      <Item icon={icons ? glyph(CirclePause) : undefined} onClick={() => send(...pauseAll(deskId, watches))}>
        Pause all
      </Item>
      <Item icon={icons ? glyph(Trash2) : undefined} onClick={() => send(...deleteInactive(deskId, watches))}>
        Remove all inactive
      </Item>
    </>
  );
}

const sortWords = (sort: Sort) => {
  const label = SORTS.find(([id]) => id === sort)![1];
  return `Sorted by ${label.charAt(0).toLowerCase()}${label.slice(1)}`;
};

function AlertsTab({ deskId, chart, watches, focus, prefs, keep, show, lit, onUnlit }: TabProps & { lit: string | null; onUnlit: () => void }) {
  const focused = useFocused();
  const [finding, setFinding] = useState(false);
  const [text, setText] = useState("");
  const [menuFor, setMenuFor] = useState<Watch | null>(null);
  const [tip, setTip] = useState<{ watch: Watch; top: number; right: number } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const list = listed(watches, prefs, focus, finding ? text : "", lit);
  const unfiltered = { ...prefs, symbol: false, interval: false, types: PREFS.types };
  const count = (pick: Prefs["show"]) => shown(watches, { ...unfiltered, show: pick }, focus, "").length;
  const fields = prefs.fields;

  return (
    <>
      <div className="ap-sub" data-eid="alertspanel.sub">
        <Btn eid="alertspanel.create" label="Create alert" icon={Plus} disabled={!focused} onClick={() => focused?.alert()} />
        <span className="ap-fill" />
        <Btn
          eid="alertspanel.search"
          label="Search"
          icon={Search}
          pressed={finding}
          onClick={() => {
            setFinding(!finding);
            setText("");
          }}
        />
        <MenuBtn eid="alertspanel.sort" label={sortWords(prefs.sort)} icon={prefs.sort.endsWith("desc") ? ArrowDownNarrowWide : ArrowUpNarrowWide} width>
          <Menu.RadioGroup value={prefs.sort} onValueChange={(sort) => keep({ ...prefs, sort: sort as Sort })}>
            {SORTS.map(([id, label], at) => (
              <Fragment key={id}>
                {at > 0 && at % 2 === 0 && <Sep />}
                <Menu.RadioItem className="ctx ap-pick" value={id} closeOnClick>
                  <span className="ic">{id.endsWith("desc") ? <ArrowDownNarrowWide size={20} strokeWidth={1.5} /> : <ArrowUpNarrowWide size={20} strokeWidth={1.5} />}</span>
                  <span className="lb">{label}</span>
                </Menu.RadioItem>
              </Fragment>
            ))}
          </Menu.RadioGroup>
        </MenuBtn>
        <MenuBtn eid="alertspanel.more" label="More" icon={Ellipsis} width>
          <Bulk deskId={deskId} watches={watches} icons />
          <Sep />
          <Section name="Show alerts">
            <Menu.RadioGroup value={prefs.show} onValueChange={(pick) => keep({ ...prefs, show: pick as Prefs["show"] })}>
              {(
                [
                  ["all", "All"],
                  ["active", "Active only"],
                  ["inactive", "Inactive only"],
                ] as const
              ).map(([id, label]) => (
                <Menu.RadioItem key={id} className="ctx" value={id} closeOnClick={false}>
                  <span className="ic">
                    <span className="ap-radio" data-on={prefs.show === id || undefined} />
                  </span>
                  <span className="lb">{label}</span>{" "}
                  <span className="ap-n">{count(id)}</span>
                </Menu.RadioItem>
              ))}
            </Menu.RadioGroup>
          </Section>
          <Sep />
          <Section name="Filter alerts">
            <CheckRow label="Current symbol" on={prefs.symbol} onChange={(on) => keep({ ...prefs, symbol: on })} />
            <CheckRow label="Current time interval" on={prefs.interval} onChange={(on) => keep({ ...prefs, interval: on })} />
          </Section>
          <Sep />
          <Section name="Show alerts by type">
            <TypeRows types={prefs.types} counts={{ price: typeCount(watches, "price"), technicals: typeCount(watches, "technicals") }} onChange={(types) => keep({ ...prefs, types })} />
          </Section>
          <Sep />
          <Section name="Customize list">
            {(
              [
                ["name", "Name"],
                ["message", "Message"],
                ["logo", "Instrument logo"],
                ["last", "Last triggered"],
              ] as const
            ).map(([id, label]) => (
              <CheckRow key={id} label={label} on={fields[id]} onChange={(on) => keep({ ...prefs, fields: { ...fields, [id]: on } })} />
            ))}
          </Section>
          <Sep />
          {/* Taji's alert settings are Chart Settings' Alerts tab. */}
          <Item icon={glyph(Settings)} disabled={!chart} onClick={() => chart && openSettings(chart, "alerts")}>
            Alerts settings…
          </Item>
        </MenuBtn>
      </div>
      {finding && (
        <>
          <div className="ap-find" data-eid="alertspanel.find">
            <label className="ap-field">
              <Search size={18} strokeWidth={1.5} />
              <input
                data-eid="alertspanel.find.input"
                placeholder="Search"
                aria-label="Search alerts"
                autoFocus
                value={text}
                onChange={(event) => setText(event.target.value)}
                onKeyDown={(event) => event.key === "Escape" && (setFinding(false), setText(""))}
              />
              {text && (
                <button type="button" className="ap-reset" aria-label="Clear" data-tip="Clear" onClick={() => setText("")}>
                  <X size={18} strokeWidth={1.5} />
                </button>
              )}
            </label>
          </div>
          {list.length > 0 && (
            <div className="ap-count" data-eid="alertspanel.count">
              {list.length === 1 ? "1 alert" : `${list.length} alerts`}
            </div>
          )}
        </>
      )}
      {list.length === 0 ? (
        <Empty
          {...(watches.length === 0
            ? { words: ["Alerts notify you instantly when your conditions are met. Create one to get started."], act: ["Create alert", () => focused?.alert()] }
            : finding && text.trim()
              ? { words: [`No alerts found for "${text.trim()}".`, "Try searching for something else."] }
              : narrowed(prefs) && shown(watches, { ...unfiltered, show: prefs.show }, focus, "").length > 0
                ? {
                    // The words for Current symbol, and Taji's own for the type and interval filters.
                    words: [prefs.symbol && focus.symbol ? `You don't have alerts for ${textOf(focus.symbol)}.` : "You don't have alerts that match these filters.", "Try resetting the filters to see all your alerts."],
                    act: ["Reset filters", () => keep({ ...unfiltered, show: "all" })],
                  }
                : { words: [`You don't have any ${prefs.show === "active" ? "active" : "inactive"} alerts right now.`], act: ["Show me", () => keep({ ...prefs, show: "all" })] })}
        />
      ) : (
        <ContextMenu.Root>
          <ContextMenu.Trigger className="ap-list" role="list">
            {list.map((watch) => (
              <Row
                key={watch.id}
                deskId={deskId}
                watch={watch}
                fields={fields}
                lit={watch.id === lit}
                described={tip?.watch.id === watch.id}
                onClick={() => {
                  onUnlit();
                  show(watch.symbol);
                }}
                onMenu={() => setMenuFor(watch)}
                onTip={(at) => {
                  clearTimeout(timer.current);
                  setTip(null);
                  if (at) timer.current = setTimeout(() => setTip({ watch, ...at }), 400);
                }}
              />
            ))}
          </ContextMenu.Trigger>
          <ContextMenu.Portal>
            <ContextMenu.Positioner className="presets-layer">
              <ContextMenu.Popup className="ctxmenu ap-menu" render={(props) => <Float {...props} />} data-eid="alertspanel.rowmenu">
                {menuFor && (
                  <div className="ctxbox">
                    {menuFor.state === "active" ? (
                      <Item icon={glyph(CirclePause)} onClick={() => send(pauseAlert(deskId, menuFor.id))}>
                        Pause
                      </Item>
                    ) : (
                      <Item icon={glyph(CirclePlay)} onClick={() => restartOne(deskId, menuFor)}>
                        Restart
                      </Item>
                    )}
                    <Item icon={glyph(Settings)} onClick={() => edit(deskId, menuFor)}>
                      Edit…
                    </Item>
                    <Item icon={glyph(Copy)} disabled={cloneRefusal(menuFor) !== null} title={cloneRefusal(menuFor) ?? undefined} onClick={() => send(cloneAlerts(deskId, [menuFor.id]))}>
                      Clone
                    </Item>
                    <Item icon={glyph(Trash2)} onClick={() => send(removeAlert(deskId, menuFor.id))}>
                      Remove
                    </Item>
                    <Sep />
                    <Bulk deskId={deskId} watches={watches} icons={false} />
                  </div>
                )}
              </ContextMenu.Popup>
            </ContextMenu.Positioner>
          </ContextMenu.Portal>
        </ContextMenu.Root>
      )}
      {tip && createPortal(<Tip watch={tip.watch} top={tip.top} right={tip.right} />, document.body)}
    </>
  );
}

export function Row({
  deskId,
  watch,
  fields,
  lit,
  described,
  onClick,
  onMenu,
  onTip,
}: {
  deskId: string;
  watch: Watch;
  fields: Prefs["fields"];
  lit: boolean;
  /** Its tooltip shows. */
  described: boolean;
  onClick: () => void;
  onMenu: () => void;
  onTip: (at: { top: number; right: number } | null) => void;
}) {
  const zone = useDisplayTz();
  const condition = watchMessage(watch);
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (lit) row.current?.scrollIntoView({ block: "nearest" });
  }, [lit]);
  const tipAt = (el: HTMLElement) => {
    const box = el.getBoundingClientRect();
    onTip({ top: box.top + box.height / 2, right: window.innerWidth - box.left + 4 });
  };
  const act = (run: () => void) => (event: MouseEvent) => {
    event.stopPropagation();
    run();
  };
  return (
    <div
      ref={row}
      className="ap-row"
      role="listitem"
      data-eid="alertspanel.row"
      data-id={watch.id}
      data-lit={lit || undefined}
      data-state={watch.state}
      tabIndex={0}
      onClick={onClick}
      onKeyDown={(event) => {
        if (event.key === "Enter" && event.target === event.currentTarget) onClick();
        // Dismissible without moving focus (WCAG 1.4.13); the Escape goes no further while a tooltip shows.
        if (event.key === "Escape" && described) {
          event.stopPropagation();
          onTip(null);
        }
      }}
      onDoubleClick={() => edit(deskId, watch)}
      onContextMenu={onMenu}
      aria-describedby={described ? tipId(watch) : undefined}
      onPointerEnter={(event) => tipAt(event.currentTarget)}
      onPointerLeave={() => onTip(null)}
      onFocus={(event) => event.target === event.currentTarget && focusShows(document.documentElement.dataset.input, event.currentTarget.matches(":focus-visible")) && tipAt(event.currentTarget)}
      onBlur={(event) => event.target === event.currentTarget && onTip(null)}
    >
      {fields.name && watch.name && <div className="ap-name">{watch.name}</div>}
      <div className="ap-desc">{condition}</div>
      {fields.message && watch.message !== condition && <div className="ap-desc ap-msg">{watch.message}</div>}
      <div className="ap-attrs">
        <span className="ap-attr">
          {fields.logo && <Logo symbol={textOf(watch.symbol)} cls="equity" size={18} />}
          {textOf(watch.symbol)}
        </span>
        <span className="ap-attr ap-status" data-state={watch.state}>
          {watch.state === "active" ? "Active" : STOPPED[watch.state]}
        </span>
        {fields.last && watch.fired && <span className="ap-attr ap-time">{stamp(watch.fired.at_utc, zone)}</span>}
      </div>
      <div className="ap-acts">
        {inactive(watch) ? (
          <button type="button" className="ap-act" aria-label="Restart" data-tip="Restart" onClick={act(() => restartOne(deskId, watch))}>
            <CirclePlay {...ACT} />
          </button>
        ) : (
          <button type="button" className="ap-act" aria-label="Pause" data-tip="Pause" onClick={act(() => send(pauseAlert(deskId, watch.id)))}>
            <CirclePause {...ACT} />
          </button>
        )}
        <button type="button" className="ap-act" aria-label="Edit" data-tip="Edit" onClick={act(() => edit(deskId, watch))}>
          <Settings {...ACT} />
        </button>
        <button type="button" className="ap-act" aria-label="Remove" data-tip="Remove" onClick={act(() => send(removeAlert(deskId, watch.id)))}>
          <Trash2 {...ACT} />
        </button>
      </div>
    </div>
  );
}

const tipId = (watch: Watch) => `ap-tip-${watch.id}`;

/** The row tooltip, left of the panel: the name, the condition, the listing and status, created, last fired;
 *  then Taji's: a drawing's or a plot's level now, a plot source's value, and why no provider streams it or it cannot be
 *  judged. */
export function Tip({ watch, top, right }: { watch: Watch; top: number; right: number }) {
  const zone = useDisplayTz();
  const exchange = useListing(watch.symbol, "equity").exchange;
  const condition = watchMessage(watch);
  const box = useRef<HTMLDivElement>(null);
  // Placed beside its row; one past the window's foot or a side moves in, its notch held on the row, again as its words
  // change its size.
  useLayoutEffect(() => {
    const el = box.current!;
    el.style.top = `${top}px`;
    el.style.right = `${right}px`;
    const place = () => {
      el.style.translate = "";
      const { left, right: end, top: from, bottom } = el.getBoundingClientRect();
      const dy = inside(from, bottom, innerHeight);
      el.style.translate = `${inside(left, end, innerWidth)}px ${dy}px`;
      el.style.setProperty("--notch-dy", `${-dy}px`);
    };
    place();
    const sized = new ResizeObserver(place);
    sized.observe(el);
    return () => sized.disconnect();
  }, [top, right]);
  const words = conditionWords(watch);
  const level = watch.drawing || plotsOf(watch) ? levelWords(watch.level, (price) => price.toFixed(2), (utc) => stamp(utc, zone)) : null;
  const source = typeof watch.of === "object" && watch.of && watch.of_value != null ? `${plotTitle(watch.of.indicator)}: ${watch.of_value.toFixed(2)}` : null;
  return (
    <div ref={box} id={tipId(watch)} className="ap-tip" data-eid="alertspanel.tip" role="tooltip">
      {watch.name && <b>{watch.name}</b>}
      <div>
        {textOf(watch.symbol)} <span className="ap-tip-cond">{words}</span>
      </div>
      {watch.message !== condition && <div>"{watch.message}"</div>}
      <div className="ap-tip-2">
        {exchange ? `${exchange}:${textOf(watch.symbol)}` : textOf(watch.symbol)} •{" "}
        <span className="ap-status" data-state={watch.state}>
          {watch.state === "active" ? "Active" : STOPPED[watch.state]}
        </span>
      </div>
      <div className="ap-tip-2">Created: {stamp(watch.added_utc, zone)}</div>
      {watch.fired && <div className="ap-tip-2">Last triggered: {stamp(watch.fired.at_utc, zone)}</div>}
      {source && <div className="ap-tip-2" data-eid="alertspanel.tip.source">{source}</div>}
      {level && <div className="ap-tip-2">Level: {level}</div>}
      {watch.refused && <div className="ap-tip-2">{watch.refused}</div>}
      {watch.waiting && <div className="ap-tip-2">{watch.waiting}</div>}
    </div>
  );
}

function Empty({ words, act }: { words: string[]; act?: [string, () => void] }) {
  return (
    <div className="ap-empty" data-eid="alertspanel.empty">
      {words.map((one, at) => (
        <p key={at} className={at === 0 ? "ap-empty-t" : "ap-empty-s"}>
          {one}
        </p>
      ))}
      {act && (
        <Act className="ap-empty-go" onClick={act[1]}>
          {act[0]}
        </Act>
      )}
    </div>
  );
}

/** The words for a type showing no fire while another type has one. */
const NONE_OF: Record<keyof Types, string> = { price: "No price alerts triggered.", technicals: "No technical alerts triggered." };

function LogTab({ deskId, watches, focus, prefs, keep, show }: TabProps) {
  const zone = useDisplayTz();
  const log = prefs.log;
  const days = logOf(watches, log, focus, zone);
  const setLog = (next: Partial<Prefs["log"]>) => keep({ ...prefs, log: { ...log, ...next } });
  const only = TYPES.map(([id]) => id).filter((id) => log.types[id]);
  // One type ticked, nothing of it, yet a fire of another type under the same filters.
  // A row's click marks its fire read.
  const open = (watch: Watch, fire: { read: boolean; at_utc: number }) => {
    if (!fire.read) send(markRead(deskId, [watch.id], fire.at_utc));
    show(watch.symbol);
  };
  const otherType = only.length === 1 && days.length === 0 && eventsOf(logged(watches, { ...log, types: PREFS.types }, focus)).length > 0;
  return (
    <>
      <div className="ap-sub" data-eid="alertspanel.sub">
        <Btn eid="alertspanel.clear" label="Clear log" icon={BrushCleaning} onClick={() => send(clearLog(deskId))} />
        <Btn eid="alertspanel.markread" label="Mark all as read" icon={CheckCheck} onClick={() => send(markAllRead(deskId, watches, log, focus))} />
        <span className="ap-fill" />
        <MenuBtn eid="alertspanel.options" label="Options" icon={Ellipsis} width count={ticked(log.types)}>
          <Item icon={glyph(Download)} onClick={() => download(csvName(new Date(), zone), logCsv(days.flatMap((group) => group.events)))}>
            Download log as CSV
          </Item>
          <Sep />
          <Section name="Filter events">
            <CheckRow label="Current symbol" on={log.symbol} onChange={(on) => setLog({ symbol: on })} />
            <CheckRow label="Current time interval" on={log.interval} onChange={(on) => setLog({ interval: on })} />
          </Section>
          <Sep />
          <Section name="Show events by type">
            <TypeRows types={log.types} onChange={(types) => setLog({ types })} />
          </Section>
          <Sep />
          <Section name="Customize list">
            {(
              [
                ["name", "Name"],
                ["message", "Message"],
                ["logo", "Instrument logo"],
              ] as const
            ).map(([id, label]) => (
              <CheckRow key={id} label={label} on={log.fields[id]} onChange={(on) => setLog({ fields: { ...log.fields, [id]: on } })} />
            ))}
          </Section>
        </MenuBtn>
      </div>
      {days.length === 0 ? (
        otherType ? (
          <Empty words={[NONE_OF[only[0]!], "But there is a new trigger for another type."]} act={["Show me", () => setLog({ types: PREFS.types })]} />
        ) : (
          <Empty words={[log.symbol && focus.symbol ? `No triggers for ${textOf(focus.symbol)}.` : "No alerts triggered yet! You will see a list here when they do."]} />
        )
      ) : (
        <div className="ap-list">
          {days.map(({ day, events }) => (
            <div key={day} role="list" aria-label={day}>
              <div className="ap-day" data-eid="alertspanel.day">
                {day}
              </div>
              {events.map(({ watch, fire }) => (
                <div
                  key={`${watch.id}:${fire.at_utc}`}
                  className="ap-event"
                  role="listitem"
                  data-eid="alertspanel.event"
                  data-read={fire.read}
                  tabIndex={0}
                  onClick={() => open(watch, fire)}
                  onKeyDown={(event) => event.key === "Enter" && open(watch, fire)}
                >
                  {log.fields.name && watch.name && <div className="ap-name">{watch.name}</div>}
                  <div className="ap-desc">{log.fields.message ? watch.message : watchMessage(watch)}</div>
                  <div className="ap-attrs">
                    <span className="ap-attr">
                      {log.fields.logo && <Logo symbol={textOf(watch.symbol)} cls="equity" size={18} />}
                      {textOf(watch.symbol)}
                    </span>
                    {fire.muted && <span className="ap-attr ap-muted">muted by schedule</span>}
                    <span className="ap-attr ap-time">{clock(fire.at_utc, zone)}</span>
                  </div>
                </div>
              ))}
            </div>
          ))}
        </div>
      )}
    </>
  );
}
