// The frame: the left bar (`LeftBar`) beside the top bar and the canvas (`Canvas`, the dock at its right). Plugins fill
// the toolbar (`Slot`). The toolbar's symbol and the keys act on the focused chart, through its head's
// tools where it has one (`w.<pane>.<tool>`); the window holds only what is ephemeral (the focused pane maximized).
// The conversation is one child of the frame under the desk's `<Chat>`, floating or over its `agent` pane's slot
// (`agent/place.ts`), so it draws over pages and a change of place never remounts it; while it is not on screen, the
// window's composer (`Prompt`) at the canvas's foot asks it.
// Compact (`compact.ts`) it is the phone's arrangement (`Phone.tsx`): no left bar, toolbar, dock or composer; one pane in
// front under a header and the pane strip, over the bar with the agent's orb; in theatre (its Maximize) and on its side,
// the front pane alone under the orb's chip. There the conversation is the sheet's, open while it would float.
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { late, say, sayRefused, useConnection, useNode, useStage, type LinkNode, type View, run } from "@taji/plugin";
import { sayLine, undoChart, useBookAccount, stageState } from "@taji/plugin/window";
import { DIGIT } from "@taji/kit/chart/interval";
import { TICKET } from "@taji/kit/trade/ticket";
import { bindShell, PaneShown } from "@taji/plugin/host";
import AccountsPage from "../accounts/Page";
import CatalogPage from "../catalog/Page";
import Agent from "../agent/Agent";
import Chat from "../agent/Chat";
import { Island } from "../agent/takeaway/Takeaway";
import { askPrompt, drawnComposer } from "../agent/composer";
import { toggleVoice } from "../agent/VoiceLayer";
import { agentWindow, onAskedOut } from "../agent/popout";
import { keepAgentAt, showAgent, takeHandChat, useAgentAt, useHandChat, usePlacedPane } from "../agent/place";
import { freshAsk, type ChatAsk } from "../agent/chats";
import type { AgentRow } from "../link/Ask";
import Ticket from "../trade/Ticket";
import "./frame.css";
import Canvas from "./Canvas";
import { openAnswer } from "./Answers";
import Prompt from "./Prompt";
import Dock, { askDock } from "./Dock";
import { bindKeys, fullscreen } from "@taji/kit/shell/keys";
import { bareIndicator, pluginOf, revertBase, toggleTable } from "./Fault";
import { closeTopmost } from "@taji/plugin/host";
import { addLayout, stepLayout } from "./LayoutTabs";
import type { LayoutRow } from "@taji/kit/shell/layout";
import { chartStepOf, closePaneAct, focusedChartOf, focusedPaneOf, focusPane, headTool, keepAnswer, openKind, panesOf, refusedLine, showKind, splitRightAct } from "./layout";
import type { LayoutNode } from "@taji/kit/shell/layout";
import NoDesk from "@taji/kit/ui/NoDesk";
import { status, type Feed } from "./status";
import Announce from "./Announce";
import type { components } from "@taji/wire";
import LeftBar, { useBar } from "./LeftBar";
import type { DeskRow } from "@taji/kit/shell/layout";
import Opening from "./Opening";
import Tip from "@taji/kit/shell/Tip";
import Toolbar from "./Toolbar";
import ShortcutSheet, { toggleShortcuts } from "./ShortcutSheet";
import { useCompact } from "@taji/kit/shell/compact";
import { reachLine, useLink } from "@taji/kit/state/link";
import { Bar as PhoneBar, Chats, frontChartOf, frontOf, Header, holdsScreen, LoneChip, More, Positions, Strip, Theatre, Title, useTheatre } from "./Phone";
import { useWakeLock } from "./wakeLock";
import { showTab, useTab, type Tab } from "./tab";
import { useWarm } from "./warm";

// Loaded when first shown: the first load stays without the page.
const Connections = late(() => import("../connections/Page"));
const Settings = late(() => import("../settings/Page"));
/** By their row's word; the phone's Remote Control row opens Connections. */
const PAGES = { connections: Connections.load, remote: Connections.load, settings: Settings.load };

/** The stage under a page: out of the flow at the card's own size, so no pane resizes. */
const UNDER: CSSProperties = { position: "absolute", inset: 0, visibility: "hidden" };

const click = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`)?.click();

type Shown = Pick<LayoutNode["panes"][number], "paneId" | "kind" | "props" | "origin" | "state">;

/** What ⌘⌥G, ⌘⌥R and ⌘⌥V act on: `base` lists and seats its versions, `trigger` opens them, `pane` a written plugin's pane;
 *  `ambiguous` a chart whose legend names no one custom. */
export type WrittenTarget = { base: string; trigger: HTMLElement | null; pane?: { paneId: number; state?: string | null } } | { ambiguous: true };

/** The written tool a pane shows: a written plugin's product, a `taji.card` over a Desk custom's source, or on a chart the custom
 *  of the focused legend row, else of its one faulted row; a live custom is never guessed. Null for any other pane. */
function writtenIn(deskId: string, pane: Shown): WrittenTarget | null {
  const drawn = document.querySelector<HTMLElement>(`[data-pane-id="${pane.paneId}"]`);
  const trigger = drawn?.querySelector<HTMLElement>('[data-eid="pane.reach"]') ?? null;
  const id = pluginOf(pane);
  if (id) return { base: `plugins/${id}`, trigger, pane: { paneId: pane.paneId, state: pane.state } };
  const custom = pane.kind === "taji.card" ? bareIndicator(pane.props) : null;
  if (custom) return { base: `desk/${deskId}/indicators/${custom}`, trigger };
  if (pane.kind !== "chart" || !drawn) return null;
  const rows = [...drawn.querySelectorAll<HTMLElement>("[data-versions-base]")];
  if (rows.length === 0) return null;
  const faulted = rows.filter((row) => row.dataset.fault === "true");
  const row = rows.find((one) => one.contains(document.activeElement)) ?? (faulted.length === 1 ? faulted[0] : undefined);
  return row ? { base: row.dataset.versionsBase!, trigger: row.querySelector<HTMLElement>('[data-eid="pane.legend.versions"]') } : { ambiguous: true };
}

/** On the Catalog, its focused `yours` row; on a desk, the open answer, which floats over the grid and is no pane of its layout,
 *  when it shows a written tool, else the layout's focused pane. */
export function writtenTarget(view: View, deskId: string | null, layout: LayoutNode | undefined): WrittenTarget | null {
  if (view === "catalog") {
    const row = document.activeElement?.closest<HTMLElement>('[data-eid="catalog"] [data-versions-base]');
    return row ? { base: row.dataset.versionsBase!, trigger: row.querySelector<HTMLElement>('[data-eid^="catalog.versions."]') } : null;
  }
  if (!deskId || !layout) return null;
  const answer = openAnswer() ? layout.answers?.find((one) => one.pane_id === layout.shown) : undefined;
  const shown = answer && writtenIn(deskId, { paneId: answer.pane_id, kind: answer.kind, props: answer.props, origin: answer.origin, state: answer.state });
  if (shown) return shown;
  const focused = focusedPaneOf(layout.layout);
  const pane = layout.panes.find((one) => one.paneId === focused);
  return pane ? writtenIn(deskId, pane) : null;
}

/** Escape with no overlay open: a page gives way to the desk. */
export function leavePage({ view, onView }: { view: View; onView: (view: View) => void }): boolean {
  if (view === "desk") return false;
  onView("desk");
  return true;
}

export default function Frame({
  desks,
  link,
  linkRefused,
  view,
  onView,
  undecided,
  refused,
}: {
  desks: DeskRow[];
  link: LinkNode | undefined;
  /** The kernel's refusal of `link` with no accounts in hand: the toolbar's account says so. */
  linkRefused: Error | null;
  view: View;
  onView: (view: View) => void;
  /** The view waits on `desks` and `link` (`Shell`): the chrome alone, nothing of a desk, so a first run never flashes one. */
  undecided: boolean;
  /** The kernel's refusal of `desks`, said where the desk would be. */
  refused: Error | null;
}) {
  const active = desks.find((desk) => desk.active) ?? null;
  const account = useBookAccount();
  const layout = useNode<LayoutNode>(active ? `desk/${active.id}/layout` : null);
  const layouts = useNode<LayoutRow[]>(active ? `desk/${active.id}/layouts` : null);
  const compact = useCompact();
  // Figures read stale while the link is down or its last frame is old (`compact.css`); the window says so in words too.
  const reach = useLink();
  const unreached = reachLine(reach, "Figures may be old.");
  const tab = useTab();
  // The phone's pane in front, its own pick (`Strip`); the layout's focused pane until one is picked.
  const [picked, setPicked] = useState<number | null>(null);
  const front = compact ? frontOf(layout.data, picked) : null;
  const followed = !layout.data ? null : front !== null ? frontChartOf(layout.data, front) : focusedChartOf(layout.data);
  const focusedChart = active && followed !== null ? `desk/${active.id}/chart/${followed}` : null;
  const desk = view === "desk";
  // On the phone the desk shows on Desk alone, and always on its side.
  const deskShown = desk && (compact !== "compact" || tab === "desk");
  useWakeLock(holdsScreen(deskShown, layout.data, front));
  const { theatre, expand, exit } = useTheatre(compact === "compact" && deskShown);
  const enabled = desk && active !== null;
  // While the view is undecided, the frame holds nothing of a desk.
  const bare = undecided;
  useWarm(PAGES, !bare && (active === null || layout.data !== undefined || layout.error !== null));
  const named = desk ? active?.name : ({ connections: "Connections", settings: "Settings", accounts: "Accounts", catalog: "Catalog" } as Record<string, string>)[view];
  useEffect(() => {
    document.title = named ? `${named} · Taji` : "Taji";
  }, [named]);

  const agentAt = useAgentAt();
  // An `agent` pane the desk view shows draws it whatever `taji.agent` says, unless its own window holds it; the phone's
  // sheet shows it only as it would float.
  const shown = (usePlacedPane(true) !== null && agentAt !== "window" && !compact) || agentAt === "float";
  // The left bar's conversations: the ask is the Agent's to run (here or in its own window), and the Agent shown.
  const [chatAsk, setChatAsk] = useState<ChatAsk | null>(null);
  const [shownChat, setShownChat] = useState<string | null>(null);
  // The conversation where it last was: its pane while the layout shows one, else its own window, else it floats. A
  // composer's Send, the toolbar's agent chip and a page's Ask all show it so.
  const showConversation = () => {
    if (agentAt === "window") return void agentWindow()?.open();
    if (!shown) showAgent("float");
  };
  // The dock's Agent app with no `agent` pane drawn: the float, shown or hidden.
  const toggleConversation = () => (agentAt === "float" ? showAgent("") : showConversation());
  const askChat = (ask: ChatAsk | null) => {
    if (ask && agentAt === "window") return void agentWindow()?.ask(ask);
    if (ask) setChatAsk(ask);
    showConversation();
  };
  const handChat = useHandChat();
  useEffect(() => {
    if (!handChat || !active) return;
    const next = takeHandChat();
    if (next) askChat({ desk: active.id, agent: next.agent, session: next.session });
  }, [handChat, active?.id]);
  // Shown, the conversation's composer takes the focus the window's held; one not yet started focuses its own on mount.
  // Read while rendering: the commit that shows it removes the window's composer, and its focus with it.
  const wasShown = useRef(shown);
  const promptHeld = shown && !wasShown.current && document.activeElement?.closest(".prompt") != null;
  useEffect(() => {
    if (promptHeld) requestAnimationFrame(() => drawnComposer("field")?.focus());
    wasShown.current = shown;
  }, [shown]);
  // Kept in its own window at the start, it opens again; that window's close docks it back here, or its Close hid it.
  useEffect(() => {
    const popout = agentWindow();
    if (!popout) return;
    void popout.docks("desk");
    if (agentAt === "window") void popout.open();
    // The window is already closed: only the setting moves.
    const offBack = popout.on((docked) => keepAgentAt(docked ? "float" : ""));
    // The link sheet's "Ask Agent": the same act as the Agent's own Pop out.
    const offOut = onAskedOut(popout, () => showAgent("window"));
    return () => {
      offBack();
      offOut();
      void popout.docks(null);
    };
  }, []);

  // A drawing an import ref asked for lapses off the desk view and on another desk.
  useEffect(() => {
    if (view !== "desk") void run("chart.wantSelected@1", null);
  }, [view]);
  const deskOn = active?.id;
  const lapsedOn = useRef(deskOn);
  useEffect(() => {
    if (lapsedOn.current === deskOn) return;
    lapsedOn.current = deskOn;
    void run("chart.wantSelected@1", null);
  }, [deskOn]);
  useEffect(() => () => void run("chart.wantSelected@1", null), []);

  // The Maximize chart: the focused pane takes the canvas while the layout holds more than one.
  const panes = layout.data?.layout.kind === "tree" ? panesOf(layout.data.layout.value.root).length : 0;
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (panes < 2) setMaximized(false);
  }, [panes]);
  const max = maximized && panes > 1;
  const liveness = useNode<{ state: Feed; upstreams: components["schemas"]["Fed"][] }>("data/liveness").data;
  const feed = liveness?.state ?? "none";
  const connection = useConnection();
  const stage = useStage();
  const venue = Object.keys(link?.venues ?? {})[0] ?? account?.brokerage ?? "no venue";
  const said = status({
    venue,
    // The line names a venue, so it says that venue's rows in the stage; the book alone is only ever a bound row.
    state: stageState(link?.accounts ?? [], stage, venue) ?? account?.state ?? "unbound",
    feed,
    open: connection === "open",
  });

  const bar = useBar();

  // Bound once, the listener reads what is current at the keypress; the chart
  // keys act only on a desk's panes on screen.
  const agents = useNode<AgentRow[]>("agent/adapters").data ?? null;
  const now = useRef({ view, onView, deskId: null as string | null, chart: focusedChart, layout: layout.data, layouts: layouts.data, panes, max, bar, agents, askChat });
  now.current = { view, onView, deskId: enabled ? active.id : null, chart: focusedChart, layout: layout.data, layouts: layouts.data, panes, max, bar, agents, askChat };
  /** `openKind` or `showKind` on the desk on screen, a refusal said in the host's note. */
  const onKind = (open: typeof openKind) => (kind: string) => {
    const { deskId, layout } = now.current;
    if (deskId) void open(deskId, kind, layout).then((line) => line && sayRefused(line));
  };
  /** A page's entry that opens a pane: the dock's toggle on a desk's own view, else the pane shown, never closed on the way in from another view. */
  const onPane = (kind: string) => {
    if (active) void (view === "desk" ? openKind : showKind)(active.id, kind, layout.data).then((line) => line && sayRefused(line));
  };
  useEffect(() => bindShell({ openPane: onKind(showKind), openView: (next) => now.current.onView(next) }), []);
  useEffect(
    () =>
      bindKeys({
        interval: (key) => now.current.deskId && headTool(now.current.chart, "interval")?.dispatchEvent(new CustomEvent(DIGIT, { detail: key })),
        symbol: () => now.current.deskId && click("toolbar.symbol"),
        prompt: askPrompt,
        // The open answer floats over the grid: it is the pane the trader is looking at.
        askPane: () => {
          const pane = now.current.layout && focusedPaneOf(now.current.layout.layout);
          const ask = openAnswer()?.querySelector<HTMLElement>('[data-eid="pane.ask"]') ?? (pane == null ? null : document.querySelector<HTMLElement>(`[data-pane-id="${pane}"] [data-eid="pane.ask"]`));
          if (now.current.deskId) ask?.click();
        },
        showTable: () => {
          const { view, deskId, layout } = now.current;
          const target = writtenTarget(view, deskId, layout);
          const pane = target && "pane" in target ? target.pane : undefined;
          if (deskId && pane?.state === "fault") toggleTable(deskId, pane.paneId);
        },
        revert: () => {
          const { view, deskId, layout } = now.current;
          const target = writtenTarget(view, deskId, layout);
          if (target && "ambiguous" in target) say("Focus a custom indicator's row to revert it");
          else if (target) void revertBase(target.base).then(({ line, seated }) => sayLine(line, seated));
        },
        versions: () => {
          const { view, deskId, layout } = now.current;
          const target = writtenTarget(view, deskId, layout);
          if (target && "ambiguous" in target) say("Focus a custom indicator's row to open its versions");
          else target?.trigger?.click();
        },
        indicators: () => now.current.deskId && headTool(now.current.chart, "indicators")?.click(),
        voice: toggleVoice,
        alert: () => now.current.deskId && headTool(now.current.chart, "alert")?.click(),
        ticket: () => now.current.deskId && window.dispatchEvent(new Event(TICKET)),
        undo: () => now.current.deskId && void undoChart(now.current.deskId, false),
        redo: () => now.current.deskId && void undoChart(now.current.deskId, true),
        dock: () => askDock("focus"),
        dockApp: askDock,
        bar: () => now.current.bar.toggle(),
        fullscreen,
        layoutStep: (step) => {
          const { deskId, layouts } = now.current;
          if (deskId && layouts) stepLayout(deskId, layouts, step);
        },
        maximize: () => now.current.deskId && now.current.panes > 1 && setMaximized((was) => !was),
        closePane: () => {
          const { deskId, layout } = now.current;
          const pane = layout && focusedPaneOf(layout.layout);
          if (deskId && pane != null) void closePaneAct(deskId, pane).then(refusedLine).then((line) => line && sayRefused(line));
        },
        splitRight: () => {
          const { deskId, layout } = now.current;
          const pane = layout && focusedPaneOf(layout.layout);
          if (deskId && layout && pane != null) void splitRightAct(deskId, layout, pane).then((line) => line && sayRefused(line));
        },
        newLayout: () => now.current.deskId && void addLayout(now.current.deskId).then((line) => line && sayRefused(line)),
        settings: () => now.current.onView("settings"),
        catalog: () => now.current.onView("catalog"),
        shortcuts: toggleShortcuts,
        newConversation: () => {
          const { deskId, agents, askChat } = now.current;
          if (deskId) askChat(freshAsk(deskId, agents));
        },
        search: () => {
          if (!now.current.bar.shown) now.current.bar.toggle();
          // The bar drawn first: a closed one has no field.
          requestAnimationFrame(() => {
            const field = document.querySelector<HTMLInputElement>('[data-eid="side.search"]');
            field?.focus();
            field?.select();
          });
        },
        chartStep: (step, onChart) => {
          // Maximized, the focused pane alone is on screen: a step finds no other chart.
          const { deskId, layout, max } = now.current;
          const next = !deskId || !layout ? null : max ? (onChart ? null : focusedChartOf(layout)) : chartStepOf(layout, step, onChart);
          const plot = next === null ? null : document.querySelector<HTMLElement>(`[data-pane-id="${next}"] .chart`);
          if (!deskId || next === null || !plot) return false;
          // Here too, not only by its tile's focus capture: a plot that already holds the focus fires no focus event.
          void focusPane(deskId, next);
          plot.focus();
          return true;
        },
        autoTimeframe: () => {
          const { deskId, chart } = now.current;
          if (!deskId || !chart) return;
          void run("chart.autoTimeframe@1", { chart });
        },
        escape: () => closeTopmost() || leavePage(now.current),
        // Its button's click, which a card that has only just moved drops.
        editOrder: () => document.querySelector<HTMLElement>('[data-eid="approvals.edit"]')?.click(),
        // A collapsed answer is out of sight: ⌘S keeps only one the trader sees.
        keep: () => {
          const { deskId } = now.current;
          const frame = openAnswer();
          if (deskId && frame) void keepAnswer(deskId, Number(frame.dataset.paneId)).then((line) => line && sayRefused(line));
        },
      }),
    [],
  );

  const toolbarProps = { deskId: active?.id ?? null, chart: focusedChart, enabled, link, linkRefused, onView };
  const center = (
    <main className="fr-center">
      {/* Under a page the stage stays mounted, hidden and inert, so a return draws the frame its `keep` panes hold
          rather than building their GPU devices anew (about half a second); `display:none` would size every canvas 0x0
          and rebuild it all the same. Bare, the card is empty. */}
      {bare ? (
        <div className="fr-chart" data-eid={undecided ? "frame.pending" : undefined} />
      ) : (
        <>
          <PaneShown value={deskShown}>
            <div className="fr-chart" inert={!deskShown} style={deskShown ? undefined : UNDER}>
              <div className="fr-stage">
                {active ? (
                  <>
                    <Canvas deskId={active.id} maximized={max} onMaximize={compact === "compact" ? expand : panes > 1 ? () => setMaximized(!max) : null} front={front} />
                    {!compact && <Dock deskId={active.id} onAgent={toggleConversation} />}
                  </>
                ) : refused ? (
                  <div className="center" data-eid="state.desks.refused">
                    <div className="t-state">Taji could not read your desks.</div>
                    <p className="num ink2">{refused.message}</p>
                  </div>
                ) : (
                  <NoDesk />
                )}
              </div>
            </div>
          </PaneShown>
          {compact === "compact" && desk && active && (tab === "positions" ? <Positions deskId={active.id} chart={focusedChart} props={toolbarProps} /> : tab === "chats" ? <Chats desks={desks} onChat={askChat} /> : tab === "more" ? <More onView={onView} /> : null)}
          {view === "connections" ? (
            <Opening key="connections" page="connections" title="Trade with your agent, everywhere you work">
              <Connections link={link} onAgent={showConversation} />
            </Opening>
          ) : view === "settings" ? (
            <Opening key="settings" page="settings" title="Settings">
              <Settings link={link} />
            </Opening>
          ) : view === "accounts" ? (
            <AccountsPage chart={focusedChart} onView={onView} />
          ) : view === "catalog" ? (
            <CatalogPage deskId={active?.id ?? null} chart={focusedChart} />
          ) : null}
          {!compact && <Prompt conversation={shown} onShow={showConversation} />}
        </>
      )}
    </main>
  );

  // Off Desk the bar's More holds the page shown.
  const shownTab: Tab = desk ? tab : "more";
  const onTab = (next: Tab) => {
    showTab(next);
    if (!desk) onView("desk");
  };
  const phoneHead =
    compact !== "compact" ? null : theatre ? (
      <Theatre chart={focusedChart} over={layout.data?.panes.find((pane) => pane.paneId === front)?.kind === "chart"} onExit={exit} />
    ) : shownTab === "desk" && active ? (
      <>
        <Header deskId={active.id} desks={desks} layouts={layouts.data} chart={focusedChart} props={toolbarProps} />
        {layout.data && <Strip deskId={active.id} node={layout.data} front={front} onFront={setPicked} />}
      </>
    ) : (
      <Title words={desk ? ({ desk: "Desk", positions: "Positions", chats: "Chats", more: "More" } as const)[shownTab] : (named ?? "")} />
    );

  return (
    <>
      {!compact && <LeftBar bar={bar} desks={desks} view={view} onView={onView} status={said} shown={shownChat} onChat={askChat} onPane={onPane} />}
      <div className="frame" inert={!compact && bar.drawer && bar.shown} data-view={view} data-desk={active !== null} data-compact={compact ?? undefined} data-stale={(reach.state !== "on" || reach.stale) || undefined}>
        {!compact && unreached && <p className="fr-reach" role="status" data-eid="frame.reach">{unreached}</p>}
        {compact ? (
          phoneHead
        ) : (
          <Toolbar
            bar={bar}
            deskId={active?.id ?? null}
            chart={focusedChart}
            desk={desk}
            enabled={enabled}
            link={link}
            linkRefused={linkRefused}
            layouts={layouts.data}
            onView={onView}
            onAgent={askChat}
          />
        )}
        {bare ? (
          center
        ) : (
          // The panes are its children too: an `agent` pane's head draws the conversation's switcher. Mounted whenever its
          // own window does not hold it, so no change of place or layout remounts it.
          <Chat deskId={active?.id ?? null} chart={enabled ? focusedChart : null} popped={agentAt === "window"} chatAsk={chatAsk} onAsked={() => setChatAsk(null)} onSend={showConversation}>
            {center}
            {agentAt !== "window" && <Agent at={compact ? "sheet" : "float"} shown={shown} onAt={showAgent} onClose={() => showAgent("")} onShown={setShownChat} />}
            {deskShown && !compact && active && <Island key={active.id} deskId={active.id} conversation={shown} onChat={askChat} onShow={showConversation} />}
            {compact === "compact" && !theatre ? <PhoneBar tab={shownTab} onTab={onTab} onConversation={showConversation} /> : compact && <LoneChip onConversation={showConversation} />}
          </Chat>
        )}
        <Tip />
        <Announce upstreams={liveness?.upstreams ?? []} accounts={link?.accounts ?? []} />
        <ShortcutSheet />
        {desk && !bare && <Ticket deskId={active?.id ?? null} chart={enabled ? focusedChart : null} maximized={max} />}
      </div>
    </>
  );
}
