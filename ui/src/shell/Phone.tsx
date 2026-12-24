// The phone's arrangement of the frame (`compact.ts`), its visual contract `ui/mock/phone/skeleton.html`: the header (the
// front chart's symbol over its price, the layout picker), the strip naming the layout's panes and the answers, one pane in front, and
// the bar (Desk, Positions, the agent's orb raised at its centre, Chats, More) with what the agent has to say on one
// chip over the orb. Which pane is in front is the phone's own: the layout's focus is never written from here. Theatre
// is the front pane alone, its symbol and Exit over it.
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import { ChartCandlestick, ChevronRight, List, Lock, Menu as MenuGlyph, MessageSquare, Plus, Shrink } from "lucide-react";
import { useEffect, useLayoutEffect, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { invalidate, SourceMark, switchDesk, useDayQuote, useDisplayTz, useNode, type LinkNode, type ToolbarProps, type View } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import { Reloadable } from "../failed";
import { kernelNow, refuse, Slot, unlockAgain } from "@taji/plugin/window";
import { percent } from "@taji/kit/book/rows";
import { ago } from "@taji/kit/news/rows";
import { textOf } from "@taji/kit/state/item";
import { priceOf } from "@taji/kit/state/quote";
import { clockIn, useNow } from "@taji/kit/state/time";
import { said } from "@taji/kit/trade/refusal";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Updown } from "@taji/kit/ui/Select";
import { LINK, useLink } from "@taji/kit/state/link";
import type { DeskRow, LayoutNode, LayoutRow } from "@taji/kit/shell/layout";
import { useChat } from "../agent/Chat";
import { freshAsk, useChats, type ChatAsk } from "../agent/chats";
import { STATE_LABEL, type Hand } from "../link/flows";
import type { AgentRow } from "../link/Ask";
import { PhoneAnswers } from "./Answers";
import { askApprovals, useAsked } from "./Approvals";
import { openApps } from "./apps/store";
import { pickLayout } from "./LayoutTabs";
import { followedChartOf, intoView, panesOf, tabWord } from "./layout";
import NotBuilt from "./NotBuilt";
import { LiveOrb } from "./Orb";
import { UpdateLine, VaultClock } from "./Toolbar";
import type { Tab } from "./tab";
import "./compact.css";

/** The pane in front: the phone's pick while the layout holds it, else the layout's focused pane. */
export function frontOf(node: LayoutNode | undefined, picked: number | null): number | null {
  if (node?.layout.kind !== "tree") return null;
  const ids = panesOf(node.layout.value.root);
  return picked !== null && ids.includes(picked) ? picked : node.layout.value.focused;
}

/** The chart the header and the panes follow with `front` in front: itself when a chart, else the one it follows. */
export const frontChartOf = (node: LayoutNode, front: number): number | null =>
  node.panes.find((pane) => pane.paneId === front)?.kind === "chart" ? front : followedChartOf(node, front);

/** What the orb says, the first that holds: the link's words while down, what needs the user, the agent working; at rest nothing. */
export type Said = { kind: "link" | "needs" | "working" | "rest"; words: string };

export function attention({ down, needs, working, busy }: { down: string | null; needs: number; working: Hand | undefined; busy: boolean }): Said {
  if (down) return { kind: "link", words: down };
  if (needs > 0) return { kind: "needs", words: `Needs you · ${needs}` };
  if (working || busy) return { kind: "working", words: working?.last ? `Working: ${working.last.text}` : "Working" };
  return { kind: "rest", words: "" };
}

/** The screen stays on while Desk shows a chart in front. */
export const holdsScreen = (deskShown: boolean, node: LayoutNode | undefined, front: number | null) =>
  deskShown && front !== null && node?.panes.find((pane) => pane.paneId === front)?.kind === "chart";

/** The front chart's symbol. */
const useSymbol = (chart: string | null) => useNode<{ symbol?: string | null }>(chart && `${chart}/view`).data?.symbol ?? null;

/** The symbol's price beside its day's change (`priceOf`), whose it is, and how late where the kernel says it is delayed; while the link is
 *  down, the figures stale or its feed lapsed, the last and the time it was seen. */
function Last({ symbol }: { symbol: string | null }) {
  const day = useDayQuote(symbol);
  const link = useLink();
  const old = link.state !== "on" || link.stale || day?.lapsed !== undefined;
  const zone = useDisplayTz();
  if (day?.last == null) return null;
  const at = day.as_of == null ? null : clockIn(zone)(day.as_of * 1000);
  return (
    <span className="cf-px num">
      <span>{old ? day.last : priceOf(day)}</span>
      {old ? at && <span className="cf-age">as of {at}</span> : day.change_pct !== null && <span data-sign={day.change_pct.startsWith("-") ? "down" : "up"}>{percent(Number(day.change_pct))}</span>}
      <SourceMark plain eid="ph.header.source" product="quotes" item={symbol} by={[day.provider]} delay={day.delayed ? (day.delay ?? { provider: null, delay_s: null }) : null} />
    </span>
  );
}

/** The header on Desk: the front chart's symbol (the chart's own search) over its last price, and the layout picker. */
export function Header({ deskId, desks, layouts, chart, props }: { deskId: string; desks: DeskRow[]; layouts: LayoutRow[] | undefined; chart: string | null; props: ToolbarProps }) {
  const symbol = useSymbol(chart);
  const desk = desks.find((one) => one.id === deskId);
  const layout = layouts?.find((row) => row.active);
  return (
    <Toolbar.Root className="cf-head" data-eid="ph.header" aria-label="Symbol and layout">
      <div className="cf-sym" data-eid="ph.header.symbol">
        <Slot name="toolbar.left@1" {...props} />
        <Last symbol={symbol} />
      </div>
      <Picker deskId={deskId} desks={desks} rows={layouts}>
        <span className="cf-pick-v">
          {desk?.name ?? "Untitled desk"} · {layout?.name ?? "Layout"}
        </span>
      </Picker>
    </Toolbar.Root>
  );
}

/** Theatre: the front pane alone while `allowed`, its chrome gone (`html[data-theatre]`). Expand pushes one history
 *  entry, so Back leaves it as Exit does and a sheet opened in it stacks over it. In and out, the chrome slides by a view
 *  transition named only for that change (`html.cf-thv`); none under reduced motion. */
export function useTheatre(allowed: boolean) {
  const [on, setOn] = useState(false);
  const theatre = on && allowed;
  useLayoutEffect(() => {
    document.documentElement.toggleAttribute("data-theatre", theatre);
    return () => document.documentElement.removeAttribute("data-theatre");
  }, [theatre]);
  const turn = (next: boolean) => {
    const go = () => flushSync(() => setOn(next));
    // Safari before 18 has no view transitions.
    if (!("startViewTransition" in document) || matchMedia("(prefers-reduced-motion: reduce)").matches) return go();
    const root = document.documentElement;
    root.classList.add("cf-thv");
    void document.startViewTransition(go).finished.finally(() => root.classList.remove("cf-thv"));
  };
  useEffect(() => {
    if (!on) return;
    const back = () => !history.state?.theatre && turn(false);
    addEventListener("popstate", back);
    return () => removeEventListener("popstate", back);
  }, [on]);
  const expand = () => {
    history.pushState({ theatre: true }, "");
    turn(true);
  };
  const exit = () => (history.state?.theatre ? history.back() : turn(false));
  return { theatre, expand, exit };
}

/** In theatre the front chart's symbol over its last price, and Exit: floating on a chart's plot, a row of its own over
 *  any other pane. */
export function Theatre({ chart, over, onExit }: { chart: string | null; over: boolean; onExit: () => void }) {
  const symbol = useSymbol(chart);
  return (
    <div className="cf-th" data-eid="ph.theatre" data-over={over || undefined}>
      <span className="cf-thsym" data-eid="ph.theatre.symbol">
        <b>{symbol && textOf(symbol)}</b>
        <Last symbol={symbol} />
      </span>
      <button type="button" className="cf-exit" data-eid="ph.theatre.exit" aria-label="Exit full view" onClick={onExit}>
        <Shrink size={16} strokeWidth={1.75} aria-hidden="true" />
      </button>
    </div>
  );
}

/** A desk's attention in words: its chats' most pressing hand, none while every chat rests. */
function DeskWord({ desk }: { desk: DeskRow }) {
  const hands = useChats(desk.id).flatMap((row) => (row.hand ? [row.hand.state] : []));
  const state = (["asking", "needs_you", "failed", "working"] as const).find((one) => hands.includes(one));
  return state ? <span className="cf-item-sub">{STATE_LABEL[state]}</span> : null;
}

/** Makes `desk` the open one; the kernel's refusal is said as a notice. True when the desk is open. */
async function switchTo(desk: DeskRow): Promise<boolean> {
  if (desk.active) return true;
  const answer = await switchDesk(desk.id);
  if (answer.status !== 200) {
    refuse({ account: "Taji", line: `Switch to ${desk.name ?? "Untitled desk"}`, words: said(answer.body) });
    return false;
  }
  await invalidate("ui");
  return true;
}

/** The active desk's layouts first, then the desks. */
function Picker({ deskId, desks, rows, children }: { deskId: string; desks: DeskRow[]; rows: LayoutRow[] | undefined; children: ReactNode }) {
  return (
    <Menu.Root>
      <Toolbar.Button render={<Menu.Trigger />} className="cf-pick" data-eid="ph.header.picker">
        {children}
        <Updown />
      </Toolbar.Button>
      <MenuPop align="end" className="cf-menu" data-eid="ph.header.picker.menu">
        <Menu.Group>
          <Menu.GroupLabel className="cf-sec">Layouts</Menu.GroupLabel>
          {(rows ?? []).map((row) => (
            <Menu.Item key={row.id} className="tb-item" data-eid={`ph.layout.${row.id}`} aria-current={row.active || undefined} onClick={() => void pickLayout(deskId, row.id)}>
              {row.name}
            </Menu.Item>
          ))}
        </Menu.Group>
        <Menu.Separator className="tb-sep" />
        <Menu.Group>
          <Menu.GroupLabel className="cf-sec">Desks</Menu.GroupLabel>
          {desks.map((one) => (
            <Menu.Item key={one.id} className="tb-item cf-desk" data-eid={`ph.desk.${one.id}`} aria-current={one.active || undefined} onClick={() => void switchTo(one)}>
              <span>{one.name ?? "Untitled desk"}</span>
              <DeskWord desk={one} />
            </Menu.Item>
          ))}
        </Menu.Group>
      </MenuPop>
    </Menu.Root>
  );
}

/** The layout's panes by name, tap only: the one in front marked; then the answers (`Answers.tsx`). */
export function Strip({ deskId, node, front, onFront }: { deskId: string; node: LayoutNode; front: number | null; onFront: (paneId: number) => void }) {
  const ids = node.layout.kind === "tree" ? panesOf(node.layout.value.root) : [];
  return (
    <nav className="cf-strip" data-eid="ph.strip" aria-label="Panes and answers">
      {ids.map((id) => (
        <button key={id} type="button" data-eid={`ph.strip.${id}`} aria-current={id === front} ref={id === front ? intoView : undefined} onClick={() => onFront(id)}>
          {tabWord(node, id)}
        </button>
      ))}
      <PhoneAnswers deskId={deskId} node={node} />
    </nav>
  );
}

/** The orb's words and count from the state already read: the link, the pending approvals, the hands and the chat. */
export function useSaid(): { said: Said; needs: number } {
  const { state } = useLink();
  const down = state === "on" ? null : LINK[state];
  const now = kernelNow() / 1000;
  const needs = (useNode<{ state: string; expires_at: number }[]>("approvals").data ?? []).filter((one) => one.state === "pending" && one.expires_at > now).length;
  const working = useNode<{ hands?: Hand[] }>("agent").data?.hands?.find((hand) => hand.state === "working");
  const busy = useChat().chat.busy;
  return { said: attention({ down, needs, working, busy }), needs };
}

/** The chip over the orb: unreachable or working it shows the conversation, needing the user the approvals, whose column takes its place. */
export function Chip({ said, onConversation }: { said: Said; onConversation: () => void }) {
  const asked = useAsked();
  if (said.kind === "rest" || asked) return null;
  return (
    <div className="cf-float">
      <button type="button" className="cf-chip" data-eid="ph.chip" data-kind={said.kind} onClick={() => (said.kind === "needs" ? askApprovals(true) : onConversation())}>
        {said.kind === "needs" && <i className="cf-mark" />}
        <span>{said.words}</span>
      </button>
    </div>
  );
}

const TABS: { tab: Tab; word: string; Icon: typeof List }[] = [
  { tab: "desk", word: "Desk", Icon: ChartCandlestick },
  { tab: "positions", word: "Positions", Icon: List },
  { tab: "chats", word: "Chats", Icon: MessageSquare },
  { tab: "more", word: "More", Icon: MenuGlyph },
];

/** The bar: the four tabs worded, the orb raised between Positions and Chats, the chip over the chart's time axis. */
export function Bar({ tab, onTab, onConversation }: { tab: Tab; onTab: (tab: Tab) => void; onConversation: () => void }) {
  const { said, needs } = useSaid();
  const button = ({ tab: one, word, Icon }: (typeof TABS)[number]) => (
    <button key={one} type="button" data-eid={`ph.tab.${one}`} aria-current={one === tab ? "page" : "false"} onClick={() => onTab(one)}>
      <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
      {word}
    </button>
  );
  return (
    <div className="cf-bar">
      <Chip said={said} onConversation={onConversation} />
      <nav className="cf-tabs" data-eid="ph.tabs" aria-label="Taji">
        {TABS.slice(0, 2).map(button)}
        <button type="button" className="cf-orb" data-eid="ph.orb" data-kind={said.kind} aria-label={said.words || "Ask your agent"} onClick={onConversation}>
          <LiveOrb size={56} live working={said.kind === "working"} link={said.kind === "link"} />
          {said.kind === "needs" && (
            <b className="cf-badge num" aria-hidden="true">
              {needs}
            </b>
          )}
        </button>
        {TABS.slice(2).map(button)}
      </nav>
    </div>
  );
}

/** The chip alone, where no bar is drawn (a phone on its side, theatre). */
export const LoneChip = ({ onConversation }: { onConversation: () => void }) => <Chip said={useSaid().said} onConversation={onConversation} />;

/** One desk's chats under its name, in the kernel's order (pinned, then newest first). */
function DeskChats({ desk, onChat }: { desk: DeskRow; onChat: (desk: DeskRow, ask: ChatAsk) => void }) {
  const rows = useChats(desk.id);
  const now = useNow(30_000);
  if (rows.length === 0) return null;
  return (
    <section className="cf-group" aria-label={desk.name ?? "Untitled desk"}>
      <h2 className="cf-sec">{desk.name ?? "Untitled desk"}</h2>
      {rows.map((row) => (
        <button key={row.session} type="button" className="cf-row" data-eid={`ph.chats.${row.session}`} onClick={() => onChat(desk, { desk: desk.id, agent: row.agent, session: row.session })}>
          <span className="cf-row-main">
            <b>{row.title ?? "Untitled chat"}</b>
            <span className="cf-item-sub">{row.hand?.last?.text ?? (row.at ? ago(Date.parse(row.at), now) : "")}</span>
          </span>
          {row.hand && (row.hand.state === "asking" || row.hand.state === "needs_you") && <i className="cf-mark" aria-label={STATE_LABEL[row.hand.state]} />}
        </button>
      ))}
    </section>
  );
}

/** Chats: New chat at the head, then per desk its chats. A chat of another desk opens that desk first. */
export function Chats({ desks, onChat }: { desks: DeskRow[]; onChat: (ask: ChatAsk | null) => void }) {
  const agents = useNode<AgentRow[]>("agent/adapters").data ?? null;
  const active = desks.find((desk) => desk.active) ?? null;
  const chat = async (desk: DeskRow, ask: ChatAsk | null) => {
    if (await switchTo(desk)) onChat(ask);
  };
  return (
    <div className="cf-list" data-eid="ph.pane.chats">
      {active && (
        <button type="button" className="cf-new" data-eid="ph.chats.new" onClick={() => void chat(active, freshAsk(active.id, agents))}>
          <Plus size={16} strokeWidth={1.75} aria-hidden="true" />
          New chat
        </button>
      )}
      {desks.map((desk) => (
        <DeskChats key={desk.id} desk={desk} onChat={(one, ask) => void chat(one, ask)} />
      ))}
    </div>
  );
}

/** More: the window's other places, each its existing view, then the toolbar's notes (the vault's lock, an update) when set. */
export function More({ onView }: { onView: (view: View) => void }) {
  const link = useNode<LinkNode>("link").data;
  const rows: { eid: string; word: string; sub?: string; go: () => void }[] = [
    { eid: "accounts", word: "Accounts", go: () => onView("accounts") },
    { eid: "connections", word: "Connections", go: () => onView("connections") },
    { eid: "catalog", word: "Catalog", go: () => onView("catalog") },
    { eid: "plugins", word: "Plugins", go: openApps },
    // Remote Control lives on Connections; Settings is its own view, as the window's settings key opens it.
    { eid: "settings", word: "Settings", go: () => onView("settings") },
    { eid: "remote", word: "Remote Control", sub: "Your device stays awake while plugged in", go: () => onView("connections") },
  ];
  return (
    <div className="cf-list" data-eid="ph.pane.more">
      {rows.map((row) => (
        <button key={row.eid} type="button" className="cf-row" data-eid={`ph.more.${row.eid}`} onClick={row.go}>
          <span className="cf-row-main">
            <span>{row.word}</span>
            {row.sub && <span className="cf-item-sub">{row.sub}</span>}
          </span>
          <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      ))}
      {link?.vault?.state === "locked" && (
        <button type="button" className="cf-row" data-eid="ph.more.vault" onClick={() => unlockAgain()}>
          <span className="cf-row-main">
            <span>Vault locked — unlock</span>
          </span>
          <Lock size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      )}
      <VaultClock link={link} />
      <UpdateLine />
    </div>
  );
}

/** The header's line off Desk: what the tab or page shows. */
export const Title = ({ words }: { words: string }) => (
  <header className="cf-head" data-eid="ph.header">
    <h1 className="cf-title">{words}</h1>
  </header>
);

/** Positions: the book chip (the book's `toolbar.trade@1` fill, as the window's toolbar draws it) over the Positions and
 *  orders pane, which on the phone is at Everything. */
export function Positions({ deskId, chart, props }: { deskId: string; chart: string | null; props: ToolbarProps }) {
  const book = panes().find((pane) => pane.kind === "book");
  return (
    <div className="cf-pane" data-eid="ph.pane.positions">
      <Toolbar.Root aria-label="Book">
        <Slot name="toolbar.trade@1" {...props} />
      </Toolbar.Root>
      {book ? (
        <Reloadable key="book">
          <book.Body deskId={deskId} chart={chart} place={`${deskId}/positions`} paneId={-1} active maximized={false} onMaximize={null} linked={false} />
        </Reloadable>
      ) : (
        <NotBuilt />
      )}
    </div>
  );
}
