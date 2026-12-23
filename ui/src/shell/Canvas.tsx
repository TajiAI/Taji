// The panes as one flat layer over the kernel's split tree (`rects()`), keyed by pane id so moves, tab switches, and popup placements never remount a pane; a sash per split lies after them in the gap.
// The drawn `agent` pane's body is published (`agent/place.ts`) for the conversation `Frame` lays over it; the answers
// float beside the grid (`Answers.tsx`). The layout or desk drawn before stays under the shown one, its `keep` panes hidden,
// inert and told they are not shown, so going back draws the same elements at once.
import { useReducedMotion } from "motion/react";
import { useQueryClient } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { onSettings, rereadWhere, useNode, usePaneShown } from "@taji/plugin";
import { panes, PaneShown, useRegistry } from "@taji/plugin/host";
import { useCompact } from "@taji/kit/shell/compact";
import { grabbed } from "@taji/kit/ui/drag";
import Corner, { type Size } from "@taji/kit/ui/Corner";
import Float, { grow } from "@taji/kit/ui/Float";
import Sash from "@taji/kit/ui/Sash";
import { askedPopup, atSplit, boxPx, chartEdge, clampAt, closePaneAct, focusedPaneOf, focusPane, footPane, heldDesk, holdNode, keepPopupAct, layoutAct, layoutOf, LINES, moveBox, movePane, onAhead, picking, POPUP_LEAST, popupBox, presetOf, rects, resizeAct, stackOf, tabWord, wordOf, type Box, type Drop } from "./layout";
import type { DeskRow, Dir, LayoutNode, LayoutRow, Node, PaneKind, Rect, Tree } from "@taji/kit/shell/layout";
import { COMPOSER_HIDE, dockAtFoot, hides } from "./hiding";
import { pickLayout } from "./LayoutTabs";
import { boxStyle, dragPane, drawDrop, pct } from "./dragPane";
import Answers from "./Answers";
import Gallery from "./Gallery";
import PaneHead, { told } from "./PaneHead";
import { drawnState, PaneUnder, propsOf } from "./PaneState";
import { drawnAgentOf, publishSlot } from "../agent/place";

/** Whether an ⌥-click on `target` is the Toggle maximize chart. */
export const altMaximizes = (target: Element) =>
  // ⌥-click in a text note's editor is the editor's own.
  !!target.closest('.chart[data-tool="cursor"] > .plot') && !target.closest("button, input, textarea, [contenteditable]");

/** The pane a press at `target` drags: the one whose tab it is, else the one whose head's bare area it is. */
function dragged(target: Element): number | null {
  const tab = target.closest<HTMLElement>('[data-eid="pane.tab"]');
  const id = tab ? tab.dataset.pane : grabbed(target)?.closest<HTMLElement>("[data-pane-id]")?.dataset.paneId;
  return id === undefined ? null : Number(id);
}

/** A kind's popup size when it names none (`Pane.size`). */
const POPUP: Size = { w: 480, h: 420 };

const FULL_RECT: Rect = { x: 0, y: 0, w: LINES, h: LINES };

/** A sash's hit area across the gap, in px beyond `--frame-gap`. */
const HIT = 8;

type SplitOf = { id: number; dir: Dir; at: number; first: number };

const firstActive = (node: Node): number => ("stack" in node ? node.stack.active : firstActive(node.split.a));

/** Every split of `node`, by ascending id, with the pane its first side shows. */
function splitsOf(node: Node): SplitOf[] {
  const out: SplitOf[] = [];
  const walk = (n: Node) => {
    if ("stack" in n) return;
    out.push({ id: n.split.id, dir: n.split.dir, at: n.split.at, first: firstActive(n.split.a) });
    walk(n.split.a);
    walk(n.split.b);
  };
  walk(node);
  return out.sort((a, b) => a.id - b.id);
}

const lineOf = (node: Node, split: number): number | null => splitsOf(node).find((one) => one.id === split)?.at ?? null;

/** Every pane id in `node` and each stack's active tab. */
function treeTabs(node: Node): { ids: number[]; activeTabs: Set<number> } {
  const ids: number[] = [];
  const activeTabs = new Set<number>();
  const walk = (n: Node) => {
    if ("stack" in n) {
      ids.push(...n.stack.panes);
      activeTabs.add(n.stack.active);
      return;
    }
    walk(n.split.a);
    walk(n.split.b);
  };
  walk(node);
  return { ids, activeTabs };
}

/** The desks the page held at its first desks read, and each desk drawn since: a desk outside it is new to the page
 *  (`desks/new`), and its first draw enters whole. */
let pageDesks: Set<string> | null = null;

/** The panes of `node` that draw their kind's body: neither not built nor of a kind no plugin registers. */
const builtOf = (node: LayoutNode) => new Set(node.panes.filter((pane) => drawnState(pane) !== "not_built" && panes().some((one) => one.kind === pane.kind)).map((pane) => pane.paneId));

/** A desk's layout as it is drawn. */
type Drawn = { deskId: string; node: LayoutNode };

/** Whether `to` is another layout of the desk than `from`: they share no pane and lie in two of its `rows`, or, where the
 *  rows do not say, neither is empty. */
function switched(rows: LayoutRow[] | undefined, from: LayoutNode, to: LayoutNode): boolean {
  if (from.panes.some((pane) => to.panes.some((one) => one.paneId === pane.paneId))) return false;
  const [was, now] = [layoutOf(rows, from), layoutOf(rows, to)];
  return was && now ? was.id !== now.id : from.panes.length > 0 && to.panes.length > 0;
}

/** Where `node`'s popup of `kind` lies in a `canvas`-sized canvas, with the kind's first size and its least. */
function popupOf(node: LayoutNode, kind: PaneKind | null, canvas: Size) {
  const size = panes().find((pane) => pane.kind === kind)?.size;
  const first = { w: size?.w ?? POPUP.w, h: size?.h ?? POPUP.h };
  const least = size?.min ?? POPUP_LEAST;
  return { first, least, at: popupBox(node.popup_rect ?? null, first, canvas, least) };
}

type BodyProps = Drawn & {
  paneId: number;
  active: boolean;
  maximized: boolean;
  onMaximize: ((paneId: number) => void) | null;
  /** On the phone: a chart is the one watched, and a bare pane has no head. */
  compact: boolean;
  popup: boolean;
  shown: boolean;
  /** The head alone, until the kernel answers the pick that brought the pane. */
  waits: boolean;
  refusal: { line: string | null; n: number } | null;
  onSay: () => void;
};

/** A pane's head and body, handed nothing of where the pane lies: a drag that only moves boxes draws no body. */
const PaneBody = memo(function PaneBody({ deskId, node, paneId, active, maximized, onMaximize, compact, popup, shown, waits, refusal, onSay }: BodyProps) {
  useRegistry();
  const kind = kindIn(node, paneId);
  const one = panes().find((pane) => pane.kind === kind);
  const maximize = onMaximize && (() => onMaximize(paneId));
  // In front on the phone a chart is the one watched, as the focused chart is on the window.
  const props = propsOf(deskId, node, paneId, { active, maximized, onMaximize: maximize, watched: compact });
  return (
    <PaneShown value={shown}>
      {!(compact && one?.bare) && (
        <PaneHead
          deskId={deskId}
          node={node}
          paneId={paneId}
          kind={kind}
          popup={popup}
          maximized={maximized && active}
          onMaximize={maximize}
          refusal={refusal}
          onSay={onSay}
          linkable={!!one?.link}
          tools={one?.Tools && <one.Tools {...props} />}
        />
      )}
      {!waits && <PaneUnder node={node} props={props} headless={compact} />}
    </PaneShown>
  );
});

const kindIn = (node: LayoutNode, paneId: number): PaneKind => node.panes.find((pane) => pane.paneId === paneId)?.kind ?? "chart";

export default function Canvas({
  deskId,
  maximized,
  onMaximize,
  front: picked = null,
}: {
  deskId: string;
  /** The Maximize chart: the focused pane fills the canvas; the rest hide as inactive tabs do. */
  maximized: boolean;
  /** ⌥-click on a chart or its bar's Maximize (Toggle maximize chart); null while the layout holds one pane. */
  onMaximize: (() => void) | null;
  /** The phone's pane in front (`Frame`'s compact arrangement): it alone is drawn, full size, and the layout's focus is
   *  never written; null on the window. */
  front?: number | null;
}) {
  const read = useNode<LayoutNode>(`desk/${deskId}/layout`);
  // A desk drawn before is drawn as it was last until its read answers.
  const data = read.data ?? (read.pending ? heldDesk(deskId) : undefined);
  const refused = data ? null : read.error;
  const phone = useCompact() !== null;
  // `Frame` names none until the read answers: a desk drawn as it was last fronts its focused pane.
  const front = picked ?? (phone && data ? focusedPaneOf(data.layout) : null);
  const compact = front !== null;
  // A sash drag's line, drawn from here until the read holds it (`up`), so release never jumps back.
  const [drag, setDrag] = useState<{ split: number; at: number; up: boolean } | null>(null);
  const [said, setSaid] = useState<{ pane: number; line: string | null; n: number } | null>(null);
  const unsay = useCallback(() => setSaid(null), []);
  const [canvas, setCanvas] = useState<HTMLDivElement | null>(null);
  const drop = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  // The popup's rectangle while its head or corner is held, kept once let go.
  const [held, setHeld] = useState<Box | null>(null);
  const waits = useSyncExternalStore(onAhead, () => picking(deskId));
  const asked = useSyncExternalStore(onAhead, askedPopup);
  // A popup pressed for and not yet the layout's: its frame and title, where it will lie.
  const opening = data && !compact && data.popup === null && asked?.deskId === deskId ? asked.kind : null;
  const popupKind = data?.popup == null ? null : (data.panes.find((pane) => pane.paneId === data.popup)?.kind ?? null);
  const layouts = useNode<LayoutRow[]>(`desk/${deskId}/layouts`).data;
  // A pane drag outlives the render that began it: a layout picked under it reads the tree and the active layout here.
  const latest = useRef<{ tree: Tree | null; layout: number | undefined }>({ tree: null, layout: undefined });
  useLayoutEffect(() => {
    if (!canvas) return;
    const measure = () => {
      const { width, height } = canvas.getBoundingClientRect();
      setBox({ w: width, h: height });
    };
    measure();
    if (typeof ResizeObserver !== "function") return;
    const ro = new ResizeObserver(measure);
    ro.observe(canvas);
    return () => ro.disconnect();
  }, [canvas]);
  // Under a page, a pane kind without `keep` renders nothing.
  const onScreen = usePaneShown();
  // After every render, so a split, a move, a tab, a page or the canvas's own resize (`box`) moves the slot with it.
  const agentPane = data ? drawnAgentOf(data) : null;
  useLayoutEffect(() => {
    const pane = agentPane === null ? null : canvas?.querySelector<HTMLElement>(`:scope > [data-pane-id="${agentPane}"]`);
    const body = pane?.querySelector(":scope > .pane-body")?.getBoundingClientRect();
    publishSlot(
      agentPane === null
        ? null
        : { paneId: agentPane, popup: agentPane === data?.popup, rect: body ? { x: body.x, y: body.y, w: body.width, h: body.height } : { x: 0, y: 0, w: 0, h: 0 }, shown: onScreen && !!body && !pane!.hasAttribute("inert") },
    );
  });
  useEffect(() => () => publishSlot(null), []);
  const node = data?.layout;
  const line = node?.kind === "tree" && drag?.up ? lineOf(node.value.root, drag.split) : null;
  useEffect(() => {
    if (drag?.up && (line === null || line === drag.at)) setDrag(null);
  }, [drag, line]);
  const orbs = useSyncExternalStore(onSettings, () => hides(COMPOSER_HIDE)) && !compact;
  const orbAside = useSyncExternalStore(onSettings, dockAtFoot);
  // A card's Enter in an empty layout's gallery unmounts the gallery: focus goes to the new pane's head, not `<body>`.
  const wasEmpty = useRef(false);
  useLayoutEffect(() => {
    if (node?.kind === "tree" && wasEmpty.current && document.activeElement === document.body)
      document.getElementById(`${deskId}-pane-${node.value.focused}`)?.querySelector<HTMLElement>(".pane-head button")?.focus();
    wasEmpty.current = node?.kind === "empty";
  }, [node?.kind]);
  // A pane enters (enter.css) as it turns built after the desk's first draw (a new desk's first draw too): one added, or built in place. `built` is
  // each pane's last drawn state, kept for panes another layout holds, so a layout shown again enters nothing.
  // The Shell's read, looked at, not subscribed: Canvas wants only the page's first answer.
  const client = useQueryClient();
  const desks = client.getQueryData<DeskRow[]>(["read", "desks"]);
  if (desks) pageDesks ??= new Set(desks.map((desk) => desk.id));
  // What the last commit drew: `kept`, the layout or desk drawn before it; `bodies`, the panes whose body is mounted.
  const seen = useRef<{ deskId: string; built: Set<number>; entered: Set<number>; last: Drawn; kept: Drawn | null; bodies: Set<number> } | null>(null);
  const fresh = pageDesks !== null && !pageDesks.has(deskId) ? { deskId, built: new Set<number>(), entered: new Set<number>() } : null;
  const before = seen.current?.deskId === deskId ? seen.current : fresh;
  const builtNow = data ? builtOf(data) : null;
  const drawnNow = data ? data.panes.map((pane) => pane.paneId) : [];
  // A switch, to another desk or another layout of this one, enters nothing, a new desk aside.
  const last = seen.current?.last;
  const swapped = !!last && (last.deskId !== deskId || (!!data && switched(layouts, last.node, data)));
  const enters = (paneId: number) => (!swapped || !!fresh) && !!before && !!builtNow?.has(paneId) && (before.entered.has(paneId) || !before.built.has(paneId));
  const kept = swapped ? last : (seen.current?.kept ?? null);
  // Kept while a layout of its desk still holds it and the shown one does not.
  const keptRows = kept && (kept.deskId === deskId ? layouts : client.getQueryData<LayoutRow[]>(["read", `desk/${kept.deskId}/layouts`]));
  const keptIds =
    !kept || desks?.every((desk) => desk.id !== kept.deskId)
      ? []
      : [...builtOf(kept.node)].filter((id) => !drawnNow.includes(id) && (!keptRows || keptRows.some((row) => row.panes.includes(id))) && panes().some((one) => one.keep && one.kind === kindIn(kept.node, id)));
  const bodies = new Set<number>();
  useLayoutEffect(() => {
    if (!data || !builtNow) return;
    const built = new Set(before?.built);
    for (const { paneId } of data.panes) (builtNow.has(paneId) ? built.add(paneId) : built.delete(paneId));
    seen.current = { deskId, built, entered: new Set(drawnNow.filter(enters)), last: { deskId, node: data }, kept, bodies };
    holdNode(deskId, layouts, data);
    pageDesks?.add(deskId);
  });
  // A read a kept chart began while its layout was away was refused: asked again once that layout is the kernel's again.
  const returned = useRef(false);
  useEffect(() => {
    if (swapped) returned.current = true;
    if (!returned.current || waits) return;
    returned.current = false;
    const failed = client.getQueryCache().findAll({ predicate: ({ queryKey, state }) => state.status === "error" && String(queryKey[1]).startsWith(`desk/${deskId}/chart/`) });
    const paths = new Set(failed.map(({ queryKey }) => String(queryKey[1])));
    if (paths.size > 0) void rereadWhere((path) => paths.has(path));
  });
  // A new popup opens out of its dock app, its pane and its glass as one, and its pane goes on from where its pressed frame
  // was; one that a switch brought is already open.
  const still = useReducedMotion() ?? false;
  const opened = compact ? null : (data?.popup ?? opening);
  const grows = last && !swapped ? (popupKind ?? opening) : null;
  const growing = useRef<{ kind: PaneKind; since: number } | null>(null);
  useLayoutEffect(() => {
    if (opened === null) growing.current = null;
    if (opened === null || !canvas || grows === null) return;
    const goesOn = growing.current?.kind === grows;
    if (!goesOn) growing.current = { kind: grows, since: performance.now() };
    const parts = [":scope > [data-popup]:not([inert])", ":scope > .popup-glass"].map((part) => canvas.querySelector<HTMLElement>(part));
    const moving = grow(parts, document.querySelector(`[data-eid="dock.app.${grows}"]`), still);
    if (goesOn) for (const one of moving) one.time = (performance.now() - growing.current!.since) / 1000;
    return () => moving.forEach((one) => one.complete());
  }, [opened]);

  const tree = node?.kind === "tree" ? node.value : null;
  latest.current = { tree, layout: layouts?.find((row) => row.active)?.id };
  const placed = tree && drag ? atSplit(tree, drag.split, drag.at) : tree;
  const active = compact ? front : node ? focusedPaneOf(node) : null;
  const { panes: boxes, splits: gaps } = placed ? rects(placed) : { panes: new Map<number, Rect>(), splits: new Map<number, Rect>() };
  const keptBoxes = kept?.node.layout.kind === "tree" ? rects(kept.node.layout.value).panes : new Map<number, Rect>();
  const { ids: treeIds, activeTabs } = tree ? treeTabs(tree.root) : { ids: [] as number[], activeTabs: new Set<number>() };
  // The phone draws no popup.
  const popupId = compact ? null : (data?.popup ?? null);
  const shownIds = popupId === null || treeIds.includes(popupId) ? treeIds : [...treeIds, popupId];
  // By id, so a switch moves no element: moved, a frame reloads.
  const tiles = [
    ...shownIds.map((paneId) => ({ paneId, of: { deskId, node: data! }, away: false })),
    ...keptIds.map((paneId) => ({ paneId, of: kept!, away: true })),
  ].sort((a, b) => a.paneId - b.paneId);

  const popup = data ? popupOf(data, popupKind ?? opening, box) : null;
  const popupAt = held ?? popup?.at ?? { x: 0, y: 0, w: 0, h: 0 };
  // A corner's reset keeps the first rectangle on this canvas: the kernel keeps a rectangle, not its absence.
  const keepPopup = (next: Box | null) => popupKind !== null && void keepPopupAct(deskId, popupKind, next ?? popupBox(null, popup!.first, box));
  // The popup's head moves it, held in the canvas.
  const movePopup = (start: ReactPointerEvent<HTMLDivElement>) =>
    moveBox(start, popupAt, box, setHeld, (last) => {
      setHeld(null);
      if (last) keepPopup(last);
    });

  // The preview is written to `.drop` directly: a drag re-renders nothing. A drop may settle after the canvas is gone.
  const show = (at: Drop | null) => drop.current && drawDrop(drop.current, at && { rect: at.rect, tab: at.zone === "tab" });
  const press = (event: ReactPointerEvent<HTMLDivElement>) => {
    const target = event.target as Element;
    // The popup's head moves it; its Place drags it into the layout, by the zones.
    const onPopup = popupId !== null && event.button === 0 && target.closest("[data-popup]");
    if (onPopup && !target.closest('[data-eid="popup.place"]')) return grabbed(target) && movePopup(event);
    const pane = event.button === 0 && tree && !maximized && !compact ? (onPopup ? popupId : dragged(target)) : null;
    if (pane === null || !tree) return;
    const moved = (post: Promise<string | null>) => {
      setSaid((now) => (now?.pane === pane ? { pane, line: null, n: now.n + 1 } : now));
      return post.then((line) => {
        if (line) setSaid((now) => ({ pane, line, n: (now?.n ?? 0) + 1 }));
      });
    };
    const from = latest.current.layout;
    // Into another layout `move_pane` names it; in the one it began in, it names none.
    const into = () => (latest.current.layout === from ? undefined : latest.current.layout);
    dragPane({
      grid: event.currentTarget,
      start: event,
      label: tabWord(data!, pane),
      tree: () => latest.current.tree,
      pane,
      show,
      onHold: (layout) => void pickLayout(deskId, layout),
      onDrop: ({ anchor, zone }) => moved(layoutAct(deskId, movePane(deskId, pane, zone, anchor, into()), told)),
      onTab: (layout) => layout !== from && void moved(layoutAct(deskId, movePane(deskId, pane, "right", undefined, layout), told)),
    });
  };

  /** Whether `paneId` is drawn, not inert, at a rectangle of the tree (the popup aside). */
  const tiled = (paneId: number) =>
    paneId !== popupId && (compact ? paneId === front : activeTabs.has(paneId) && (!maximized || active === null || paneId === active)) && (compact || (maximized && paneId === active) || boxes.has(paneId));
  // Two or more panes side by side, an attribute and not a `.grid:has()`: Chromium re-checks such a rule on every insertion in any pane and restyles the whole grid.
  const several = shownIds.filter(tiled).length > 1;
  const laid = compact ? [] : shownIds.filter(tiled).map((paneId) => ({ paneId, chart: kindIn(data!, paneId) === "chart", rect: maximized && paneId === active ? FULL_RECT : boxes.get(paneId)! }));
  const foot = orbs ? footPane(laid, orbAside) : null;
  const focus = (paneId: number) => {
    if (!compact && paneId !== active && paneId !== popupId) void focusPane(deskId, paneId);
  };
  // Maximize shows the focused pane, so this one is focused with the toggle, its post never waited on.
  const toMaximize = useRef<(paneId: number) => void>(() => {});
  toMaximize.current = (paneId) => {
    focus(paneId);
    onMaximize?.();
  };
  const maximize = useCallback((paneId: number) => toMaximize.current(paneId), []);

  return (
    <>
    <div className="grid" data-eid="grid" data-pending={(!data && !refused) || undefined} data-preset={node ? (presetOf(node) ?? "custom") : refused ? "custom" : undefined} data-several={several || undefined} data-keeps={keptIds.length > 0 || undefined} style={{ position: "relative" }} ref={setCanvas} onPointerDown={press}>
      {/* While the layout loads, its frame: one bare pane at ground, no words, so the desk never reads empty before it answers. */}
      {!data && !refused && <div className="pane" data-eid="grid.pending" />}
      {refused && (
        <div className="center" data-eid="grid.refused">
          <div className="t-state">Taji could not read this desk's layout.</div>
          <p className="num ink2">{refused.message}</p>
        </div>
      )}
      {/* An empty layout's canvas holds the gallery under its heading. */}
      {data && !tree && (
        <div className="empty gal-place" data-eid="canvas.empty">
          <h2 className="gal-title">Add a pane</h2>
          <Gallery deskId={deskId} />
        </div>
      )}
      {tiles.map(({ paneId, of, away }) => {
        const isPopup = paneId === (compact ? null : of.node.popup);
        const kind = kindIn(of.node, paneId);
        const one = panes().find((pane) => pane.kind === kind);
        const record = of.node.panes.find((pane) => pane.paneId === paneId);
        const shown = !away && (compact ? paneId === front : isPopup || (activeTabs.has(paneId) && (!maximized || active === null || paneId === active)));
        if (!shown && !one?.keep) return null;
        const rect = isPopup ? null : compact || phone || (!away && maximized && paneId === active) ? FULL_RECT : (away ? keptBoxes : boxes).get(paneId);
        if (!isPopup && !rect) return null;
        const drawn = (onScreen && shown) || !!one?.keep;
        // Refused until the pick lands, a chart's reads, and those of a pane that follows one, are not begun before it.
        const wait = waits && !away && (kind === "chart" || !!one?.link) && !seen.current?.bodies.has(paneId);
        if (drawn && !wait) bodies.add(paneId);
        const style: CSSProperties = {
          ...(isPopup ? boxPx(away ? popupOf(of.node, kind, box).at : popupAt) : boxStyle(rect!)),
          zIndex: isPopup ? 20 : maximized && paneId === active ? 2 : 1,
          ...(shown ? undefined : { visibility: "hidden" }),
        };
        return (
          <section
            className="pane"
            aria-label={tabWord(of.node, paneId)}
            data-eid="pane"
            data-pane-id={paneId}
            id={`${of.deskId}-pane-${paneId}`}
            data-kind={kind}
            data-active={!away && paneId === active}
            data-popup={isPopup || undefined}
            data-state={drawnState(record)}
            data-enter={enters(paneId) || undefined}
            data-foot={(!away && paneId === foot) || undefined}
            inert={!shown}
            key={paneId}
            style={style}
            onPointerDownCapture={() => focus(paneId)}
            // Its plot focused by a key (Tab, F6), not focus passing through the tile or returning from a dialog.
            onFocusCapture={(event) => (event.target as Element).matches(".chart") && focus(paneId)}
            // On the plot alone, not its buttons, the legend, the axes or an order line; not while a drawing tool is
            // armed: ⌥ there is the demonstration cursor.
            onClick={(event) => event.altKey && kind === "chart" && altMaximizes(event.target as Element) && onMaximize?.()}
            // Escape closes the popup, after any menu open in it: a menu, list or dialog is portalled, so its Escape
            // reaches here from outside the tile and is its own.
            onKeyDown={(event) => {
              if (!isPopup || event.key !== "Escape" || event.defaultPrevented || !event.currentTarget.contains(event.target as Element)) return;
              event.preventDefault();
              void closePaneAct(deskId, paneId);
            }}
          >
            {drawn && (
              <PaneBody
                deskId={of.deskId}
                node={of.node}
                paneId={paneId}
                active={!away && paneId === active}
                maximized={!away && maximized && !isPopup}
                onMaximize={!away && !isPopup && onMaximize ? maximize : null}
                compact={compact}
                popup={isPopup}
                shown={onScreen && shown}
                waits={wait}
                refusal={said && shown && node && (said.pane === paneId || (stackOf(node, paneId)?.panes.includes(said.pane) ?? false)) ? said : null}
                onSay={unsay}
              />
            )}
            {drawn && isPopup && !away && (
              <Corner
                eid="popup.resize"
                name={`Resize the ${one?.label ?? kind} popup`}
                size={() => popupAt}
                least={popup!.least}
                room={() => ({ w: box.w - popupAt.x, h: box.h - popupAt.y })}
                onLive={(size) => setHeld(size && { ...popupAt, ...size })}
                onCommit={(size) => keepPopup(size && { ...popupAt, ...size })}
              />
            )}
          </section>
        );
      })}
      {opening !== null && (
        <section className="pane" aria-label={wordOf(opening)} aria-busy="true" data-eid="popup.opening" data-kind={opening} data-popup style={{ ...boxPx(popupAt), zIndex: 20 }}>
          <div className="pane-head">
            <span className="ph-kind">{wordOf(opening)}</span>
          </div>
        </section>
      )}
      {/* The popup's Taji glass, under its pane: the pane keeps its element as it is placed, so its body never remounts. */}
      {(popupId !== null || opening !== null) && <Float key="popup-glass" className="popup-glass" corner="--r-glass-dialog" aria-hidden style={{ ...boxPx(popupAt), zIndex: 19 }} />}
      {tree &&
        !maximized &&
        !compact &&
        splitsOf(tree.root).map(({ id, dir, at: kernelAt, first }) => {
          const gap = gaps.get(id)!;
          const at = drag?.split === id ? drag.at : kernelAt;
          const row = dir === "row";
          const line = (row ? box.w : box.h) / LINES;
          const [lo, hi] = [clampAt(tree, id, -LINES), clampAt(tree, id, 2 * LINES)];
          const toAt = (px: number) => clampAt(tree, id, Math.round(px / line));
          const hit = `calc(var(--frame-gap) + ${HIT}px)`;
          const along = row ? { top: pct(gap.y), height: pct(gap.h), width: hit, left: `calc(${pct(at)} - ${hit} / 2)` } : { left: pct(gap.x), width: pct(gap.w), height: hit, top: `calc(${pct(at)} - ${hit} / 2)` };
          return (
            <Sash
              key={`split-${id}`}
              className="sash"
              eid={`split.${id}`}
              style={{ position: "absolute", zIndex: 3, ...along }}
              size={at * line}
              min={lo * line}
              max={hi * line}
              // A double click evens the split: its line at the middle of its own extent, as the kernel halves a stack.
              defaultSize={clampAt(tree, id, row ? gap.x + Math.floor(gap.w / 2) : gap.y + Math.floor(gap.h / 2)) * line}
              step={line}
              edge="end"
              orientation={row ? "vertical" : "horizontal"}
              controls={`${deskId}-pane-${first}`}
              name={row ? "Resize panes left and right" : "Resize panes above and below"}
              // Under the pointer to the pixel; the release lands on the kernel's nearest line.
              onDrag={(px) => setDrag(px === null ? null : { split: id, at: Math.min(Math.max(px / line, lo), hi), up: false })}
              // A refusal is dropped: the act restores the line and the next read redraws the kernel's.
              onSize={(px) => {
                const next = toAt(px);
                if (next === kernelAt) return setDrag(null);
                setDrag({ split: id, at: next, up: true });
                void resizeAct(deskId, id, next).then((answer) => answer.status !== 200 && setDrag((now) => (now?.up ? null : now)));
              }}
            />
          );
        })}
      <div className="drop" ref={drop} hidden />
    </div>
    {/* Beside the grid, not in it: a press on an answer is no pane drag. The phone's are its strip's (`Phone.tsx`). */}
    {!compact && data && <Answers deskId={deskId} node={data} canvas={box} right={(chartEdge(laid) / LINES) * box.w} />}
    </>
  );
}
