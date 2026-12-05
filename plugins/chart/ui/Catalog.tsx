// The Indicators dialog behind the toolbar's Indicators and `/`: a
// search over the Desk's `catalog`, a nav of Favorites (starred here, kept on
// this device), My scripts (the Desk's customs) and Technicals, its Indicators
// A–Z and its Profiles. A pick binds it at its defaults and the dialog stays
// open, as it does; one with `confirm` inputs closes it and is
// picked on the chart first (`pick.ts`). The volume profile is the window's own row: it
// reads the visible range, so it is the pane's `view.profile`, not a kernel series. A plugin layer's row, and an indicator
// row that carries `readiness`, says what it needs on the chart's class: plugin rows ready first, then those a link
// readies, each with its Link, then the ones not for the class in a folded last group; an indicator row keeps its place.
import { Dialog } from "@base-ui/react/dialog";
import { Tabs } from "@base-ui/react/tabs";
import { ChartLine, ChevronRight, FileCode, Search, Star } from "lucide-react";
import { useEffect, useId, useState, useSyncExternalStore, type ReactElement } from "react";
import { keep, setting, useNode, verb, setView, type LinkNode } from "@taji/plugin";
import { openLink, openView } from "@taji/plugin/window";
import Act from "@taji/kit/ui/Act";
import { classOf } from "@taji/kit/state/item";
import { linkForm, needLine, notFor, notForGroup, readyOn, turnedOff, type Need, type Readiness, type State } from "@taji/kit/connections/readiness";
import Float from "@taji/kit/ui/Float";
import { useScoped } from "@taji/kit/ui/scoped";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { addIndicator } from "./acts";
import { acted } from "@taji/kit/chart/perf";
import { Head } from "@taji/kit/chart/Sheet";
import { startPick } from "./pick";
import { pluginOf } from "./layers";
import "@taji/kit/chart/sheet.css";
import { enter } from "@taji/kit/shell/keys";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

/** One `GET /read/desk/<id>/catalog` row (`wire/mod.rs`): a built-in, or a custom under `MINE`. */
export type CatalogRow = {
  definition: string;
  name: string;
  /** The list's word; `name` is the kernel's. */
  title: string;
  /** The legend's name for it (`BB`). */
  short: string;
  description: string;
  category: string;
  defaults: Record<string, unknown>;
  schema: {
    properties?: Record<string, { type?: string | string[]; enum?: string[]; minimum?: number; maximum?: number; format?: string; default?: unknown }>;
  } | null;
  /** Each output's served look, in output order; a script's `marker` is its own kind. */
  plots?: { name: string; title: string; kind: string; color: string; colors?: string[] }[];
  /** What a plugin layer, or an indicator that declares `needs`, misses per class. */
  readiness?: Readiness;
};

/** A custom's category, the section for one's own scripts. */
export const MINE = "My scripts";

export const PROFILE: CatalogRow = {
  definition: "",
  name: "Volume Profile",
  title: "Volume Profile",
  short: "Volume Profile",
  description: "Visible-range volume profile: POC and value area",
  category: "Volume",
  defaults: {},
  schema: null,
};

const STARS = "taji.indicators.favorites";
/** The strings of what storage held; a wrong shape stars nothing. */
export const starsOf = (held: unknown): string[] => (Array.isArray(held) ? held.filter((one): one is string => typeof one === "string") : []);
// One list for the dialog and the toolbar's Favorite indicators menu, which updates as a star is clicked.
let stars: string[] | null = null;
const now = () => (stars ??= starsOf(setting<unknown>(STARS, [])));
const heard = new Set<() => void>();
const hear = (one: () => void) => (heard.add(one), () => void heard.delete(one));
export const useStars = () => useSyncExternalStore(hear, now, now);
function setStars(next: string[]) {
  stars = next;
  keep(STARS, next);
  heard.forEach((one) => one());
}

type Section = "favorites" | "mine" | "technicals";
type Pill = "indicators" | "profiles";
type Group = { name: string; rows: CatalogRow[] };

const byTitle = (a: CatalogRow, b: CatalogRow) => a.title.localeCompare(b.title);

/** `rows` under a head per catalog category, both in title order. */
export function grouped(rows: CatalogRow[]): Group[] {
  const groups = Map.groupBy(rows.toSorted(byTitle), (row) => row.category);
  return [...groups].sort(([a], [b]) => a.localeCompare(b)).map(([name, rows]) => ({ name, rows }));
}

/** A search's matches, the volume profile's row among them, by category; no words match every row. */
export function matched(rows: CatalogRow[], query: string): Group[] {
  const words = query.trim().toLowerCase();
  return grouped([...rows, PROFILE].filter((row) => row.title.toLowerCase().includes(words) || row.name.toLowerCase().includes(words) || row.description.toLowerCase().includes(words)));
}

/** What the list holds: a search's matches by category, else the section's rows A–Z under the Script name. */
export function listed(rows: CatalogRow[], query: string, section: Section, pill: Pill, stars: string[]): Group[] {
  if (query.trim()) return matched(rows, query);
  if (section === "favorites") {
    const starred = favourites(rows, stars);
    return starred.length ? [{ name: "Script name", rows: starred }] : [];
  }
  if (section === "mine") {
    const mine = rows.filter((row) => row.category === MINE);
    return mine.length ? [{ name: "Script name", rows: mine.sort(byTitle) }] : [];
  }
  return [{ name: "Script name", rows: pill === "profiles" ? [PROFILE] : rows.filter((row) => row.category !== MINE).sort(byTitle) }];
}

/** The starred scripts A–Z by title, the Favorites and its Favorite indicators menu. */
export const favourites = (rows: CatalogRow[], stars: string[]) => [...rows, PROFILE].filter((row) => stars.includes(row.name)).sort(byTitle);

/** `groups` with the plugin rows `stateOf` judges taken out: those to draw on this chart under Plugins, ready ones before
 *  those a link readies, and those not for its class in `aside` last. A row it judges null stays where it was. */
export function readied(groups: Group[], stateOf: (row: CatalogRow) => State | null, aside: string): Group[] {
  const plugged = groups.flatMap((group) => group.rows).filter((row) => stateOf(row) !== null);
  if (plugged.length === 0) return groups;
  const kept = groups.map((group) => ({ ...group, rows: group.rows.filter((row) => stateOf(row) === null) })).filter((group) => group.rows.length > 0);
  const of = (state: State) => plugged.filter((row) => stateOf(row) === state);
  const usable = [...of("ready"), ...of("link")];
  const none = of("none");
  return [...kept, ...(usable.length > 0 ? [{ name: "Plugins", rows: usable }] : []), ...(none.length > 0 ? [{ name: aside, rows: none }] : [])];
}

/** The node of `chart`'s Desk catalog, its built-ins then its customs; null for none. */
export const catalogOf = (chart: string | null) => {
  const desk = chart && /^desk\/[^/]+/.exec(chart)?.[0];
  return desk ? `${desk}/catalog` : null;
};

/**
 * Adds `row`, a built-in or a custom by its `definition`, to `chart` at its defaults; the volume profile is the pane's view.
 * One with `confirm` inputs starts their pick on the chart instead, and answers null.
 */
export function addRow(chart: string, row: CatalogRow) {
  if (row !== PROFILE && startPick(chart, row)) return null;
  const post = row === PROFILE ? setView(chart, { profile: true }) : addIndicator(chart, row.definition, row.defaults);
  if (row !== PROFILE) acted("indicator_add");
  return verb(post.path, post.body);
}

/** The row an arrow key moves the keyboard's `lit` to among `count`, wrapping; from none, the first or the last. */
export const stepped = (lit: number, step: number, count: number) => (lit < 0 ? (step > 0 ? 0 : count - 1) : (lit + step + count) % count);

/** `stars` with `name` starred, or unstarred if it was. */
export const starred = (stars: string[], name: string) => (stars.includes(name) ? stars.filter((one) => one !== name) : [...stars, name]);

/** `name` with the searched words lit. */
function Lit({ name, query }: { name: string; query: string }) {
  const at = query ? name.toLowerCase().indexOf(query.trim().toLowerCase()) : -1;
  if (at < 0) return <>{name}</>;
  const end = at + query.trim().length;
  return (
    <>
      {name.slice(0, at)}
      <em>{name.slice(at, end)}</em>
      {name.slice(end)}
    </>
  );
}

/** What a key in the search does to the lit row: ⇧↵ stars it, ↵ picks it. */
export const enterAct = (event: Parameters<typeof enter>[0] & { shiftKey?: boolean }): "star" | "pick" | null => (enter(event) ? (event.shiftKey ? "star" : "pick") : null);

/** `trigger` is the button that opens it, drawn by its host. */
export default function Catalog({ chart, trigger }: { chart: string; trigger: ReactElement }) {
  useKeymap();
  const [open, setOpen] = useState(false);
  const rows = useNode<CatalogRow[]>(open ? catalogOf(chart) : null).data ?? [];
  const view = useNode<{ profile?: boolean; symbol?: string | null }>(`${chart}/view`).data;
  const profiled = view?.profile ?? false;
  const cls = view?.symbol ? classOf(view.symbol) : null;
  const link = useNode<LinkNode>(open ? "link" : null).data;
  const forms = useNode<{ forms: { plugin: string; form: string }[] }>(open ? "link/forms" : null).data?.forms;
  /** A plugin layer's or an indicator's readiness on the chart's class, as its row carries it; null for any other row. */
  const readyOf = (row: CatalogRow) => {
    if (cls === null) return null;
    const readiness = row.readiness;
    const ready = readyOn(readiness, cls);
    return ready && readiness ? { ...ready, why: ready.state === "none" ? notFor(row.title, readiness, cls) : null } : null;
  };
  const aside = cls === null ? "" : notForGroup(cls);
  /** The folded group of the rows not for the chart's class, open. */
  const [unfolded, setUnfolded] = useState(false);
  const [query, setQuery] = useState("");
  const [section, setSection] = useState<Section>("technicals");
  const [pill, setPill] = useState<Pill>("indicators");
  const stars = useStars();
  /** The keyboard's row; none until an arrow or the pointer picks one, again for each search, section and pill. */
  const [lit, setLit] = useScoped(`${query}\n${section}\n${pill}`, -1);
  const groups = readied(listed(rows, query, section, pill, stars), (row) => (row.category === "Plugins" ? (readyOf(row)?.state ?? null) : null), aside);
  const flat = groups.flatMap((group) => (group.name === aside && !unfolded ? [] : group.rows));
  const listId = useId();
  // Braced: Chrome's scrollIntoView returns a promise, which React would take for a cleanup.
  useEffect(() => {
    if (lit >= 0) document.getElementById(`${listId}-${lit}`)?.scrollIntoView({ block: "nearest" });
  }, [listId, lit]);

  const off = (row: CatalogRow) => (row === PROFILE && profiled) || readyOf(row)?.state === "none";
  // The first provider named readies it.
  const linkFor = (need: Need) => {
    const form = linkForm(need.providers[0]!, turnedOff(link), forms);
    setOpen(false);
    if (form) openLink(form);
    else openView("connections");
  };
  const pick = (row: CatalogRow | undefined) => {
    if (!row || off(row)) return;
    if (addRow(chart, row) === null) setOpen(false);
  };
  const [said, say] = useSaid();
  const star = (name: string) => {
    say(stars.includes(name) ? "Removed from favorites" : "Added to favorites");
    setStars(starred(stars, name));
  };
  const nav = (id: Section, name: string, icon: ReactElement) => (
    <Tabs.Tab value={id} className="ix-item">
      <span className="ix-ic">{icon}</span>
      <span className="ix-lb">{name}</span>
    </Tabs.Tab>
  );

  return (
    <Dialog.Root open={open} onOpenChange={(now) => (setOpen(now), now && (setQuery(""), setUnfolded(false)))}>
      <Dialog.Trigger render={trigger} />
      <Dialog.Portal>
        <Dialog.Popup className="sheet ix" data-eid="indicators" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />}>
          <Head title="Indicators, metrics, and strategies" eid="indicators.close" />
          <Said className="said-unseen" said={said} />
          <label className="ix-well">
            <Search size={28} strokeWidth={1.5} absoluteStrokeWidth />
            <input
              data-eid="indicators.input"
              role="combobox"
              aria-expanded
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={lit >= 0 && flat[lit] ? `${listId}-${lit}` : undefined}
              aria-label="Search"
              placeholder="Search"
              autoFocus
              spellCheck={false}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
                if (step && flat.length) {
                  event.preventDefault();
                  setLit((at) => stepped(at, step, flat.length));
                } else if (enterAct(event) === "star") {
                  event.preventDefault();
                  if (flat[lit]) star(flat[lit].name);
                } else if (enterAct(event) === "pick") pick(flat[Math.max(lit, 0)]);
              }}
            />
          </label>
          <Tabs.Root className="ix-main" orientation="vertical" value={query ? null : section} onValueChange={(next: Section) => (setQuery(""), setSection(next))}>
            <Tabs.List className="ix-nav" aria-label="Sections" activateOnFocus>
              <div>
                <div className="ix-group">Personal</div>
                {nav("favorites", "Favorites", <Star size={18} strokeWidth={1.5} />)}
                {nav("mine", MINE, <FileCode size={18} strokeWidth={1.5} />)}
              </div>
              <div>
                <div className="ix-group">Built-In</div>
                {nav("technicals", "Technicals", <ChartLine size={18} strokeWidth={1.5} />)}
              </div>
            </Tabs.List>
            <div className="ix-pane">
              {!query && section === "technicals" && (
                <div className="ix-pills" role="radiogroup" aria-label="Kind">
                  {(
                    [
                      ["indicators", "Indicators"],
                      ["profiles", "Profiles"],
                    ] as const
                  ).map(([id, name]) => (
                    <button type="button" key={id} role="radio" className="ix-pill" aria-checked={pill === id} onClick={() => setPill(id)}>
                      {name}
                    </button>
                  ))}
                </div>
              )}
              <div className="ix-list" role="listbox" aria-label="Scripts" id={listId}>
                {groups.length === 0 && <div className="ix-empty">{query ? "No match" : section === "mine" ? "Scripts your agent writes on this desk show here" : "Star an indicator to keep it here"}</div>}
                {groups.map((group) => (
                  <div key={group.name} role="group" aria-label={group.name}>
                    <div className="ix-head">
                      {group.name === aside ? (
                        <button type="button" className="ix-fold" data-eid="indicators.aside" aria-expanded={unfolded} onClick={() => setUnfolded(!unfolded)}>
                          <ChevronRight size={14} strokeWidth={1.75} aria-hidden />
                          {group.name}
                          <span className="ix-count">{group.rows.length}</span>
                        </button>
                      ) : (
                        <span>{group.name}</span>
                      )}
                    </div>
                    {(group.name !== aside || unfolded) && group.rows.map((row) => {
                      const at = flat.indexOf(row);
                      const ready = readyOf(row);
                      const needs = ready?.state === "link" ? ready.missing : [];
                      // Two needs show, each cut to the row; the tip holds every one whole.
                      const tip = ready?.why ?? [row.description, ...needs.map(needLine)].join("\n");
                      const said = [stars.includes(row.name) && "Favorite", ready?.why, ...needs.map(needLine)].filter(Boolean).join(". ");
                      const option = (
                        <div
                          key={row.name}
                          id={`${listId}-${at}`}
                          role="option"
                          className="ix-row"
                          data-name={row.name}
                          data-ready={ready?.state}
                          aria-label={row.title}
                          aria-description={said || undefined}
                          data-tip={tip}
                          aria-selected={at === lit}
                          aria-disabled={off(row)}
                          data-disabled={off(row) || undefined}
                          data-highlighted={at === lit || undefined}
                          onMouseMove={() => at !== lit && setLit(at)}
                          onClick={() => pick(row)}
                        >
                          <span
                            className="ix-star"
                            aria-hidden
                            data-on={stars.includes(row.name) || undefined}
                            data-tip={stars.includes(row.name) ? "Remove from favorites" : "Add to favorites"}
                            {...tipKeys("starIndicator")}
                            onClick={(event) => (event.stopPropagation(), star(row.name))}
                          >
                            <Star size={16} strokeWidth={1.5} fill={stars.includes(row.name) ? "currentColor" : "none"} />
                          </span>
                          <span className="ix-text">
                            <span className="ix-title">
                              <span className="ix-name">
                                <Lit name={row.title} query={query} />
                              </span>
                              {row.category === "Plugins" && <span className="plug-badge">{pluginOf(row.name)}</span>}
                            </span>
                            {needs.slice(0, 2).map((need) => (
                              <span key={need.product} className="ix-need">
                                {needLine(need)}
                              </span>
                            ))}
                          </span>
                        </div>
                      );
                      if (needs.length === 0) return option;
                      // An option holds no button: the Link is its sibling, laid over the row's end.
                      return (
                        <div key={row.name} className="ix-line">
                          {option}
                          <Act className="ix-link" eid="indicators.link" aria-label={`Link for ${row.title}`} onClick={() => linkFor(needs[0]!)}>
                            Link
                          </Act>
                        </div>
                      );
                    })}
                  </div>
                ))}
              </div>
            </div>
          </Tabs.Root>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
