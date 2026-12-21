// The symbol search: a dialog over the window. Typing asks the
// kernel's `get/search` (every class in one read under All, the tab's classes
// else), a pick or Enter posts `set_symbol` or hands the row's item to `onPick`;
// as the Watchlist's Add symbol each row ends in its + (Remove and Go to symbol
// when listed), and Shift closes the dialog on the add; as Compare a row's hover
// shows the scale buttons and the compared symbols list over the recents, a pick
// or a ✓ shown at once and the kernel's refusal said.
// A class is read `first=1`, drawn at once, then in full, its other providers' rows added under those shown. Until a
// text's own rows land the last ones stay, dimmed; Enter waits for the typed text's.
// Opened bare on a chart it holds the chart's ticker, selected, its first row lit; the field empty,
// the last picks show. A future's row opens on its contracts
// (`get/search?contracts=<root>`); under Futures a root so listed shows open. Picking a root
// charts its continuous row from that same read, else opens its contracts.
// Its foot credits the logos' source, whose terms want a visible link where its logos show.
import { Combobox } from "@base-ui/react/combobox";
import { Dialog } from "@base-ui/react/dialog";
import { Check, ChevronDown, Crosshair, Plus, Search, Trash2, X } from "lucide-react";
import { Fragment, useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { keyChips, keysOf, useKeymap } from "@taji/kit/shell/keymap";
import { named as providerName } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/state/item";
import { keep, setting } from "../state/settings";
import { Refused } from "../state/wire";
import { rereadSearches, useProductEach } from "../state/data";
import { useNode } from "../state/store";
import { words } from "@taji/kit/trade/refusal";
import Logo from "@taji/kit/ui/Logo";
import { searchQuery, setSymbol, setView } from "./acts";
import { send, type Post } from "../trade/acts";
import { DATED, plainSymbol, rootOf, typedSymbol } from "@taji/kit/chart/instrument";
import { Head } from "@taji/kit/chart/Sheet";
import { sayRefused } from "./undo";
import Float from "@taji/kit/ui/Float";
import Segmented from "@taji/kit/ui/Segmented";

/** A `get/search` row: every provider's carries `symbol` and the kernel's `item` (null where the row is no instrument: a future's root), most a `name`, some an `exchange` and the kernel's `mic` for it; a held row its `provider`, `store`; under All the kernel adds `class` and `provider`. */
type Found = { symbol: string; item?: string | null; name?: string | null; exchange?: string | null; mic?: string | null; class?: string; provider?: string };
/** `item` is what a pick sends; null for a row that is none. */
type Hit = { symbol: string; item: string | null; name: string; exchange?: string; cls: string; provider: string };
/** A row as drawn: a contract under its future's row is `nested`; a compared symbol's row `added`. */
type Line = Hit & { nested?: boolean; added?: boolean };
/** A heading and the lines under it. */
type Section = { value: string; items: Line[] };
/** A `get/search?contracts=<root>` row. */
type Contract = { symbol: string; item?: string | null; expiry: string | null; dte?: number | null; name?: string | null };
type Answered = { rows?: Found[]; provider?: string };
type Read = { data: Answered | undefined; error: Error | null };

const settled = (reads: Read[]) => reads.every((one) => one.data || one.error);

/** The market-type words. */
const TYPE: Record<string, string> = {
  equity: "stock",
  option: "option",
  future: "futures",
  future_option: "futures option",
  crypto: "crypto",
  forex: "forex",
  index: "index",
};
/** The tabs in order, those Taji has a source for. */
const TABS = [
  { id: "all", name: "All" },
  { id: "equity", name: "Stocks" },
  { id: "future", name: "Futures" },
  { id: "forex", name: "Forex" },
  { id: "crypto", name: "Crypto" },
  { id: "index", name: "Indices" },
  { id: "option", name: "Options" },
] as const;
type Tab = (typeof TABS)[number]["id"];
/** The classes a tab reads: Options holds a future's options too, each row's type word telling them apart. */
const READS: Record<Exclude<Tab, "all">, string[]> = {
  equity: ["equity"],
  future: ["future"],
  option: ["option", "future_option"],
  crypto: ["crypto"],
  forex: ["forex"],
  index: ["index"],
};

/** Rows per class under All, so one class never crowds the others out. */
const PER_CLASS = 6;
/** How long typing must pause before the kernel is asked. */
const PAUSE = 150;
/** The words for a search with no row. */
const NONE = "No symbols match your criteria";
const SEARCHING = "Searching…";
const RECENT = "taji.search.recent";
const RECENTS = 10;

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** A root's continuous row first, then its dated contracts by expiry, each `18 Dec 26 · 79d`, the days the kernel's `dte`. */
export function futureHits(contracts: Contract[], provider: string): Hit[] {
  const continuous = contracts
    .filter((one) => one.expiry === null)
    .map(({ symbol, item }) => ({ symbol, item: item ?? null, name: "continuous · front contract", cls: "future", provider }));
  const dated = contracts
    .filter((one): one is Contract & { expiry: string } => one.expiry !== null)
    .sort((a, b) => a.expiry.localeCompare(b.expiry))
    .map(({ symbol, item, expiry, dte }) => ({
      symbol,
      item: item ?? null,
      name: `${Number(expiry.slice(8, 10))} ${MONTHS[Number(expiry.slice(5, 7)) - 1]} ${expiry.slice(2, 4)}${dte == null ? "" : ` · ${dte}d`}`,
      cls: "future",
      provider,
    }));
  return [...continuous, ...dated];
}

/** A root's pick: its continuous row in `contracts`, null where it lists none. */
export function continuousHit(contracts: Contract[], provider: string): Hit | null {
  const one = futureHits(contracts.filter((row) => row.expiry === null), provider)[0];
  return one?.item ? one : null;
}

const notServed = (error: Error | null | undefined): boolean => error instanceof Refused && (error.body as { error?: unknown } | null)?.error === "not_served";

/** A refusal that says nothing of the root: nothing linked lists contracts, or what would is locked away or unlinked. */
const unlisted = (error: Error | null | undefined): boolean =>
  notServed(error) || (error instanceof Refused && ["vault_locked", "not_linked"].includes(String((error.body as { error?: unknown } | null)?.error)));

/** The vault opening, whose reads refused while it was shut would answer now: nothing else re-asks them (staleTime Infinity). */
export const justUnlocked = (was: string | undefined, now: string | undefined): boolean => was !== undefined && was !== now && now === "unlocked";

/** A root's continuous contract, Taji's own spelling, for when nothing linked lists its contracts: a link that charts the root charts this. */
const continuousOf = (root: string): Contract => ({ symbol: `@${root}`, item: `continuous:@${root}`, expiry: null });

/** What a root's pick does once its `contracts` read is in: chart its continuous row, open it on its contracts, or say the refusal; null while the read is out. */
export function rootPick(picking: Hit, pick: { data?: { rows?: Contract[]; provider?: string }; error?: Error | null }): { go: Hit } | { expand: string } | { refusal: string } | null {
  // Nothing linked lists contracts, which says nothing of who charts them: the root's continuous row needs no listing.
  if (unlisted(pick.error)) return { go: continuousHit([continuousOf(rootOf(picking.symbol))], picking.provider)! };
  if (pick.error) return { refusal: pick.error instanceof Refused ? words(pick.error.body) : pick.error.message };
  if (!pick.data) return null;
  const hit = continuousHit(pick.data.rows ?? [], pick.data.provider ?? picking.provider);
  return hit ? { go: hit } : { expand: rootOf(picking.symbol) };
}

/** A future's root row: a future no instrument, whose pick resolves to its root's continuous row. */
export const isRoot = (line: Line): boolean => !line.added && !line.item && line.cls === "future" && !DATED.test(line.symbol);

/** The last picks, newest first, `hit` put in front once. */
export function remembered(recent: Hit[], hit: Hit): Hit[] {
  return [hit, ...recent.filter((one) => one.item !== hit.item)].slice(0, RECENTS);
}

const readRecent = (): Hit[] => {
  const held = setting<unknown>(RECENT, []);
  return Array.isArray(held) ? (held as Hit[]).filter((one) => typeof one.item === "string") : [];
};

/** A search's answer as rows, each of `cls` where the kernel names no class. */
const hitsOf = (data: Answered | undefined, cls: string | undefined): Hit[] =>
  (data?.rows ?? []).map((row) => ({ symbol: row.symbol, item: row.item ?? null, name: row.name ?? "", exchange: row.exchange ?? undefined, cls: row.class ?? cls!, provider: row.provider ?? data?.provider ?? "" }));

/** Every class's `first` rows, then its full read's once all those have answered: a row in the order first seen, once by class and item, `perClass` a class at most, so what is shown never moves. */
export function gathered(firsts: Read[], fulls: Read[], classes: (string | undefined)[], perClass = Infinity): Hit[] {
  const seen = new Set<string>();
  const counts = new Map<string, number>();
  const rows = settled(firsts) ? [...firsts, ...fulls] : firsts;
  return rows
    .flatMap((read, n) => hitsOf(read.data, classes[n % classes.length]))
    .filter((hit) => {
      const key = `${hit.cls}:${hit.item ?? hit.symbol}`;
      const count = counts.get(hit.cls) ?? 0;
      if (seen.has(key) || count >= perClass) return false;
      seen.add(key);
      counts.set(hit.cls, count + 1);
      return true;
    });
}

/** `found` less each contract whose root has a row: it shows under that row's chevron, and a typed contract, whose root has none, stands alone. */
export function folded(found: Hit[]): Hit[] {
  const isRoot = (hit: Hit) => hit.cls === "future" && !hit.symbol.startsWith("@") && !DATED.test(hit.symbol);
  const roots = new Set(found.filter(isRoot).map((hit) => hit.symbol));
  return found.filter((hit) => hit.cls !== "future" || isRoot(hit) || !roots.has(DATED.exec(hit.symbol)?.[1] ?? rootOf(hit.symbol)));
}

/** Under Futures a `listed` root the first rows hold no row of gets one on top, open, a later read's row for it taking that place:
 *  one row per root, never moving. */
export function rooted(found: Hit[], firsts: Hit[], root: string, listed: Hit | null): Hit[] {
  const mine = (hit: Hit) => rootOf(hit.symbol) === root;
  if (!listed || firsts.some(mine)) return found;
  const at = found.findIndex(mine);
  return at < 0 ? [listed, ...found] : [found[at]!, ...found.filter((_, i) => i !== at)];
}

/** The row Enter on `entered` takes, `current` while the field still holds the text asked: once the first reads have answered, the
 *  exact row as soon as it shows, else the top instrument row once the full reads have too; null for none, undefined while it waits.
 *  A root row counts, as its pick opens the root's continuous row. Never bare text or a compared row. */
export function enterTakes(lines: Line[], entered: string, current: boolean, firsts: Read[], fulls: Read[]): Line | null | undefined {
  if (!current || !settled(firsts)) return undefined;
  const rows = lines.filter((line) => !line.added && (line.item || isRoot(line)));
  return rows.find((line) => line.symbol === entered) ?? (settled(fulls) ? (rows[0] ?? null) : undefined);
}

/** What the list says with no row. */
export function noRows(draft: string, asked: string, pending: boolean, refused: Error | null, tab: Tab): string {
  if (!draft.trim()) return "Type a symbol";
  if (pending || asked !== draft.trim()) return SEARCHING;
  // Nothing held matches and nothing linked searches: the empty words, and where to link a source.
  if (notServed(refused))
    return `${NONE}. Link a provider in Connections to search ${tab === "all" ? "more symbols" : TABS.find((one) => one.id === tab)!.name.toLowerCase()}.`;
  if (refused) return refused instanceof Refused ? words(refused.body) : refused.message;
  return NONE;
}

/** What the field holds on opening: the typed key, else on a chart the chart's ticker (Compare and Add symbol open empty). */
export const heldDraft = (key: string, item: string | null, bare: boolean): string => (key === "" && bare && item ? textOf(item) : key);

/** The post dropping `gone` from the pane's compared symbols. */
export const uncompare = (chart: string, compared: string[], gone: string): Post => setView(chart, { compare: compared.filter((one) => one !== gone) });

/** Compare's pick: the pane's compared list with `wanted` (past three too, so the kernel's refusal is the one said);
 *  null for one already compared. */
export const comparePost = (chart: string, compared: string[], wanted: string): Post | null =>
  compared.includes(wanted) ? null : setView(chart, { compare: [...compared, wanted] });

/** Why Compare's other two buttons are disabled. */
const PERCENT_ONLY = "Taji draws a compared symbol on the pane's percent scale alone";

/** `text` with the first case-insensitive `needle` in it lit. */
function lit(text: string, needle: string): ReactNode {
  const at = needle ? text.toUpperCase().indexOf(needle.toUpperCase()) : -1;
  if (at < 0) return text;
  return (
    <>
      {text.slice(0, at)}
      <em className="hit">{text.slice(at, at + needle.length)}</em>
      {text.slice(at + needle.length)}
    </>
  );
}

/** A control inside a row: its press is its own, never the row's pick. */
const own = (event: SyntheticEvent) => {
  event.stopPropagation();
  event.preventDefault();
};

export default function SymbolSearch({
  chart,
  item,
  open,
  onClose,
  onPick,
  add,
  onRemove,
  onGo,
  compare = false,
}: {
  chart: string;
  /** The pane's item: picking it again is a no-op. */
  item: string | null;
  /** Non-null opens it, the field holding `key` ("" for empty) under `chip` (All where absent); a new `n` re-opens. */
  open: { key: string; n: number; chip?: Tab } | null;
  onClose: () => void;
  /** Set: a pick is handed here and its answer read, instead of posting `set_symbol`; closing on it is the caller's (the Watchlist adds one after another). Compare posts its own. */
  onPick?: (item: string) => Promise<{ status: number; body: unknown }>;
  /** Set: the dialog is the Watchlist's Add symbol, these items already listed. */
  add?: string[];
  /** Add symbol's listed row: Remove from Watchlist, and Go to symbol (which closes the dialog). */
  onRemove?: (item: string) => void;
  onGo?: (item: string) => void;
  /** The dialog is Compare: a pick adds to `chart`'s compared items, which list first, each removable. */
  compare?: boolean;
}) {
  useKeymap();
  const closers = [keysOf("addAndClose"), keysOf("addAndCloseEnter")].filter((chord) => chord !== null);
  const [draft, setDraft] = useState("");
  const [tab, setTab] = useState<Tab>("all");
  const [asked, setAsked] = useState("");
  const [refusal, setRefusal] = useState<string | null>(null);
  /** The future whose contracts show, by root, null for none; undefined is the default, under Futures the typed root. */
  const [expanded, setExpanded] = useState<string | null | undefined>(undefined);
  const [recent, setRecent] = useState<Hit[]>([]);
  const input = useRef<HTMLInputElement>(null);
  /** Shift held at the pick's press or key: the add closes the dialog. */
  const shift = useRef(false);
  const compared = useNode<{ compare?: string[] }>(compare && open ? `${chart}/view` : null).data?.compare ?? [];
  /** The field still holds the ticker it opened with, selected. */
  const [held, setHeld] = useState(false);
  /** A row lit by the arrows or the pointer since the last keystroke: only then does Enter on typed text take a row. */
  const chosen = useRef(false);
  /** The text Enter was pressed on, taken once its read lands (the exact row, else the top one). */
  const [entered, setEntered] = useState<string | null>(null);
  /** The last rows drawn for a text that was answered. */
  const last = useRef<Line[]>([]);
  useEffect(() => {
    if (!open) return;
    last.current = [];
    const start = heldDraft(open.key, item, !onPick);
    setDraft(start);
    setEntered(null);
    setHeld(start !== "" && open.key === "");
    setAsked("");
    setTab(open.chip ?? "all");
    setRefusal(null);
    setExpanded(undefined);
    setRecent(readRecent());
  }, [open?.n]);
  // The held ticker is selected once it fills the field, whichever of the focus and the fill came first: each opening.
  const opening = open?.n;
  useEffect(() => {
    if (held && opening !== undefined) input.current?.select();
  }, [held, opening]);
  useEffect(() => {
    if (draft.trim() === asked) return;
    const wait = setTimeout(() => setAsked(draft.trim()), PAUSE);
    return () => clearTimeout(wait);
  }, [draft, asked]);

  const classes = tab === "all" ? [undefined] : READS[tab];
  const sought = plainSymbol(asked);
  const typedRoot = sought.replace(/^\$/, "").toUpperCase();
  const root = expanded === undefined ? (tab === "future" ? typedRoot : null) : expanded;
  const listing = root ?? (tab === "future" ? typedRoot : null);
  const asks = sought && open ? classes.map((one) => searchQuery(sought, one)) : [];
  const firsts = useProductEach<Answered>(asks.map((query) => ({ product: "search", query: `${query}&first=1` })));
  // After the firsts, whose vendor answer the store then holds: together a vendor would be asked the spine twice.
  const fulls = useProductEach<Answered>(asks.map((query) => ({ product: "search", query, enabled: settled(firsts) })));
  const reads = [...firsts, ...fulls];
  const [listed] = useProductEach<{ rows?: Contract[]; provider?: string }>(open && listing ? [{ product: "search", query: `contracts=${encodeURIComponent(listing)}` }] : []);
  const answered = reads.filter((one) => one.data);
  const pending = reads.some((one) => !one.data && !one.error);
  const contracts = root && unlisted(listed?.error) ? [continuousOf(root)] : (listed?.data?.rows ?? []);
  const vault = useNode<{ vault?: { state?: string } }>("link").data?.vault?.state;
  const vaultWas = useRef(vault);
  useEffect(() => {
    if (justUnlocked(vaultWas.current, vault)) void rereadSearches();
    vaultWas.current = vault;
  }, [vault]);
  /** The root row picked, whose contracts are read for its continuous row. */
  const [picking, setPicking] = useState<Line | null>(null);
  const [pick] = useProductEach<{ rows?: Contract[]; provider?: string }>(open && picking ? [{ product: "search", query: `contracts=${encodeURIComponent(rootOf(picking.symbol))}` }] : []);

  const cap = tab === "all" ? PER_CLASS : Infinity;
  const synthetic =
    tab === "future" && listing === typedRoot && (listed?.data?.rows?.length ?? 0) > 0
      ? { symbol: typedRoot, item: null, name: contracts.find((one) => one.name)?.name ?? "", cls: "future", provider: listed?.data?.provider ?? "" }
      : null;
  const found = folded(rooted(gathered(firsts, fulls, classes, cap), gathered(firsts, [], classes, cap), typedRoot, synthetic));
  // A compared symbol is drawn as its recent pick was, where it has one.
  const added: Line[] = compared.map((one) => ({ ...(recent.find((hit) => hit.item === one) ?? { symbol: textOf(one), item: one, name: "", cls: "", provider: "" }), added: true }));
  const shown: Line[] = draft.trim() ? found : [...added, ...recent];
  const lines: Line[] = shown.flatMap((hit) =>
    !hit.added && hit.cls === "future" && root !== null && rootOf(hit.symbol) === root
      ? [hit, ...futureHits(contracts, listed?.data?.provider ?? hit.provider).map((one) => ({ ...one, nested: true }))]
      : [hit],
  );
  /** The text typed has no rows of its own yet: the last ones stay, and none is Enter's. */
  const stale = draft.trim() !== "" && (asked !== draft.trim() || (found.length === 0 && pending));
  if (!stale) last.current = draft.trim() ? lines : [];
  const drawn = stale ? last.current : lines;
  // A row lit among the last ones was never the new ones': Enter takes the typed text's.
  useEffect(() => {
    if (!stale) chosen.current = false;
  }, [stale]);
  const failed = reads.find((one) => one.error)?.error;
  const needle = sought.replace(/^\$/, "");
  const refused = answered.length === 0 && failed && !listed?.data ? failed : null;

  const take = entered === null ? undefined : enterTakes(lines, entered, asked !== "" && asked === draft.trim(), firsts, fulls);
  useEffect(() => {
    if (take === undefined) return;
    setEntered(null);
    if (take) void go(take);
  }, [take]);
  useEffect(() => {
    if (!picking || !pick) return;
    const done = rootPick(picking, pick);
    if (!done) return;
    setPicking(null);
    if ("go" in done) void go(done.go);
    else if ("expand" in done) setExpanded(done.expand);
    else setRefusal(done.refusal);
  }, [picking, pick?.data, pick?.error]);

  /** A Compare post, its list shown at once; a refusal said and the pane's own list shown again. */
  const posting = async (change: Post | null): Promise<boolean> => {
    if (!change) return true;
    const answer = await send(change);
    if (answer.status === 200) return (setRefusal(null), true);
    setRefusal(words(answer.body));
    return false;
  };

  const go = async (row: Line) => {
    if (isRoot(row)) return setPicking(row);
    if (!row.item || row.added) return;
    const kept = remembered(readRecent(), row);
    keep(RECENT, kept);
    setRecent(kept);
    if (row.item === item) return onClose();
    if (compare) return void ((await posting(comparePost(chart, compared, row.item))) && shift.current && onClose());
    if (!onPick) {
      // The chart shows the pick at once; a refusal is said on the focused pane's note, the dialog gone.
      const posted = send(setSymbol(chart, row.item));
      onClose();
      const answer = await posted;
      if (answer.status !== 200) sayRefused(answer.body);
      return;
    }
    const answer = await onPick(row.item);
    if (answer.status !== 200) return setRefusal(words(answer.body));
    setRefusal(null);
    if (shift.current) onClose();
  };

  /** Compare with the field empty heads its added and recent symbols, each a labelled group. */
  const sections: Section[] | null =
    compare && !draft.trim()
      ? [
          { value: "Added symbols", items: lines.slice(0, added.length) },
          { value: "Recent symbols", items: lines.slice(added.length) },
        ].filter((one) => one.items.length > 0)
      : null;

  /** The contracts' count an open root's row shows, null where none shows. */
  const count = (line: Line) => (!compare && root !== null && rootOf(line.symbol) === root && contracts.length > 0 ? `+${contracts.length}` : null);

  /** A line as its grid row: its buttons sit in a grid cell, never in an option, whose content is presentational. */
  const row = (line: Line) => (
    <Combobox.Row key={`${line.nested ? "n" : line.added ? "a" : ""}${line.cls}:${line.provider}:${line.item ?? line.symbol}`} className="sr-line">
      <Combobox.Item value={line} className="row" data-nested={line.nested || undefined} data-added={line.added || undefined}>
        <span className="sr-info">
          {!line.nested && <Logo symbol={line.symbol} cls={line.cls} size={compare ? 24 : 36} />}
          <span className="sr-two">
            <span className="sy">{lit(line.symbol, needle)}</span>
            {compare ? (
              <span className="ds">{lit(line.name, needle)}</span>
            ) : (
              <span className="sr-l2">
                <span className="ds">{lit(line.name, needle)}</span>
                {line.cls && <span className="sr-badge">{TYPE[line.cls] ?? line.cls}</span>}
              </span>
            )}
          </span>
        </span>
        {compare && <span className="nm" />}
        <span className="sr-ex">
          {/* A compared symbol never picked here has no recent row: no type or source, never an empty word. */}
          {compare && line.cls && <span className="ty">{TYPE[line.cls] ?? line.cls}</span>}
          {compare && line.exchange && <span className="ex">{line.exchange}</span>}
          {compare && line.provider && <span className="pv">{providerName(line.provider)}</span>}
          {line.cls === "future" && !line.nested && !DATED.test(line.symbol) && (
            <button
              type="button"
              className="sr-open"
              data-eid="search.contracts"
              aria-label={`${count(line) ?? ""} ${line.symbol} contracts`.trim()}
              aria-expanded={root !== null && rootOf(line.symbol) === root}
              onPointerDown={own}
              onPointerUp={own}
              onClick={(event) => {
                own(event);
                setExpanded(root !== null && rootOf(line.symbol) === root ? null : rootOf(line.symbol));
              }}
            >
              {count(line)}
              <ChevronDown size={18} strokeWidth={1.75} />
            </button>
          )}
          {add &&
            (line.item && add.includes(line.item) ? (
              <>
                <button type="button" className="sr-add" data-eid="search.remove" aria-label="Remove from Watchlist" data-tip="Remove from Watchlist" onPointerDown={own} onPointerUp={own} onClick={(event) => (own(event), onRemove?.(line.item!))}>
                  <Trash2 size={18} strokeWidth={1.5} />
                </button>
                <button
                  type="button"
                  className="sr-add"
                  data-eid="search.go"
                  aria-label="Go to symbol"
                  data-tip="Go to symbol"
                  onPointerDown={own}
                  onPointerUp={own}
                  onClick={(event) => {
                    own(event);
                    onGo?.(line.item!);
                    onClose();
                  }}
                >
                  <Crosshair size={18} strokeWidth={1.5} />
                </button>
              </>
            ) : (
              <span className="sr-add" data-tip="Add to Watchlist">
                <Plus size={18} strokeWidth={1.75} />
              </span>
            ))}
          {compare && (
            // The row's hover shows them; a press on any, disabled too, is never the row's pick.
            <span className="sr-acts" data-eid={line.added ? "search.added" : "search.scales"} onPointerDown={own} onPointerUp={own} onClick={own}>
              {line.added ? (
                <button
                  type="button"
                  className="sr-uncompare"
                  data-eid="search.uncompare"
                  aria-label={`Remove ${line.symbol}`}
                  data-tip="Remove"
                  onClick={() => void posting(uncompare(chart, compared, line.item!))}
                >
                  <Check size={18} strokeWidth={1.75} />
                </button>
              ) : (
                <>
                  <button type="button" className="sr-scale" onClick={() => void go(line)}>
                    Same % scale
                  </button>
                  <button type="button" className="sr-scale" disabled data-tip={PERCENT_ONLY}>
                    New price scale
                  </button>
                  <button type="button" className="sr-scale" disabled data-tip={PERCENT_ONLY}>
                    New pane
                  </button>
                </>
              )}
            </span>
          )}
        </span>
      </Combobox.Item>
    </Combobox.Row>
  );

  return (
    <Dialog.Root open={open !== null} onOpenChange={(now) => !now && onClose()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim sr-scrim" />
        <Dialog.Popup
          className="search" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />}
          data-eid="search"
          data-mode={add ? "add" : compare ? "compare" : undefined}
          initialFocus={input}
          onPointerDownCapture={(event) => (shift.current = event.shiftKey)}
          onKeyDownCapture={(event) => (shift.current = event.shiftKey)}
        >
          {compare ? (
            <Head title="Compare symbols" eid="search.close" />
          ) : (
            // The dialog opens on its field, no head: the title is for assistive tech alone.
            <Dialog.Title className="sr-hidden">{add ? "Add symbol" : "Symbol search"}</Dialog.Title>
          )}
          <form
            className="sr-top"
            onSubmit={(event) => {
              event.preventDefault();
              if (draft.trim()) setEntered(typedSymbol(plainSymbol(draft)));
            }}
          >
            <Combobox.Root
              inline
              open
              grid
              items={sections ?? drawn}
              filter={null}
              // The held ticker's first row lit; never after a keystroke. Pinned to Base UI 1.9: its Root forwards
              // AriaCombobox's runtime 'always', though its type says boolean.
              autoHighlight={(held ? "always" : false) as boolean}
              onItemHighlighted={(value, details) => (chosen.current = value !== undefined && details.reason !== "none")}
              inputValue={draft}
              onInputValueChange={(text, details) => {
                if (details.reason !== "input-change") return;
                setDraft(text);
                setEntered(null);
                setHeld(false);
                chosen.current = false;
              }}
              itemToStringLabel={(line: Line) => line.symbol}
              onValueChange={(line: Line | null) => line && void go(line)}
            >
              <label className="sr-well">
                <Search size={28} strokeWidth={1.5} absoluteStrokeWidth />
                <Combobox.Input
                  ref={input}
                  data-eid="search.input"
                  aria-label="Symbol"
                  spellCheck={false}
                  autoComplete="off"
                  autoCapitalize="none"
                  autoCorrect="off"
                  // A typed key opens it: the caret goes after it so typing carries on; a held ticker is all selected.
                  // The focus stops here: it would bubble through the portal to the top bar's Toolbar.Root, which selects the text of any input focused under it.
                  onFocus={(event) => {
                    event.stopPropagation();
                    event.currentTarget.setSelectionRange(held ? 0 : draft.length, draft.length);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Escape") onClose();
                    // Typed, Enter takes exactly the typed text (the form's submit) unless the arrows or the pointer lit a
                    // row: a row lit before the keystroke, or one of the rows still showing the last read, is never taken.
                    if (event.key === "Enter" && (stale || (!held && !chosen.current))) event.preventBaseUIHandler();
                  }}
                />
                {draft && (
                  <button
                    type="button"
                    className="sr-clear"
                    aria-label="Clear"
                    onClick={() => {
                      setDraft("");
                      setEntered(null);
                      setHeld(false);
                      input.current?.focus();
                    }}
                  >
                    <X size={18} strokeWidth={1.75} />
                  </button>
                )}
              </label>
              {refusal && <span className="problem">{refusal}</span>}
              <div className="sr-tabs">
                <Segmented aria-label="Class" eid="search.class" value={tab} options={TABS.map((one) => ({ value: one.id, label: one.name }))} onValueChange={(next) => setTab(next as Tab)} />
              </div>
              {drawn.length === 0 && <div className="empty">{noRows(draft, asked, pending, refused, tab)}</div>}
              {/* Mounted while empty, hidden: the field's `aria-controls` names it. */}
              <Combobox.List className="list" hidden={drawn.length === 0} aria-busy={stale || undefined}>
                {(entry: Line | Section) =>
                  "items" in entry ? (
                    <Combobox.Group key={entry.value} items={entry.items} className="sr-group">
                      <Combobox.GroupLabel className="sr-group-head">{entry.value}</Combobox.GroupLabel>
                      <Combobox.Collection>{row}</Combobox.Collection>
                    </Combobox.Group>
                  ) : (
                    row(entry)
                  )
                }
              </Combobox.List>
              {drawn.length > 0 && draft.trim() && pending && <div className="sr-searching">{SEARCHING}</div>}
            </Combobox.Root>
            {/* The combobox's own hidden text input makes two fields, which blocks Enter's implicit submit without a default button. */}
            <button type="submit" hidden />
          </form>
          <div className="sr-foot" data-add={(add && closers.length > 0) || undefined}>
            {add && closers.length > 0 && (
              <span>
                {closers.map((chord, at) => (
                  <Fragment key={chord}>
                    {at > 0 && " or "}
                    {keyChips(chord).map((chip) => (
                      <kbd key={chip}>{chip}</kbd>
                    ))}
                  </Fragment>
                ))}{" "}
                to add symbol and close dialog
              </span>
            )}
            <a className="sr-credit" data-eid="search.logos" href="https://www.allinvestview.com/tools/ticker-logos/" target="_blank">
              Logos by AllInvestView
            </a>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
