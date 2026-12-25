// The dock: shortcuts and state, never the catalogue. The pinned kinds (`taji.dock.pins`), then the kinds this layout
// holds that are not pinned, then All panes, which opens the gallery to its left. A click is `openKind`, but the Agent's: it
// focuses the `agent` pane the layout draws, else toggles the float (`onAgent`). A dot marks a kind in the canvas, a
// ring the popup's, the Agent's the float's. A pin of a kind no plugin registers is skipped, not removed. An app drags onto
// the canvas's drop zones or among the pins; its menu holds every act a drag has. It lies at one edge of the canvas
// (`taji.dock.edge`: right, left, bottom; a column or a row) in one of three sizes (`taji.dock.size`), both picked in
// its ground menu. Hiding (`taji.dock.hide`, on by default) keeps it off that edge until the pointer rests at the edge,
// ⌘⌥B, or a gallery or drag needs it, a handle at that edge saying it is there; the pointer over it, focus in it, an
// open menu or a live drag hold it, and it leaves 300 ms after none does.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Toolbar } from "@base-ui/react/toolbar";
import { Check, ChevronLeft, LayoutGrid } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { keep, onSettings, setting, useNode, type Pane } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { Item } from "@taji/kit/ui/bar";
import Float from "@taji/kit/ui/Float";
import { drawer } from "@taji/kit/shell/motion";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { MenuPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { dragKind, isKindDragging, landKind, onKindDrag } from "./dragPane";
import { GalleryPop, placed, useGalleryDrawn, usePins } from "./Gallery";
import { addPane, closePaneAct, focusPane, layoutAct, openKind, panesOf, pin, refusedLine } from "./layout";
import { drawnAgentOf, useAgentAt } from "../agent/place";
import { atFoot, DOCK_EDGE, DOCK_HIDE, HidingMenu, STRIP, useHiding } from "./hiding";
import "./dock.css";

const SIZE_KEY = "taji.dock.size";
const EDGES = ["left", "bottom", "right"] as const;
const SIZES = ["small", "medium", "large"] as const;
type Edge = (typeof EDGES)[number];
/** Which way the canvas, a menu, a tip or the gallery lies from a dock at each edge. */
const TOWARD: Record<Edge, "left" | "right" | "top"> = { right: "left", left: "right", bottom: "top" };
const one = <T extends string>(all: readonly T[], value: unknown, fallback: T) => all.find((each) => each === value) ?? fallback;
/** The reveal strip (`hiding.tsx`) runs from `STRIP` inside the canvas's edge to the window's; at the left, where the left
 *  bar lies beyond the frame's gap, to the gap's far side. */
const OUTSIDE = 8;
/** Hidden, the dock lies this far past its edge, in px, clear of the canvas. */
const OFF = 64;
const AWAY: Record<Edge, { x: number; y: number }> = { right: { x: OFF, y: 0 }, left: { x: -OFF, y: 0 }, bottom: { x: 0, y: OFF } };

/** What the keys ask of the dock: ⌘⌥B `"focus"`, ⌥1–⌥9 an app's place. */
type Ask = "focus" | number;
const askers = new Set<(ask: Ask) => void>();
export const askDock = (ask: Ask) => {
  for (const hear of askers) hear(ask);
};

/** The dock's two groups: the registered pins in order, then the kinds in the canvas or popup not pinned, in tree order. */
export function appsOf(all: Pane[], pins: string[], counts: Map<string, number>, popup: string | undefined): { pinned: Pane[]; open: Pane[] } {
  const of = (kind: string) => all.filter((pane) => pane.kind === kind);
  const held = new Set([...counts.keys(), ...(popup ? [popup] : [])]);
  return { pinned: pins.flatMap(of), open: [...held].filter((kind) => !pins.includes(kind)).flatMap(of) };
}

/** A ground-menu group: a heading over radio rows, a tick on the current one; `options` are lowercase ids, shown capitalised. */
function Radios<T extends string>({ heading, eid, value, options, onPick }: { heading: string; eid: string; value: T; options: readonly T[]; onPick: (next: T) => void }) {
  return (
    <Menu.Group>
      <Menu.GroupLabel className="dock-menu-head">{heading}</Menu.GroupLabel>
      <Menu.RadioGroup value={value} onValueChange={(next: T) => next !== value && onPick(next)}>
        {options.map((option) => (
          <Menu.RadioItem key={option} className="tb-item tb-item--check" value={option} closeOnClick data-eid={`${eid}.${option}`}>
            <Menu.RadioItemIndicator className="tb-check" keepMounted>
              <Check size={16} strokeWidth={1.75} aria-hidden="true" />
            </Menu.RadioItemIndicator>
            {option[0]!.toUpperCase() + option.slice(1)}
          </Menu.RadioItem>
        ))}
      </Menu.RadioGroup>
    </Menu.Group>
  );
}

export default function Dock({ deskId, onAgent }: { deskId: string; onAgent: () => void }) {
  useKeymap();
  const node = useNode<LayoutNode>(`desk/${deskId}/layout`).data;
  const [said, say] = useSaid();
  const [gallery, setGallery] = useState(false);
  const [menu, setMenu] = useState<{ pane: Pane; at: HTMLElement } | null>(null);
  const pins = usePins();
  const counts = placed(node);
  const popup = node?.panes.find((pane) => pane.paneId === node.popup)?.kind;
  const agentPane = node ? drawnAgentOf(node) : null;
  const floating = useAgentAt() === "float" && agentPane === null;
  const { pinned, open } = appsOf(panes(), pins, counts, popup);
  const tree = node?.layout.kind === "tree" ? node.layout.value : null;
  const edge = useSyncExternalStore(onSettings, () => one(EDGES, setting(DOCK_EDGE, "right"), "right"));
  const size = useSyncExternalStore(onSettings, () => one(SIZES, setting(SIZE_KEY, "medium"), "medium"));
  const row = edge === "bottom";
  const toward = TOWARD[edge];
  const drawn = useGalleryDrawn();
  const dragging = useSyncExternalStore(onKindDrag, isKindDragging);
  const held = drawn || dragging || gallery || menu !== null;
  const rail = useRef<HTMLDivElement>(null);
  const hiding = useHiding({
    key: DOCK_HIDE,
    root: rail,
    held,
    strip: (stage, x, y) =>
      edge === "bottom"
        ? atFoot(stage, x, y)
        : y >= stage.top && y < stage.bottom && (edge === "left" ? x >= stage.left - OUTSIDE && x < stage.left + STRIP : x >= stage.right - STRIP),
  });
  const { hide, shown } = hiding;
  const still = useReducedMotion() ?? false;
  // What needs the dock shows it; the hook holds it while that lasts and lets it go 300 ms after.
  useLayoutEffect(() => void (held && hiding.reveal()), [held]);
  const run = async (line: Promise<string | null>) => {
    say(null);
    say(await line);
  };
  /** An app's click: the Agent's is its pane's focus, else the float's toggle; any other kind's is `openKind`. */
  const click = (kind: string) => {
    if (kind !== "agent") return void run(openKind(deskId, kind, node));
    if (agentPane === null) return onAgent();
    void run(focusPane(deskId, agentPane).then(refusedLine));
  };
  /** The pane Close in this layout closes: the focused one when of `kind`, else the first in the canvas. */
  const closing = (kind: string) => {
    const ids = tree ? panesOf(tree.root).filter((id) => node!.panes.find((pane) => pane.paneId === id)?.kind === kind) : [];
    return ids.includes(tree?.focused ?? -1) ? tree!.focused : ids[0];
  };

  const focusFirst = () => {
    hiding.reveal();
    requestAnimationFrame(() => rail.current?.querySelector<HTMLElement>(".dock-app")?.focus());
  };

  const now = useRef({ apps: [...pinned, ...open], node, click: (_kind: string) => {}, focusFirst });
  now.current = { apps: [...pinned, ...open], node, click, focusFirst };
  useEffect(() => {
    const hear = (ask: Ask) => {
      if (ask !== "focus") {
        const pane = now.current.apps[ask - 1];
        if (pane) now.current.click(pane.kind);
        return;
      }
      now.current.focusFirst();
    };
    askers.add(hear);
    return () => void askers.delete(hear);
  }, []);
  const app = (pane: Pane, place: number) => {
    const ring = pane.kind === popup || (pane.kind === "agent" && floating);
    const marks = [counts.has(pane.kind) && "on this layout", ring && (pane.kind === popup ? "open as the popup" : "floating")].filter(Boolean).join(", ");
    return (
      <Item
        key={pane.kind}
        className="dock-app"
        data-eid={`dock.app.${pane.kind}`}
        aria-label={marks ? `${pane.label}, ${marks}` : pane.label}
        data-tip={pane.label}
        data-tip-side={toward}
        {...(place <= 9 && tipKeys("dockApp", { nth: place }))}
        data-kind={pane.kind}
        data-popup={ring || undefined}
        onClick={() => click(pane.kind)}
        onPointerDown={(event) => event.button === 0 && dragKind({ start: event, kind: pane.kind, label: pane.label, tree, onDrop: (at) => void run(landKind(deskId, pane.kind, at)) })}
        onContextMenu={(event) => {
          event.preventDefault();
          setMenu({ pane, at: event.currentTarget });
        }}
        onKeyDown={(event) => {
          if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return;
          event.preventDefault();
          setMenu({ pane, at: event.currentTarget });
        }}
      >
        <pane.Icon />
        {counts.has(pane.kind) && <i className="dock-dot" aria-hidden="true" />}
      </Item>
    );
  };

  return (
    <div className="dock-rail" ref={rail} data-edge={edge} data-size={size} data-hide={hide || undefined} data-shown={shown || undefined}>
      {/* The pointer's arrival on the tab shows the dock with no rest, and it holds it as the dock does; ⌘⌥B is its key. */}
      {hide && (
        <button
          type="button"
          className="dock-handle"
          data-eid="dock.handle"
          data-shown={shown || undefined}
          aria-label="Show the dock"
          tabIndex={-1}
          {...hiding.over}
          onPointerEnter={() => {
            hiding.over.onPointerEnter();
            hiding.reveal();
          }}
          onClick={focusFirst}
        >
          <ChevronLeft size={16} strokeWidth={2} aria-hidden="true" />
        </button>
      )}
      {/* Hidden, it slides off its edge and fades; shown, it slides back, each on `drawer`. */}
      <motion.div className="dock-slide" initial={false} animate={shown ? { x: 0, y: 0, opacity: 1 } : { ...AWAY[edge], opacity: 0 }} transition={still ? { duration: 0 } : drawer()}>
        <Toolbar.Root
          orientation={row ? "horizontal" : "vertical"}
          className="dock"
          data-eid="dock"
          aria-label="Dock"
          inert={!shown}
          render={(props) => <Float {...props} corner="--r-capsule" />}
          {...hiding.over}
        >
          <div className="dock-grp" data-eid="dock.pins">
            {pinned.map((pane, i) => app(pane, i + 1))}
          </div>
          <Toolbar.Separator className="dock-sep" />
          {open.length > 0 && (
            <>
              <div className="dock-grp" data-eid="dock.open">
                {open.map((pane, i) => app(pane, pinned.length + i + 1))}
              </div>
              <Toolbar.Separator className="dock-sep" />
            </>
          )}
          <Popover.Root open={gallery} onOpenChange={setGallery}>
            <Item render={<PopoverTrigger />} className="dock-app" data-eid="dock.library" aria-label="All panes" data-tip="All panes" data-tip-side={toward}>
              <LayoutGrid size={16} strokeWidth={1.75} aria-hidden="true" />
            </Item>
            <GalleryPop deskId={deskId} side={toward} onLeave={() => setGallery(false)} />
          </Popover.Root>
        </Toolbar.Root>
      </motion.div>
      <Menu.Root open={menu !== null} onOpenChange={(next) => !next && setMenu(null)}>
        {menu && (
          <MenuPop side={toward} anchor={menu.at} finalFocus={{ current: menu.at }} data-eid={`dock.app.${menu.pane.kind}.menu`}>
            <Menu.Item className="tb-item" data-eid={`dock.app.${menu.pane.kind}.pin`} onClick={() => pin(menu.pane.kind, !pins.includes(menu.pane.kind))}>
              {pins.includes(menu.pane.kind) ? "Unpin" : "Pin to dock"}
            </Menu.Item>
            <Menu.Item className="tb-item" data-eid={`dock.app.${menu.pane.kind}.add`} onClick={() => void run(layoutAct(deskId, addPane(deskId, menu.pane.kind)))}>
              Add to canvas
            </Menu.Item>
            {counts.has(menu.pane.kind) && (
              <Menu.Item className="tb-item" data-eid={`dock.app.${menu.pane.kind}.close`} onClick={() => void run(closePaneAct(deskId, closing(menu.pane.kind)!).then(refusedLine))}>
                Close in this layout
              </Menu.Item>
            )}
          </MenuPop>
        )}
      </Menu.Root>
      <HidingMenu hiding={hiding} eid="dock.menu" item="dock.menu.hide" side={toward} anchor={() => rail.current?.querySelector(".dock") ?? null}>
        <Radios heading="Position on screen" eid="dock.menu.edge" value={edge} options={EDGES} onPick={(next) => keep(DOCK_EDGE, next)} />
        <Radios heading="Size" eid="dock.menu.size" value={size} options={SIZES} onPick={(next) => keep(SIZE_KEY, next)} />
      </HidingMenu>
      <Said as="p" className="refusal dock-said" data-eid="dock.said" said={said} />
    </div>
  );
}
