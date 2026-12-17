// The left bar: a new conversation and a search, the Catalog and the plugins' pages, the desks (each a disclosure holding its
// conversations, then a row per MCP session of the user's own agent app that acted on it), a new desk, plain or from a
// playbook, and at the foot the account's menu and Plugins. Docked it stands left of the frame, open or
// closed (`taji.bar`); under 900px it is a drawer over the frame, closed at every narrowing, the frame inert behind it.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Blocks, BookOpen, Check, ChevronRight, Ellipsis, Pin, Plus, Search } from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { durOf } from "@taji/kit/shell/motion";
import { useEffect, useId, useRef, useState, useSyncExternalStore, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import { useScoped } from "@taji/kit/ui/scoped";
import { ACCENTS, ACCENT_KEY, invalidate, keep, onSettings, setting, switchDesk, useNode, useOverlay, verb, type Dot, type View } from "@taji/plugin";
import { onPhone, pages, useRegistry } from "@taji/plugin/host";
import { openPane, undoChart } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { badge, unread, type Watch } from "@taji/kit/chart/alerts";
import { Alert } from "@taji/kit/ui/Alert";
import { sentence } from "@taji/kit/book/rows";
import { ago } from "@taji/kit/news/rows";
import { useNow } from "@taji/kit/state/time";
import { refusalLine } from "@taji/kit/trade/refusal";
import "@taji/kit/trade/confirm.css";
import { walk } from "@taji/kit/ui/bar";
import IconAct from "@taji/kit/ui/IconAct";
import { MenuPop, PopoverPop } from "@taji/kit/ui/Pop";
import Said, { useSaid, type SaidValue } from "@taji/kit/ui/Said";
import { Updown } from "@taji/kit/ui/Select";
import type { DeskRow } from "@taji/kit/shell/layout";
import { enter, forwardKey } from "@taji/kit/shell/keys";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { SHORTCUTS } from "@taji/kit/shell/shortcuts";
import { toggleShortcuts } from "./ShortcutSheet";
import { chatsOf, clientsOf, freshAsk, useChats, type ChatAsk, type ChatMatch, type ChatRow, type ClientSession } from "../agent/chats";
import HandStrip from "../agent/HandStrip";
import { said as agentSaid } from "../agent/transcript";
import Plan from "../catalog/Plan";
import { AGENT_LOGOS, type AgentRow } from "../link/Ask";
import { STATE_LABEL } from "../link/flows";
import { openApps } from "./Apps";
import { pageTip } from "./installed";
import { useQuit } from "./Quit";
import { orderDesks, stepped, useReorder } from "./reorder";
import { UndoAct } from "./undo";
import "./side.css";
import Act from "@taji/kit/ui/Act";

const BAR_KEY = "taji.bar";
const FOLDED_KEY = "taji.bar.folded";
/** The Drawings panel switch: the focused chart draws its strip unless it was turned off (`LeftStrip.tsx`). */
const STRIP_KEY = "taji.strip";
const DRAWER = "(max-width: 899.98px)";
const NONE: string[] = [];
/** A desk lists this many conversations before "Show more". */
const SHOWN = 8;
const UNTITLED = "Untitled chat";
const titleOf = (row: ChatRow) => row.title ?? UNTITLED;
/** A desk the user has not named (the wire's `null`). */
const nameOf = (desk: DeskRow) => desk.name ?? "Untitled desk";
/** Whether the search `q` (trimmed, lower case) names the desk or the chat's title. */
const byTitle = (deskName: string, title: string | null, q: string) => q === "" || deskName.toLowerCase().includes(q) || (title ?? UNTITLED).toLowerCase().includes(q);

const drawerNow = () => matchMedia(DRAWER).matches;
const onDrawer = (told: () => void) => {
  const query = matchMedia(DRAWER);
  query.addEventListener("change", told);
  return () => query.removeEventListener("change", told);
};

/** The logo provider's credit, which its terms want visible wherever logos show: the bar's foot while the bar shows, else the top bar's end. */
export const Logos = ({ className }: { className: string }) => (
  <a className={className} data-eid="prov.logos" href="https://www.allinvestview.com/tools/ticker-logos/" target="_blank">
    <span className="lg-by">Logos by </span>AllInvestView
  </a>
);

export type Bar = { shown: boolean; drawer: boolean; toggle: () => void; close: () => void };

/** The bar's state: docked, the kept `taji.bar`; a drawer, this window's alone, closed at start and at every narrowing. */
export function useBar(): Bar {
  const docked = useSyncExternalStore(onSettings, () => setting<unknown>(BAR_KEY, "open") !== "closed", () => setting<unknown>(BAR_KEY, "open") !== "closed");
  const drawer = useSyncExternalStore(onDrawer, drawerNow, () => false);
  const [drawn, setDrawn] = useScoped(drawer, false);
  const shown = drawer ? drawn : docked;
  return {
    shown,
    drawer,
    toggle: () => (drawer ? setDrawn((was) => !was) : keep(BAR_KEY, docked ? "closed" : "open")),
    close: () => setDrawn(false),
  };
}

const useFolded = () => useSyncExternalStore(onSettings, () => setting<string[]>(FOLDED_KEY, NONE), () => setting<string[]>(FOLDED_KEY, NONE));
const fold = (folded: string[], id: string, on: boolean) => keep(FOLDED_KEY, on ? [...folded, id] : folded.filter((one) => one !== id));

type Props = {
  bar: Bar;
  desks: DeskRow[];
  view: View;
  onView: (view: View) => void;
  /** The Connections row's dot and tooltip lines. */
  status: { dot: Dot; lines: string[] };
  /** The session the Agent shows, if it does. */
  shown: string | null;
  /** A conversation opened or started (`null`: the Agent shown as it is), the open desk's. */
  onChat: (ask: ChatAsk | null) => void;
  /** A page's entry that opens a pane: the kind opens on the active desk. */
  onPane: (kind: string) => void;
};

export default function LeftBar(props: Props) {
  const { bar } = props;
  const still = useReducedMotion() === true;
  const nav = useRef<HTMLElement>(null);
  const modal = bar.drawer && bar.shown;
  useOverlay(bar.close, modal);
  const opened = useRef(false);
  useEffect(() => {
    if (modal) nav.current?.querySelector<HTMLElement>('button:not(:disabled):not([tabindex="-1"])')?.focus();
    else if (opened.current) document.querySelector<HTMLElement>('[data-eid="toolbar.side"]')?.focus();
    opened.current = modal;
  }, [modal]);

  if (!bar.drawer) {
    return (
      <nav ref={nav} className="side" data-eid="side" aria-label="Desks and conversations" data-open={bar.shown} inert={!bar.shown}>
        <Body {...props} />
      </nav>
    );
  }
  const slide = { duration: still ? 0 : durOf("--dur-2"), ease: "easeOut" } as const;
  return (
    <AnimatePresence>
      {bar.shown && (
        <motion.div key="scrim" className="side-scrim" data-eid="side.scrim" onClick={bar.close} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={slide} />
      )}
      {bar.shown && (
        <motion.div
          key="drawer"
          className="side-drawer"
          role="dialog"
          aria-modal="true"
          aria-label="Desks and conversations"
          initial={{ x: "-100%" }}
          animate={{ x: 0 }}
          exit={{ x: "-100%" }}
          transition={slide}
          // The window's keymap passes over a dialog's keys (`OWNED`): the drawer takes Escape and ⌘B itself.
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              bar.close();
            } else if (event.code === "KeyB" && (event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey) forwardKey(event.nativeEvent);
          }}
        >
          <nav ref={nav} className="side" data-eid="side" aria-label="Desks and conversations">
            <Body {...props} />
          </nav>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function Body({ bar, desks, view, onView, status, shown, onChat, onPane }: Props) {
  useKeymap();
  useRegistry();
  const active = desks.find((desk) => desk.active) ?? null;
  const folded = useFolded();
  const [said, say] = useSaid();
  // A chat's hand moving, for a screen reader: its row already shows it, and the visible line is for refusals.
  const [heard, hear] = useSaid();
  const [query, setQuery] = useState("");
  const agents = useNode<AgentRow[]>("agent/adapters").data ?? null;
  const saidOver = useRef(desks);
  useEffect(() => {
    if (saidOver.current === desks) return;
    saidOver.current = desks;
    say(null);
  });
  // A pick in the drawer is where the user goes: the drawer gives way to it.
  const go = (to: View) => {
    onView(to);
    if (bar.drawer) bar.close();
  };

  /** The desk is the open one when this answers true. */
  const switchTo = async (desk: DeskRow) => {
    if (folded.includes(desk.id)) fold(folded, desk.id, false);
    go("desk");
    if (desk.active) return true;
    const answer = await switchDesk(desk.id);
    if (answer.status !== 200) {
      say(refusalLine(answer.status, answer.body));
      return false;
    }
    await invalidate("ui");
    return true;
  };
  // A conversation of a desk that is not the open one: the desk first, then the ask.
  const chat = async (desk: DeskRow, ask: ChatAsk | null) => {
    if (!desk.active && !(await switchTo(desk))) return;
    if (bar.drawer) bar.close();
    onChat(ask);
  };
  const fresh = () => {
    if (active) void chat(active, freshAsk(active.id, agents));
  };
  const q = query.trim();
  const filtering = q !== "";
  // What was said in a conversation: the ones whose desk or title the search names are listed above, once.
  const found = useNode<ChatMatch[]>(q.length >= 2 ? `agent/search?q=${encodeURIComponent(q)}` : null).data;
  const deep = (found ?? []).flatMap((hit) => {
    const desk = desks.find((one) => one.id === hit.desk);
    return desk && !byTitle(nameOf(desk), hit.title, q.toLowerCase()) ? [{ hit, desk }] : [];
  });
  const deepHead = useId();
  // A drag or a Move row posts the whole order; a search hides desks, so none is dragged while one shows.
  const ids = desks.map((desk) => desk.id);
  const order = async (next: string[]) => {
    const answer = await orderDesks(next);
    if (answer.status !== 200) say(refusalLine(answer.status, answer.body));
  };
  const list = useRef<HTMLDivElement>(null);
  const reorder = useReorder({ list, axis: "y", items: ".sd-desk", head: ".sd-desk-row", ids: filtering ? [] : ids, label: (id) => { const desk = desks.find((one) => one.id === id); return desk ? nameOf(desk) : id; }, onOrder: (next) => void order(next) });

  return (
    <>
      <div className="sd-group">
        <button type="button" className="sd-row" data-eid="side.new" disabled={!active} data-tip={active ? "New conversation" : "New conversation opens on a desk"} {...(active && tipKeys("newConversation"))} onClick={fresh}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
          <span className="sd-tt">New conversation</span>
        </button>
        <div className="sd-find">
          <Search size={16} strokeWidth={1.75} aria-hidden="true" />
          <input
            type="search"
            className="sd-field sd-search"
            data-eid="side.search"
            aria-label="Search desks and conversations"
            data-tip="Search desks and conversations"
            {...tipKeys("search")}
            placeholder="Search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && query !== "") {
                event.stopPropagation();
                setQuery("");
              }
            }}
          />
        </div>
      </div>
      <div className="sd-group" onKeyDown={(event) => walk(event, ".sd-row", "y")}>
        <button type="button" className="sd-row" data-eid="side.catalog" aria-current={view === "catalog" ? "page" : undefined} data-tip="Catalog" {...tipKeys("catalog")} onClick={() => go("catalog")}>
          <span className="sd-tt">Catalog</span>
        </button>
        {pages().map((page) => {
          const off = !active;
          return (
            <button
              key={page.id}
              type="button"
              className="sd-row"
              data-eid={`side.page.${page.id}`}
              disabled={off}
              data-tip={off ? [pageTip(page.id), `${page.label} opens on a desk`].filter(Boolean).join(". ") : pageTip(page.id)}
              onClick={() => {
                onPane(page.pane);
                go("desk");
              }}
            >
              {page.Icon && <page.Icon />}
              <span className="sd-tt">{page.label}</span>
            </button>
          );
        })}
      </div>
      <div className="sd-desks" ref={list}>
        {reorder.line}
        {desks.map((desk) => {
          const [up, down] = [stepped(ids, desk.id, -1), stepped(ids, desk.id, 1)];
          return (
            <Desk
              key={desk.id}
              desk={desk}
              desks={desks}
              onPress={reorder.press(desk.id)}
              move={{ back: up && (() => void order(up)), next: down && (() => void order(down)) }}
              current={desk.active && view === "desk"}
              open={!folded.includes(desk.id)}
              query={query}
              shown={shown}
              agentName={(id) => agents?.find((one) => one.id === id)?.name ?? id}
              onFold={(on) => fold(folded, desk.id, on)}
              onSwitch={() => void switchTo(desk)}
              onChat={(ask) => void chat(desk, ask)}
              say={say}
              hear={hear}
            />
          );
        })}
        {deep.length > 0 && (
          <div className="sd-deep" role="group" aria-labelledby={deepHead} data-eid="side.search.deep" onKeyDown={(event) => walk(event, ".sd-thread", "y")}>
            <p id={deepHead} className="sd-deep-head">
              In conversations
            </p>
            {deep.map(({ hit, desk }) => {
              const title = hit.title ?? UNTITLED;
              return (
                <button
                  key={hit.session}
                  type="button"
                  className="sd-thread"
                  data-eid={`side.search.deep.${hit.session}`}
                  data-tip={`${nameOf(desk)} · ${title}`}
                  onClick={() => void chat(desk, { desk: desk.id, agent: hit.agent, session: hit.session })}
                >
                  <span className="sd-th-text">
                    <span className="sd-tt">{title}</span>
                    <span className="sd-snippet">{hit.snippet}</span>
                  </span>
                </button>
              );
            })}
          </div>
        )}
        {filtering && <p className="sd-nomatch">Nothing matches</p>}
        <NewDesk say={say} onMade={() => go("desk")} />
        <Said className="sd-said" data-eid="side.said" said={said} />
        <Said className="said-unseen" data-eid="side.heard" said={heard} />
      </div>
      <div className="sd-foot">
        <Account deskId={active?.id ?? null} go={go} status={status} />
        <IconAct label="Plugins" eid="side.apps" icon={Blocks} onClick={() => {
          openApps();
          if (bar.drawer) bar.close();
        }} />
      </div>
      {bar.shown && <Logos className="sd-logos" />}
    </>
  );
}

/** A row's menu state: ⋮ and a right-click open it; `acted` is set by a row that moves the focus itself (a field, a confirm), so the menu hands none back to ⋮. */
export function useRowMenu() {
  const [open, setOpen] = useState(false);
  const acted = useRef(false);
  return {
    open,
    setOpen: (next: boolean) => {
      if (next) acted.current = false;
      setOpen(next);
    },
    acted,
    onContextMenu: (event: MouseEvent) => {
      event.preventDefault();
      setOpen(true);
    },
  };
}

/** The Move rows of a row that can be reordered: a step back (up, left) and a step on, `null` where the row is at that end and has no row for it. */
export type Move = { back: (() => void) | null; next: (() => void) | null };

/** A row's ⋮ menu: Rename, Move up and down where the row can move that way, the row's own `children`, then its destructive act; `eid` names the row (`.menu`, `.actions`, `.rename`, `.up`, `.down`, `.remove`). */
function RowMenu({ eid, name, remove, menu, move, onRename, onRemove, children }: { eid: string; name: string; remove: string; menu: ReturnType<typeof useRowMenu>; move?: Move; onRename: () => void; onRemove: () => void; children?: ReactNode }) {
  const act = (then: () => void) => () => {
    menu.acted.current = true;
    then();
  };
  return (
    <Menu.Root open={menu.open} onOpenChange={menu.setOpen}>
      <Menu.Trigger className="sd-more" data-eid={`${eid}.menu`} aria-label={`${name} actions`} data-tip="More" tabIndex={-1}>
        <Ellipsis size={16} strokeWidth={1.75} aria-hidden="true" />
      </Menu.Trigger>
      <MenuPop align="end" data-eid={`${eid}.actions`} finalFocus={() => !menu.acted.current}>
        <Menu.Item className="tb-item" data-eid={`${eid}.rename`} onClick={act(onRename)}>
          Rename
        </Menu.Item>
        {move?.back && (
          <Menu.Item className="tb-item" data-eid={`${eid}.up`} onClick={act(move.back)}>
            Move up
          </Menu.Item>
        )}
        {move?.next && (
          <Menu.Item className="tb-item" data-eid={`${eid}.down`} onClick={act(move.next)}>
            Move down
          </Menu.Item>
        )}
        {children}
        <Menu.Item className="tb-item tb-item--down" data-eid={`${eid}.remove`} onClick={act(onRemove)}>
          {remove}
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}

/** A row's name field: Enter or a blur commits (`commit` takes the text), Escape puts the row back, and the row's button takes the focus again (`refocus`, its ref). */
export function useNaming(commit: (name: string) => void | Promise<void>, label: string, eid: string, placeholder?: string) {
  const [naming, setNaming] = useState<string | null>(null);
  const closed = useRef(false);
  /** `back`: the row's button takes the focus again (a key ended it); a blur leaves the focus where the user put it. */
  const end = (name: string, back: boolean) => {
    closed.current = back;
    setNaming(null);
    void commit(name);
  };
  return {
    open: naming !== null,
    begin: (name: string) => setNaming(name),
    // A ref callback: React calls it with null on every re-render too, which must not spend `closed`.
    refocus: (el: HTMLElement | null) => {
      if (!el) return;
      if (closed.current) el.focus();
      closed.current = false;
    },
    field:
      naming === null ? null : (
        <input
          autoFocus
          className="sd-field"
          data-eid={eid}
          aria-label={label}
          placeholder={placeholder}
          value={naming}
          onChange={(event) => setNaming(event.target.value)}
          onFocus={(event) => event.target.select()}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              closed.current = true;
              setNaming(null);
            }
            if (enter(event)) end(naming, true);
          }}
          onBlur={() => !closed.current && end(naming, false)}
        />
      ),
  };
}

/** A confirm for a destructive act: words, the refusal's sentence once the act is refused, Keep and the act. */
export function DangerConfirm({ open, onClose, eid, title, words, refused, keepWord, goWord, onGo }: { open: boolean; onClose: () => void; eid: string; title: string; words: string; refused?: SaidValue | null; keepWord: string; goWord: string; onGo: () => void }) {
  const keepIt = useRef<HTMLButtonElement>(null);
  return (
    <Alert.Root open={open} onOpenChange={(next) => !next && onClose()}>
      <Alert.Popup className="confirm" data-eid={`${eid}.confirm`} initialFocus={keepIt}>
        <Alert.Title>{title}</Alert.Title>
        <Alert.Description className="cf-said">{words}</Alert.Description>
        <Said as="p" className="cf-said sd-refused" data-eid={`${eid}.refused`} said={refused} />
        <Alert.Actions>
          <Alert.Close ref={keepIt} data-eid={`${eid}.keep`}>
            {keepWord}
          </Alert.Close>
          <Act variant="danger" eid={`${eid}.go`} onClick={onGo}>
            {goWord}
          </Act>
        </Alert.Actions>
      </Alert.Popup>
    </Alert.Root>
  );
}

/** A desk: its name switches to it, the chevron folds what it holds, its menu (⋮ or a right-click) renames or removes it, and under it its conversations, pinned first, then newest first, then the MCP sessions that acted on it. A conversation dragged among the pinned ones re-ranks it; dragged onto another desk, it moves there. */
function Desk({
  desk,
  desks,
  current,
  open,
  query,
  shown,
  agentName,
  onFold,
  onSwitch,
  onPress,
  move,
  onChat,
  say,
  hear,
}: {
  desk: DeskRow;
  /** Every desk, in the bar's order: where a conversation can move. */
  desks: DeskRow[];
  current: boolean;
  open: boolean;
  query: string;
  shown: string | null;
  agentName: (id: string) => string;
  onFold: (on: boolean) => void;
  onSwitch: () => void;
  /** A press on the name: it may lift the desk to a new place. */
  onPress: (event: PointerEvent<HTMLElement>) => void;
  move: Move;
  onChat: (ask: ChatAsk) => void;
  say: (text: string | null) => void;
  hear: (text: string | null) => void;
}) {
  const body = useId();
  const menu = useRowMenu();
  const [removing, setRemoving] = useState(false);
  const [all, setAll] = useState(false);
  const rows = useChats(desk.id);
  const clients = useNode<ClientSession[]>(open ? clientsOf(desk.id) : null).data ?? [];
  const threads = useRef<HTMLDivElement>(null);
  const pinned = rows.filter((row) => row.pinned).map((row) => row.session);
  const others = desks.filter((one) => one.id !== desk.id);

  /** A pin or move posted; each desk it touched reads its chats again. Only a refusal is said: the row's move is the answer. */
  const filed = async (path: string, body: object, touched: string[]) => {
    const answer = await verb(path, body);
    if (answer.status !== 200) return say(refusalLine(answer.status, answer.body));
    for (const one of touched) await invalidate(chatsOf(one));
  };
  const pin = (session: string, rank: number | null) => void filed("agent/pin", { desk: desk.id, session, rank }, [desk.id]);
  const moveTo = (session: string, to: string) => void filed("agent/move", { desk: desk.id, session, to }, [desk.id, to]);
  const reorder = useReorder({
    list: threads,
    axis: "y",
    items: ".sd-th[data-pinned]",
    ids: pinned,
    label: (id) => titleOf(rows.find((row) => row.session === id)!),
    onOrder: (next, moved) => pin(moved, next.indexOf(moved)),
    drop: { targets: `.sd-desk:not([data-desk="${desk.id}"])`, onDrop: (id, target) => moveTo(id, target.dataset.desk!) },
  });

  const naming = useNaming(
    async (name) => {
      if (name.trim() === "" || name === desk.name) return;
      const answer = await verb(`desk/${desk.id}/rename`, { name });
      if (answer.status !== 200) return say(refusalLine(answer.status, answer.body));
      await invalidate("desks");
    },
    "Desk name",
    `side.desk.${desk.id}.field`,
  );
  const remove = async () => {
    setRemoving(false);
    const answer = await verb(`desk/${desk.id}/delete`, {});
    if (answer.status !== 200) return say(refusalLine(answer.status, answer.body));
    await invalidate("desks");
    await invalidate("ui");
  };

  // A chat's hand moving is heard; the first sight of a chat is not.
  const states = useRef(new Map<string, string>());
  useEffect(() => {
    for (const row of rows) {
      const was = states.current.get(row.session);
      if (row.hand && was !== undefined && was !== row.hand.state) hear(`${titleOf(row)}: ${STATE_LABEL[row.hand.state]}`);
    }
    states.current = new Map(rows.map((row) => [row.session, row.hand?.state ?? ""]));
  }, [rows]);

  const q = query.trim().toLowerCase();
  const named = q === "" || nameOf(desk).toLowerCase().includes(q);
  const hits = rows.filter((row) => byTitle(nameOf(desk), row.title, q));
  if (!named && hits.length === 0) return null;
  const unfolded = open || q !== "";
  const listed = q !== "" || all ? hits : hits.slice(0, SHOWN);
  // The search names conversations only: the MCP sessions stand aside while it shows.
  const sessions = q === "" ? clients : [];

  return (
    // Arrows move within the desk's rows: its name, then its conversations.
    <div className="sd-desk" data-eid={`side.desk.${desk.id}`} data-desk={desk.id} data-open={unfolded} onKeyDown={(event) => walk(event, ".sd-name, .sd-thread, .sd-more-rows, .sd-mcp", "y")}>
      <div className="sd-desk-row" data-current={current || undefined} onContextMenu={menu.onContextMenu}>
        <button type="button" className="sd-chev" data-eid={`side.chev.${desk.id}`} aria-label={nameOf(desk)} aria-expanded={unfolded} aria-controls={body} tabIndex={-1} onClick={() => onFold(open)}>
          <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
        {naming.field ?? (
          <button
            type="button"
            className="sd-name"
            data-eid={`side.desk.${desk.id}.name`}
            aria-current={current ? "true" : undefined}
            aria-expanded={unfolded}
            aria-controls={body}
            data-tip={nameOf(desk)}
            ref={naming.refocus}
            onClick={onSwitch}
            onPointerDown={onPress}
            onKeyDown={(event) => {
              if (event.key === "ArrowRight" && !open) onFold(false);
              if (event.key === "ArrowLeft" && open) onFold(true);
            }}
          >
            <span className="sd-tt">{nameOf(desk)}</span>
          </button>
        )}
        <RowMenu eid={`side.desk.${desk.id}`} name={nameOf(desk)} remove="Remove…" menu={menu} move={move} onRename={() => naming.begin(nameOf(desk))} onRemove={() => setRemoving(true)}>
          <Menu.Item
            className="tb-item"
            data-eid={`side.desk.${desk.id}.reads`}
            onClick={() => {
              menu.acted.current = true;
              location.hash = new URLSearchParams({ reads: desk.id }).toString();
            }}
          >
            What it reads
          </Menu.Item>
        </RowMenu>
      </div>
      <div id={body} ref={threads} className="sd-threads" hidden={!unfolded}>
        {reorder.line}
        {unfolded && rows.length === 0 && sessions.length === 0 && (
          <p className="sd-none" data-eid={`side.desk.${desk.id}.none`}>
            No conversations yet
          </p>
        )}
        {unfolded &&
          listed.map((row) => {
            const at = pinned.indexOf(row.session);
            return (
              <Thread
                key={row.session}
                row={row}
                desk={desk}
                others={others}
                current={row.session === shown}
                agentName={agentName(row.agent)}
                // No drag while a search hides rows.
                onPress={q === "" ? reorder.press(row.session) : undefined}
                move={{ back: at > 0 ? () => pin(row.session, at - 1) : null, next: at >= 0 && at < pinned.length - 1 ? () => pin(row.session, at + 1) : null }}
                onPin={() => pin(row.session, at < 0 ? pinned.length : null)}
                onMove={(to) => moveTo(row.session, to)}
                onChat={onChat}
                say={say}
              />
            );
          })}
        {unfolded && q === "" && hits.length > SHOWN && (
          <button type="button" className="sd-row sd-more-rows" data-eid={`side.desk.${desk.id}.more`} aria-expanded={all} tabIndex={-1} onClick={() => setAll(!all)}>
            <span className="sd-tt">{all ? "Show fewer" : "Show more"}</span>
          </button>
        )}
        {unfolded && sessions.map((one) => <Client key={one.session} client={one} />)}
      </div>
      <DangerConfirm
        open={removing}
        onClose={() => setRemoving(false)}
        eid={`side.desk.${desk.id}`}
        title={`Remove ${nameOf(desk)}?`}
        words="The desk and everything on it go, and this cannot be undone."
        keepWord="Keep desk"
        goWord="Remove desk"
        onGo={() => void remove()}
      />
    </div>
  );
}

/** A conversation: it opens in the Agent, its menu renames it, pins or unpins it, moves it among the pinned or to another desk, or deletes it from its agent. */
function Thread({
  row,
  desk,
  others,
  current,
  agentName,
  onPress,
  move,
  onPin,
  onMove,
  onChat,
  say,
}: {
  row: ChatRow;
  desk: DeskRow;
  /** The other desks, in the bar's order. */
  others: DeskRow[];
  current: boolean;
  agentName: string;
  /** A press on the row: it may lift it to a new place or desk. */
  onPress?: (event: PointerEvent<HTMLElement>) => void;
  move: Move;
  onPin: () => void;
  onMove: (to: string) => void;
  onChat: (ask: ChatAsk) => void;
  say: (text: string | null) => void;
}) {
  const eid = `side.thread.${row.session}`;
  const menu = useRowMenu();
  const [deleting, setDeleting] = useState(false);
  const [refused, refuse] = useSaid();
  const title = titleOf(row);

  const naming = useNaming(
    async (named) => {
      // An unchanged title stores nothing; an emptied one clears the user's back to the agent's.
      if (named.trim() === (row.title ?? "").trim()) return;
      const answer = await verb("agent/rename", { desk: desk.id, session: row.session, title: named.trim() });
      if (answer.status !== 200) return say(agentSaid(answer.body, answer.status));
      await invalidate(chatsOf(desk.id));
    },
    "Chat title",
    `${eid}.field`,
    UNTITLED,
  );
  const remove = async () => {
    const answer = await verb("agent/delete", { desk: desk.id, session: row.session });
    if (answer.status !== 200) return refuse(agentSaid(answer.body, answer.status));
    setDeleting(false);
    await invalidate(chatsOf(desk.id));
    // The Agent was showing it: it starts a new chat rather than keep a deleted one.
    if (current) onChat({ desk: desk.id, agent: row.agent, fresh: true });
  };

  return (
    <div className="sd-th" data-pinned={row.pinned || undefined}>
      <div className="sd-th-row" data-current={current || undefined} onContextMenu={menu.onContextMenu}>
        {naming.field ?? (
          <button type="button" className="sd-thread" data-eid={eid} aria-current={current ? "true" : undefined} data-tip={title} tabIndex={-1} ref={naming.refocus} onPointerDown={onPress} onClick={() => onChat({ desk: desk.id, agent: row.agent, session: row.session })}>
            <img className="hand-mark" src={AGENT_LOGOS[row.agent]} alt={agentName} />
            {row.pinned && <Pin className="sd-pin" size={12} strokeWidth={1.75} role="img" aria-label="Pinned" />}
            <span className="sd-th-text">
              <span className="sd-tt">{title}</span>
              {row.hand && <HandStrip hand={row.hand} size="thread" />}
            </span>
          </button>
        )}
        <RowMenu
          eid={eid}
          name={title}
          remove="Delete…"
          menu={menu}
          move={move}
          onRename={() => naming.begin(row.title ?? "")}
          onRemove={() => {
            refuse(null);
            setDeleting(true);
          }}
        >
          <Menu.Item className="tb-item" data-eid={`${eid}.${row.pinned ? "unpin" : "pin"}`} onClick={onPin}>
            {row.pinned ? "Unpin" : "Pin"}
          </Menu.Item>
          {others.length > 0 && (
            <Menu.SubmenuRoot>
              <Menu.SubmenuTrigger className="tb-item sd-sub" data-eid={`${eid}.moveto`}>
                Move to
                <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
              </Menu.SubmenuTrigger>
              <MenuPop side="right" data-eid={`${eid}.desks`}>
                {others.map((one) => (
                  <Menu.Item key={one.id} className="tb-item" data-eid={`${eid}.moveto.${one.id}`} onClick={() => onMove(one.id)}>
                    {one.name}
                  </Menu.Item>
                ))}
              </MenuPop>
            </Menu.SubmenuRoot>
          )}
        </RowMenu>
      </div>
      <DangerConfirm open={deleting} onClose={() => setDeleting(false)} eid={eid} title={`Delete “${title}”?`} words={`Deletes the chat from ${agentName} too.`} refused={refused} keepWord="Keep chat" goWord="Delete chat" onGo={() => void remove()} />
    </div>
  );
}

/** An MCP session's row: the app's mark, its name, its act count and when it last acted; a click lists its acts, newest first, each with Undo while it is still the desk's newest change. */
function Client({ client }: { client: ClientSession }) {
  const eid = `side.mcp.${client.session}`;
  const label = client.title ?? client.name;
  const logo = client.mark === null ? undefined : AGENT_LOGOS[client.mark];
  const now = useNow(30_000);
  const count = client.acts.length;
  return (
    <Popover.Root>
      <Popover.Trigger className="sd-row sd-mcp" data-eid={eid} tabIndex={-1}>
        {logo ? <img className="hand-mark" src={logo} alt="" /> : <i className="dot" />}
        <span className="sd-th-text">
          <span className="sd-tt">{label}</span>
          <span className="sd-mcp-at">
            {count} {count === 1 ? "act" : "acts"} · {ago(client.last_at_utc * 1000, now)}
          </span>
        </span>
      </Popover.Trigger>
      <PopoverPop className="sd-mcp-pop" data-eid={`${eid}.acts`} aria-label={`${label} acts`}>
        <p className="sd-mcp-head">
          {label}
          {client.version && <span className="sd-mcp-ver">{client.version}</span>}
        </p>
        <ol className="sd-mcp-acts">
          {client.acts.map(({ seq, title, at_utc, undo }) => (
            <li key={seq} className="sd-mcp-act" data-eid={`side.mcp.act.${seq}`}>
              <span className="sd-th-text">
                <span className="sd-tt">{sentence(title)}</span>
                <span className="sd-mcp-at">{ago(at_utc * 1000, now)}</span>
              </span>
              {undo && <UndoAct undo={undo} eid="side.mcp.undo" onUndo={() => void undoChart(undo.desk, false)} />}
            </li>
          ))}
        </ol>
      </PopoverPop>
    </Popover.Root>
  );
}

/** + New desk, then its name: `desks/new` makes the new desk the active one; the page follows its frames. From a playbook
 *  lists the playbooks that carry a `## Desk`, a pick opening its requirements sheet. */
function NewDesk({ say, onMade }: { say: (text: string | null) => void; onMade: () => void }) {
  const [naming, setNaming] = useState<string | null>(null);
  const [planning, setPlanning] = useState<components["schemas"]["CatalogRow"] | null>(null);
  const playbooks = (useNode<components["schemas"]["CatalogRows"]>("catalog?kind=playbook").data?.rows ?? []).filter((row) => row.desk);
  // Two Enters inside one render both see the field unchanged.
  const posting = useRef(false);
  const create = async (name: string) => {
    if (posting.current) return;
    posting.current = true;
    try {
      const answer = await verb("desks/new", { name });
      if (answer.status !== 200) return say(refusalLine(answer.status, answer.body));
      setNaming(null);
      onMade();
      await invalidate("desks");
      await invalidate("ui");
    } finally {
      posting.current = false;
    }
  };
  if (naming === null) {
    return (
      <>
        <button type="button" className="sd-row" data-eid="side.newdesk" onClick={() => setNaming("")}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
          <span className="sd-tt">New desk</span>
        </button>
        {playbooks.length > 0 && (
          <Menu.Root>
            <Menu.Trigger className="sd-row" data-eid="side.newdesk.playbook">
              <BookOpen size={16} strokeWidth={1.75} aria-hidden="true" />
              <span className="sd-tt">From a playbook</span>
            </Menu.Trigger>
            <MenuPop>
              {playbooks.map((row) => (
                <Menu.Item key={row.id} className="tb-item" data-eid={`side.newdesk.playbook.${row.id}`} onClick={() => setPlanning(row)}>
                  {row.title}
                </Menu.Item>
              ))}
            </MenuPop>
          </Menu.Root>
        )}
        {planning && (
          <Plan
            of={{ playbook: { id: planning.id } }}
            title={planning.title}
            onClose={() => setPlanning(null)}
            onBuilt={() => {
              setPlanning(null);
              onMade();
            }}
          />
        )}
      </>
    );
  }
  return (
    <input
      autoFocus
      className="sd-field"
      data-eid="side.newdesk.name"
      aria-label="Desk name"
      placeholder="Desk name"
      value={naming}
      onChange={(event) => {
        setNaming(event.target.value);
        say(null);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          setNaming(null);
        }
        if (enter(event)) void create(naming);
      }}
      onBlur={() => naming === "" && setNaming(null)}
    />
  );
}

/** The account's menu, opening up, its trigger carrying the link's dot: Accounts, Settings, Connections (its dot and lines), then Watchlist, Alerts, the Drawings panel switch, the Accent submenu and Quit. */
function Account({ deskId, go, status }: { deskId: string | null; go: (view: View) => void; status: Props["status"] }) {
  useKeymap();
  const { ask: quit, confirm } = useQuit();
  const fires = unread(useNode<Watch[]>(deskId ? `desk/${deskId}/watches` : null).data ?? []);
  const strip = useSyncExternalStore(onSettings, () => setting<unknown>(STRIP_KEY, true) !== false);
  const picked = useSyncExternalStore(onSettings, () => setting<unknown>(ACCENT_KEY, "gold"));
  const accent = ACCENTS.find((one) => one === picked) ?? "gold";
  return (
    <>
      <Menu.Root>
        <Menu.Trigger className="select sd-account" data-eid="side.account">
          <span className="select-v">Account</span>
          <i className="sd-dot" role="img" aria-label={status.lines.join(". ")} data-eid="side.account.link" data-tip={status.lines.join("\n")} data-state={status.dot} style={{ background: `var(--${status.dot})` }} />
          <Updown />
        </Menu.Trigger>
        <MenuPop side="top" data-eid="side.account.menu">
          <Menu.Item className="tb-item" data-eid="side.account.accounts" onClick={() => go("accounts")}>
            Accounts
          </Menu.Item>
          <Menu.Item className="tb-item" data-eid="side.account.settings" onClick={() => go("settings")}>
            Settings
            <span className="tb-kb">{keyLabel("settings")}</span>
          </Menu.Item>
          <Menu.Item
            className="tb-item"
            data-eid="side.account.connections"
            data-tip={status.lines.join("\n")}
            onClick={() => go("connections")}
          >
            Connections
            <i className="sd-dot" data-eid="side.account.connections.dot" data-state={status.dot} style={{ background: `var(--${status.dot})` }} />
          </Menu.Item>
          <Menu.Item className="tb-item" data-eid="side.account.shortcuts" onClick={toggleShortcuts}>
            {SHORTCUTS.shortcuts.label}
            <span className="tb-kb">{keyLabel("shortcuts")}</span>
          </Menu.Item>
          <Menu.Separator className="tb-sep" />
          <Menu.Item className="tb-item" data-eid="side.account.watchlist" onClick={() => openPane("watchlist")}>
            Watchlist
          </Menu.Item>
          <Menu.Item className="tb-item" data-eid="side.account.alerts" onClick={() => openPane("alerts")}>
            Alerts
            {fires > 0 && <span className="sd-badge">{badge(fires)}</span>}
          </Menu.Item>
          <Menu.CheckboxItem className="tb-item tb-item--check" data-eid="side.account.drawings" checked={strip} onCheckedChange={(on) => keep(STRIP_KEY, on)}>
            <Menu.CheckboxItemIndicator className="tb-check" keepMounted>
              <Check size={16} strokeWidth={1.75} aria-hidden />
            </Menu.CheckboxItemIndicator>
            Drawings panel
          </Menu.CheckboxItem>
          <Menu.SubmenuRoot>
            <Menu.SubmenuTrigger className="tb-item sd-sub" data-eid="side.account.accent">
              Accent
              <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Menu.SubmenuTrigger>
            <MenuPop side="right" data-eid="side.account.accent.menu">
              <Menu.RadioGroup value={accent} onValueChange={(next: string) => keep(ACCENT_KEY, next)}>
                {ACCENTS.map((choice) => (
                  <Menu.RadioItem key={choice} className="tb-item tb-item--check" value={choice} data-eid={`side.account.accent.${choice}`}>
                    <Menu.RadioItemIndicator className="tb-check" keepMounted>
                      <Check size={16} strokeWidth={1.75} aria-hidden="true" />
                    </Menu.RadioItemIndicator>
                    <i className="sd-swatch" style={{ background: `var(--accent-${choice})` }} />
                    {choice[0]!.toUpperCase() + choice.slice(1)}
                  </Menu.RadioItem>
                ))}
              </Menu.RadioGroup>
            </MenuPop>
          </Menu.SubmenuRoot>
          {!onPhone() && (
            <>
              <Menu.Separator className="tb-sep" />
              <Menu.Item className="tb-item" data-eid="side.account.quit" onClick={quit}>
                Quit Taji
              </Menu.Item>
            </>
          )}
        </MenuPop>
      </Menu.Root>
      {confirm}
    </>
  );
}
