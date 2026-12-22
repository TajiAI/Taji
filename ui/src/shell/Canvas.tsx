// The panes as one flat layer over the kernel's split tree (`rects()`), keyed by pane id so moves, tab switches, and popup placements never remount a pane; a sash per split lies after them in the gap.
// The drawn `agent` pane's body is published (`agent/place.ts`) for the conversation `Frame` lays over it; the answers
// float beside the grid (`Answers.tsx`).
import { useReducedMotion } from "motion/react";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { onSettings, useNode, usePaneShown } from "@taji/plugin";
import { panes, PaneShown } from "@taji/plugin/host";
import { Reloadable } from "../failed";
import { grabbed } from "@taji/kit/ui/drag";
import Corner, { type Size } from "@taji/kit/ui/Corner";
import Float, { grow } from "@taji/kit/ui/Float";
import Sash from "@taji/kit/ui/Sash";
import { atSplit, boxPx, clampAt, closePaneAct, focusedPaneOf, focusPane, followedChartOf, footPane, groupChartOf, keepPopupAct, layoutAct, LINES, moveBox, movePane, POPUP_LEAST, popupBox, presetOf, rects, resizeAct, stackOf, tabWord, type Box, type Drop } from "./layout";
import type { DeskRow, Dir, LayoutNode, LayoutRow, Node, Rect, Tree } from "@taji/kit/shell/layout";
import { COMPOSER_HIDE, dockAtFoot, hides } from "./hiding";
import { pickLayout } from "./LayoutTabs";
import { boxStyle, dragPane, drawDrop, pct } from "./dragPane";
import Answers from "./Answers";
import Gallery from "./Gallery";
import Fault, { storedTable, tabled, useTabled } from "./Fault";
import NotBuilt from "./NotBuilt";
import PaneHead, { told } from "./PaneHead";
import PaneState, { hidesBody } from "./PaneState";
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
/** A layout switch's grid fade (ms), opacity only. */
const SWAP_MS = 150;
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
const builtOf = (node: LayoutNode) => new Set(node.panes.filter((pane) => pane.state !== "not_built" && panes().some((one) => one.kind === pane.kind)).map((pane) => pane.paneId));

export default function Canvas({
  deskId,
  maximized,
  onMaximize,
  front = null,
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
  const { data, error, pending } = useNode<LayoutNode>(`desk/${deskId}/layout`);
  const compact = front !== null;
  // A sash drag's line, drawn from here until the read holds it (`up`), so release never jumps back.
  const [drag, setDrag] = useState<{ split: number; at: number; up: boolean } | null>(null);
  const [said, setSaid] = useState<{ pane: number; line: string | null; n: number } | null>(null);
  const [canvas, setCanvas] = useState<HTMLDivElement | null>(null);
  const drop = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  // The popup's rectangle while its head or corner is held, kept once let go.
  const [held, setHeld] = useState<Box | null>(null);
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
  useTabled();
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
  // A new popup opens out of its dock app, its pane and its glass as one.
  const still = useReducedMotion() ?? false;
  const opened = compact ? null : (data?.popup ?? null);
  useLayoutEffect(() => {
    if (opened === null || !canvas) return;
    const parts = [canvas.querySelector<HTMLElement>(`:scope > [data-pane-id="${opened}"]`), canvas.querySelector<HTMLElement>(":scope > .popup-glass")];
    const moving = grow(parts, document.querySelector(`[data-eid="dock.app.${popupKind}"]`), still);
    return () => moving.forEach((one) => one.complete());
  }, [opened]);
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
  const desks = useQueryClient().getQueryData<DeskRow[]>(["read", "desks"]);
  if (desks) pageDesks ??= new Set(desks.map((desk) => desk.id));
  const seen = useRef<{ deskId: string; built: Set<number>; entered: Set<number>; drawn: number[] } | null>(null);
  const fresh = pageDesks !== null && !pageDesks.has(deskId) ? { deskId, built: new Set<number>(), entered: new Set<number>() } : null;
  const before = seen.current?.deskId === deskId ? seen.current : fresh;
  const builtNow = data ? builtOf(data) : null;
  // A switch: none of the drawn panes was drawn last (a layout or a desk picked). It fades the grid and enters nothing; a new desk keeps its entrance.
  const drawnNow = data ? data.panes.map((pane) => pane.paneId) : [];
  const last = seen.current?.drawn ?? [];
  const swapped = !fresh && last.length > 0 && drawnNow.length > 0 && !drawnNow.some((id) => last.includes(id));
  const enters = (paneId: number) => !swapped && !!before && !!builtNow?.has(paneId) && (before.entered.has(paneId) || !before.built.has(paneId));
  useLayoutEffect(() => {
    if (!data || !builtNow) return;
    const built = new Set(before?.built);
    for (const { paneId } of data.panes) (builtNow.has(paneId) ? built.add(paneId) : built.delete(paneId));
    seen.current = { deskId, built, entered: new Set(drawnNow.filter(enters)), drawn: drawnNow };
    if (swapped && !still) canvas?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: SWAP_MS, easing: "ease-out" });
    pageDesks?.add(deskId);
  });
  // While the layout loads, its frame: one bare pane at ground, no words, so the desk never reads empty before it answers.
  if (pending)
    return (
      <div className="grid" data-eid="grid" data-pending="true">
        <div className="pane" />
      </div>
    );
  if (error && !data)
    return (
      <div className="grid" data-eid="grid" data-preset="custom">
        <div className="center" data-eid="grid.refused">
          <div className="t-state">Taji could not read this desk's layout.</div>
          <p className="num ink2">{error.message}</p>
        </div>
      </div>
    );
  // An empty layout's canvas holds the gallery under its heading.
  const empty = (
    <div className="empty gal-place" data-eid="canvas.empty">
      <h2 className="gal-title">Add a pane</h2>
      <Gallery deskId={deskId} />
    </div>
  );
  if (!data || !node || (node.kind !== "tree" && node.kind !== "empty")) {
    return (
      <div className="grid" data-eid="grid" data-preset="custom">
        {empty}
      </div>
    );
  }

  const tree = node.kind === "tree" ? node.value : null;
  latest.current = { tree, layout: layouts?.find((row) => row.active)?.id };
  const placed = tree && drag ? atSplit(tree, drag.split, drag.at) : tree;
  const active = compact ? front : focusedPaneOf(node);
  const { panes: boxes, splits: gaps } = placed ? rects(placed) : { panes: new Map<number, Rect>(), splits: new Map<number, Rect>() };
  const { ids: treeIds, activeTabs } = tree ? treeTabs(tree.root) : { ids: [] as number[], activeTabs: new Set<number>() };
  // The phone draws no popup.
  const popupId = compact ? null : data.popup;
  const allIds = [...treeIds];
  if (popupId !== null && !allIds.includes(popupId)) allIds.push(popupId);
  allIds.sort((a, b) => a - b);

  const popupPane = popupKind === null ? undefined : panes().find((pane) => pane.kind === popupKind);
  const popupSize = { w: popupPane?.size?.w ?? POPUP.w, h: popupPane?.size?.h ?? POPUP.h };
  const popupLeast = popupPane?.size?.min ?? POPUP_LEAST;
  const popupAt = held ?? popupBox(data.popup_rect ?? null, popupSize, box, popupLeast);
  // A corner's reset keeps the first rectangle on this canvas: the kernel keeps a rectangle, not its absence.
  const keepPopup = (next: Box | null) => popupKind !== null && void keepPopupAct(deskId, popupKind, next ?? popupBox(null, popupSize, box));
  // The popup's head moves it, held in the canvas.
  const movePopup = (start: ReactPointerEvent<HTMLDivElement>) =>
    moveBox(start, popupAt, box, setHeld, (last) => {
      setHeld(null);
      if (last) keepPopup(last);
    });

  // The preview is written to `.drop` directly: a drag re-renders nothing.
  const show = (at: Drop | null) => drawDrop(drop.current!, at && { rect: at.rect, tab: at.zone === "tab" });
  const press = (event: ReactPointerEvent<HTMLDivElement>) => {
    const target = event.target as Element;
    // The popup's head moves it; its Place drags it into the layout, by the zones.
    const onPopup = popupId !== null && event.button === 0 && target.closest("[data-popup]");
    if (onPopup && !target.closest('[data-eid="popup.place"]')) return grabbed(target) && movePopup(event);
    const pane = event.button === 0 && tree && !maximized && !compact ? (onPopup ? popupId : dragged(target)) : null;
    if (pane === null || !tree) return;
    const moved = (post: Promise<string | null>) => {
      setSaid((now) => (now?.pane === pane ? { pane, line: null, n: now.n + 1 } : now));
      void post.then((line) => {
        if (line) setSaid((now) => ({ pane, line, n: (now?.n ?? 0) + 1 }));
      });
    };
    const from = latest.current.layout;
    // Into another layout `move_pane` names it; in the one it began in, it names none.
    const into = () => (latest.current.layout === from ? undefined : latest.current.layout);
    dragPane({
      grid: event.currentTarget,
      start: event,
      label: tabWord(data, pane),
      tree: () => latest.current.tree,
      pane,
      show,
      onHold: (layout) => void pickLayout(deskId, layout),
      onDrop: ({ anchor, zone }) => moved(layoutAct(deskId, movePane(deskId, pane, zone, anchor, into()), told)),
      onTab: (layout) => layout !== from && moved(layoutAct(deskId, movePane(deskId, pane, "right", undefined, layout), told)),
    });
  };

  const kindOf = (paneId: number) => data.panes.find((pane) => pane.paneId === paneId)?.kind ?? "chart";
  /** Whether `paneId` is drawn, not inert, at a rectangle of the tree (the popup aside). */
  const tiled = (paneId: number) =>
    paneId !== popupId && (compact ? paneId === front : activeTabs.has(paneId) && (!maximized || active === null || paneId === active)) && (compact || (maximized && paneId === active) || boxes.has(paneId));
  // Two or more panes side by side, an attribute and not a `.grid:has()`: Chromium re-checks such a rule on every insertion in any pane and restyles the whole grid.
  const several = allIds.filter(tiled).length > 1;
  const foot = orbs
    ? footPane(
        allIds.filter(tiled).map((paneId) => ({ paneId, chart: kindOf(paneId) === "chart", rect: maximized && paneId === active ? FULL_RECT : boxes.get(paneId)! })),
        orbAside,
      )
    : null;
  const focus = (paneId: number) => (compact || paneId === active || paneId === popupId ? Promise.resolve() : focusPane(deskId, paneId));

  return (
    <>
    <div className="grid" data-eid="grid" data-preset={presetOf(node) ?? "custom"} data-several={several || undefined} style={{ position: "relative" }} ref={setCanvas} onPointerDown={press}>
      {node.kind === "empty" && empty}
      {allIds.map((paneId) => {
        const isPopup = paneId === popupId;
        const kind = kindOf(paneId);
        const one = panes().find((pane) => pane.kind === kind);
        const record = data.panes.find((pane) => pane.paneId === paneId);
        const shown = compact ? paneId === front : isPopup || (activeTabs.has(paneId) && (!maximized || active === null || paneId === active));
        if (!shown && !one?.keep) return null;
        const rect = isPopup ? null : compact || (maximized && paneId === active) ? FULL_RECT : boxes.get(paneId);
        if (!isPopup && !rect) return null;
        const drawn = (onScreen && shown) || !!one?.keep;
        // Maximize shows the focused pane, so this one is focused before the toggle.
        const maximize = !isPopup && onMaximize ? () => void focus(paneId).then(() => onMaximize()) : null;
        // In front on the phone a chart is the one watched, as the focused chart is on the window.
        const followed = compact && kind === "chart" ? paneId : followedChartOf(data, paneId);
        const props = {
          deskId,
          chart: followed === null ? null : `desk/${deskId}/chart/${followed}`,
          linked: groupChartOf(data, paneId) !== null,
          place: `${deskId}/${paneId}`,
          paneId,
          props: record?.props,
          active: paneId === active,
          maximized: maximized && !isPopup,
          onMaximize: maximize,
        };
        const built = !!builtNow?.has(paneId);
        const fault = record?.state === "fault";
        const stored = fault && tabled(deskId, paneId) ? storedTable(record) : null;
        const table = stored && panes().find((pane) => pane.kind === "taji.table");
        const body = !built || !one ? (
          <NotBuilt kind={kind} sentence={record?.sentence} />
        ) : stored && table ? (
          <Reloadable key="taji.table">
            <table.Body {...props} props={stored} />
          </Reloadable>
        ) : fault ? (
          <Fault deskId={deskId} pane={record} word={tabWord(data, paneId)} here={paneId === active} />
        ) : (
          <Reloadable key={kind}>
            <one.Body {...props} />
          </Reloadable>
        );
        const style: CSSProperties = isPopup
          ? { ...boxPx(popupAt), zIndex: 20 }
          : {
              ...boxStyle(rect!),
              zIndex: maximized && paneId === active ? 2 : 1,
              ...(shown ? undefined : { visibility: "hidden" }),
            };
        return (
          <section
            className="pane"
            aria-label={tabWord(data, paneId)}
            data-eid="pane"
            data-pane-id={paneId}
            id={`${deskId}-pane-${paneId}`}
            data-kind={kind}
            data-active={paneId === active}
            data-popup={isPopup || undefined}
            data-state={record?.state ?? undefined}
            data-enter={enters(paneId) || undefined}
            data-foot={paneId === foot || undefined}
            inert={!shown}
            key={paneId}
            style={style}
            onPointerDownCapture={() => void focus(paneId)}
            // Its plot focused by a key (Tab, F6), not focus passing through the tile or returning from a dialog.
            onFocusCapture={(event) => (event.target as Element).matches(".chart") && void focus(paneId)}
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
            {!drawn ? null : (
              <PaneShown value={onScreen && shown}>
                {!(compact && one?.bare) && <PaneHead
                  deskId={deskId}
                  node={data}
                  paneId={paneId}
                  kind={kind}
                  popup={isPopup}
                  maximized={maximized && paneId === active}
                  onMaximize={maximize}
                  refusal={said && shown && (said.pane === paneId || (stackOf(node, paneId)?.panes.includes(said.pane) ?? false)) ? said : null}
                  onSay={() => setSaid(null)}
                  linkable={!!one?.link}
                  tools={one?.Tools && <one.Tools {...props} />}
                />}
                <PaneState deskId={deskId} pane={record} kind={kind} bare={compact && !!one?.bare} stored={!!(stored && table)} here={paneId === active} />
                {/* Keyed by `built`, so a body built in place is a fresh element and enters. */}
                {hidesBody(record, kind, compact && !!one?.bare) ? null : one?.bare && built ? body : <div className="pane-body" key={String(built)}>{body}</div>}
                {isPopup && (
                  <Corner
                    eid="popup.resize"
                    name={`Resize the ${one?.label ?? kind} popup`}
                    size={popupAt}
                    least={popupLeast}
                    room={() => ({ w: box.w - popupAt.x, h: box.h - popupAt.y })}
                    onLive={(size) => setHeld(size && { ...popupAt, ...size })}
                    onCommit={(size) => keepPopup(size && { ...popupAt, ...size })}
                  />
                )}
              </PaneShown>
            )}
          </section>
        );
      })}
      {/* The popup's Taji glass, under its pane: the pane keeps its element as it is placed, so its body never remounts. */}
      {popupId !== null && <Float key="popup-glass" className="popup-glass" corner="--r-glass-dialog" aria-hidden style={{ ...boxPx(popupAt), zIndex: 19 }} />}
      {tree &&
        !maximized &&
        !compact &&
        splitsOf(tree.root).map(({ id, dir, at: kernelAt, first }) => {
          const gap = gaps.get(id)!;
          const at = drag?.split === id ? drag.at : kernelAt;
          const row = dir === "row";
          const line = (row ? box.w : box.h) / LINES;
          const lo = clampAt(tree, id, -LINES) * line;
          const hi = clampAt(tree, id, 2 * LINES) * line;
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
              min={lo}
              max={hi}
              // A double click evens the split: its line at the middle of its own extent, as the kernel halves a stack.
              defaultSize={clampAt(tree, id, row ? gap.x + Math.floor(gap.w / 2) : gap.y + Math.floor(gap.h / 2)) * line}
              step={line}
              edge="end"
              orientation={row ? "vertical" : "horizontal"}
              controls={`${deskId}-pane-${first}`}
              name={row ? "Resize panes left and right" : "Resize panes above and below"}
              // A refusal is dropped: the act restores the line and the next read redraws the kernel's.
              onDrag={(px) => setDrag(px === null ? null : { split: id, at: toAt(px), up: false })}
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
    {!compact && <Answers deskId={deskId} node={data} canvas={box} />}
    </>
  );
}
