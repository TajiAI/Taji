// Hiding, as the dock and the composer both keep it: a surface off its edge and `inert` until the pointer rests in the
// strip at that edge (REST), or, the composer's, until its orb is pressed; held while the pointer or focus is in it, a
// menu of its own is open or the caller holds it, and leaving LEAVE after none does. Each surface keeps its own setting,
// strip and holders. A ground menu's one row turns it off and on.
import { Menu } from "@base-ui/react/menu";
import { useEffect, useRef, useState, useSyncExternalStore, type FocusEvent, type MouseEvent, type ReactNode, type RefObject } from "react";
import { keep, onSettings, setting } from "@taji/plugin";
import { MenuPop } from "@taji/kit/ui/Pop";

export const DOCK_HIDE = "taji.dock.hide";
export const DOCK_EDGE = "taji.dock.edge";
export const COMPOSER_HIDE = "taji.composer.hide";
/** Each surface's Hiding when the user has not set it: both hide, the composer behind its orb. */
const HIDES: Record<string, boolean> = { [DOCK_HIDE]: true, [COMPOSER_HIDE]: true };
export const hides = (key: string) => setting(key, HIDES[key]);
/** The rest at the edge that shows it, and the wait once nothing holds it, in ms; the strip's reach inside the canvas, px. */
const REST = 150;
const LEAVE = 300;
export const STRIP = 4;

/** The canvas's foot, 4px inside it to the window's edge: a bottom dock's strip. */
export const atFoot = (stage: DOMRect, x: number, y: number) => y >= stage.bottom - STRIP && x >= stage.left && x < stage.right;

/** Whether a hidden dock lies at the canvas's foot (read live, as the strip is). */
export const dockAtFoot = () => hides(DOCK_HIDE) && setting<string>(DOCK_EDGE, "right") === "bottom";

export type Hiding = ReturnType<typeof useHiding>;

/**
 * `root`'s parent is the canvas `strip` is measured on; `strip(canvas, x, y)` is whether the pointer is in the strip; without
 * one only `reveal` shows it.
 * `held` keeps a shown surface shown (it never shows one); `off` stops the strip. `skip` is a selector whose targets keep
 * the system's own context menu.
 */
export function useHiding({ key, root, strip, held = false, off = false, skip }: { key: string; root: RefObject<HTMLElement | null>; strip?: (canvas: DOMRect, x: number, y: number) => boolean; held?: boolean; off?: boolean; skip?: string }) {
  const hide = useSyncExternalStore(onSettings, () => hides(key));
  const [revealed, setRevealed] = useState(false);
  const [ground, setGround] = useState(false);
  const holds = useRef(false);
  holds.current = held || ground;
  const shows = useRef(revealed);
  shows.current = revealed;
  const within = useRef({ pointer: false, focus: false });
  const leaving = useRef<ReturnType<typeof setTimeout> | null>(null);
  const reaches = useRef(strip);
  reaches.current = strip;
  // A focused control that unmounts fires no blur, and focus falls to the body: then nothing in it holds focus.
  const focused = () => within.current.focus && document.activeElement !== null && document.activeElement !== document.body;
  const stay = () => {
    if (leaving.current) clearTimeout(leaving.current);
    leaving.current = null;
  };
  const leaveSoon = () => {
    if (leaving.current) return;
    leaving.current = setTimeout(() => {
      leaving.current = null;
      if (!within.current.pointer && !focused() && !holds.current) setRevealed(false);
    }, LEAVE);
  };
  // Only a shown surface leaves: at mount none is, and a timer armed for nothing lands as a stray update.
  useEffect(() => void (shows.current && !held && !ground && leaveSoon()), [held, ground]);
  useEffect(() => stay, []);
  // A press outside is a click out: it forgets the pointer and focus, whose leave and blur a control unmounting under the
  // pointer never fires. React runs `onPointerDownCapture` (portaled children included) before this window listener.
  const pressed = useRef(false);
  useEffect(() => {
    if (!hide) return;
    const down = () => {
      if (pressed.current) return void (pressed.current = false);
      within.current = { pointer: false, focus: false };
      leaveSoon();
    };
    addEventListener("pointerdown", down);
    return () => removeEventListener("pointerdown", down);
  }, [hide]);
  useEffect(() => {
    if (!hide || off || !reaches.current) return;
    let rest: ReturnType<typeof setTimeout> | null = null;
    const move = (event: PointerEvent) => {
      const canvas = root.current?.parentElement?.getBoundingClientRect();
      if (!canvas) return;
      if (reaches.current?.(canvas, event.clientX, event.clientY)) {
        stay();
        rest ??= setTimeout(() => setRevealed(true), REST);
        return;
      }
      if (rest) clearTimeout(rest);
      rest = null;
      if (!within.current.pointer && !focused()) leaveSoon();
    };
    addEventListener("pointermove", move);
    return () => {
      removeEventListener("pointermove", move);
      if (rest) clearTimeout(rest);
    };
  }, [hide, off]);

  return {
    key,
    hide,
    shown: !hide || revealed,
    ground,
    setGround,
    /** Shows it now, as its key does. */
    reveal: () => setRevealed(true),
    /** Hides it now and forgets the pointer and focus: its form unmounted, which fires no blur. */
    drop: () => {
      stay();
      setRevealed(false);
      within.current = { pointer: false, focus: false };
    },
    /** For the surface's root, its menus and confirms (portaled React children) included. */
    over: {
      onPointerEnter: () => {
        within.current.pointer = true;
        stay();
      },
      onPointerLeave: () => {
        within.current.pointer = false;
        leaveSoon();
      },
      onPointerDownCapture: () => {
        pressed.current = true;
      },
      onFocus: () => {
        within.current.focus = true;
        stay();
      },
      onBlur: (event: FocusEvent<HTMLElement>) => {
        if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
        within.current.focus = false;
        leaveSoon();
      },
      onContextMenu: (event: MouseEvent<HTMLElement>) => {
        if (event.defaultPrevented || (skip && (event.target as Element).closest(skip))) return;
        event.preventDefault();
        setGround(true);
      },
    },
  };
}

/** The ground menu: `children` (its own groups) above Turn Hiding Off or On. */
export function HidingMenu({ hiding, eid, item, side, anchor, children }: { hiding: Hiding; eid: string; item: string; side: "top" | "left" | "right"; anchor: Parameters<typeof MenuPop>[0]["anchor"]; children?: ReactNode }) {
  return (
    <Menu.Root open={hiding.ground} onOpenChange={hiding.setGround}>
      <MenuPop side={side} anchor={anchor} data-eid={eid}>
        {children}
        {children && <Menu.Separator className="tb-sep" />}
        <Menu.Item className="tb-item" data-eid={item} onClick={() => keep(hiding.key, !hiding.hide)}>
          {hiding.hide ? "Turn Hiding Off" : "Turn Hiding On"}
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}
