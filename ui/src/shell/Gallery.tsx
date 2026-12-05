// The Add pane gallery: every pane kind the window has, Taji's then each plugin's by name, a card's click posting
// `add_pane {kind}`, the agent's own call, so the kernel places it (the right half of the focused pane, the whole canvas
// when empty). One component in two hosts: a popover from `dock.library` (`GalleryPop`) and in place in
// an empty canvas. A card's menu opens its kind as the popup and pins it to the dock.
import { Menu } from "@base-ui/react/menu";
import { EllipsisVertical, Pin, Search } from "lucide-react";
import { Suspense, useEffect, useId, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { onSettings, useNode, type Pane } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { said as sentence } from "@taji/kit/trade/refusal";
import { MenuPop, PopoverPop } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { openApps } from "./Apps";
import type { PluginRow } from "./installed";
import { dragKind, landKind } from "./dragPane";
import { addPane, KINDS, layoutAct, openKind, panesOf, pin, pins } from "./layout";
import "./gallery.css";

type Section = { id: string; name: string; dev: boolean; panes: Pane[] };

/** "Taji" (its kinds in `KINDS`' order), then each enabled plugin holding a registered pane, by name; a plugin that is
 *  off lists its kinds nowhere, though a compiled-in one stays registered. */
export function sectionsOf(all: Pane[], rows: PluginRow[] | undefined): Section[] {
  const theirs = new Set((rows ?? []).flatMap((row) => row.ui?.panes.map((pane) => pane.kind) ?? []));
  const plugins = (rows ?? [])
    .flatMap((row) => {
      const held = row.enabled ? all.filter((pane) => row.ui?.panes.some((one) => one.kind === pane.kind)) : [];
      return held.length > 0 ? [{ id: row.id, name: row.ui!.name, dev: row.source === "dev", panes: held }] : [];
    })
    .sort((a, b) => a.name.localeCompare(b.name));
  const order = (pane: Pane) => {
    const at = KINDS.findIndex((one) => one.kind === pane.kind);
    return at < 0 ? KINDS.length : at;
  };
  return [{ id: "taji", name: "Taji", dev: false, panes: all.filter((pane) => !theirs.has(pane.kind)).sort((a, b) => order(a) - order(b)) }, ...plugins];
}

/** The sections' panes whose label, or whose section's name, holds `query`; a section left empty goes. */
export function matching(sections: Section[], query: string): Section[] {
  const words = query.trim().toLowerCase();
  const has = (text: string) => text.toLowerCase().includes(words);
  return sections.map((section) => ({ ...section, panes: has(section.name) ? section.panes : section.panes.filter((pane) => has(pane.label)) })).filter((section) => section.panes.length > 0);
}

/** How many panes of each kind the canvas holds (the popup is in no stack). */
export function placed(node: LayoutNode | undefined): Map<string, number> {
  const counts = new Map<string, number>();
  if (node?.layout.kind !== "tree") return counts;
  for (const id of panesOf(node.layout.value.root)) {
    const kind = node.panes.find((pane) => pane.paneId === id)?.kind;
    if (kind) counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return counts;
}

type Box = { left: number; top: number };
/** The card an arrow moves to from card `at`: ←/→ the one before or after, ↑/↓ the nearest in the row above or below
 *  (`"search"` for ↑ from the first row), Home and End the ends; null for any other key. */
export function cardTo(boxes: Box[], at: number, key: string): number | "search" | null {
  if (key === "ArrowLeft") return Math.max(0, at - 1);
  if (key === "ArrowRight") return Math.min(boxes.length - 1, at + 1);
  if (key === "Home") return 0;
  if (key === "End") return boxes.length - 1;
  if (key !== "ArrowUp" && key !== "ArrowDown") return null;
  const from = boxes[at]!;
  const sign = key === "ArrowDown" ? 1 : -1;
  const ahead = boxes.flatMap((box, i) => (sign * (box.top - from.top) > 0 ? [{ i, dy: sign * (box.top - from.top), dx: Math.abs(box.left - from.left) }] : []));
  if (ahead.length === 0) return sign > 0 ? at : "search";
  const row = Math.min(...ahead.map((one) => one.dy));
  return ahead.filter((one) => one.dy === row).sort((a, b) => a.dx - b.dx)[0]!.i;
}

const Glyph = ({ pane }: { pane: Pane }) => (
  <span className="gal-icon">
    <pane.Icon />
  </span>
);

/** What a card's well holds: the pane's `Preview` (its `Icon` at 32px while that loads), else the `Icon`. */
const Face = ({ pane }: { pane: Pane }) =>
  pane.Preview ? (
    <Suspense fallback={<Glyph pane={pane} />}>
      <pane.Preview />
    </Suspense>
  ) : (
    <Glyph pane={pane} />
  );

/** How many galleries are drawn, popover or in place: the dock shows while any is, so a card has pins to land on. */
let drawn = 0;
const drawnWakes = new Set<() => void>();
const draw = (by: 1 | -1) => {
  drawn += by;
  for (const wake of drawnWakes) wake();
};
const onDrawn = (wake: () => void) => (drawnWakes.add(wake), () => void drawnWakes.delete(wake));
export const useGalleryDrawn = () =>
  useSyncExternalStore(
    onDrawn,
    () => drawn > 0,
    () => false,
  );

/** The dock's pinned kinds, as the settings hold them. */
export const usePins = () => useSyncExternalStore(onSettings, pins, pins);

/** A card's `⋮` (out of the Tab order: a right-click, the menu key or Shift+F10 on the card is the keyboard's way). */
function CardMenu({ pane, pinned, open, onOpen, onPopup }: { pane: Pane; pinned: boolean; open: boolean; onOpen: (open: boolean) => void; onPopup: () => void }) {
  const eid = `gallery.card.${pane.kind}.menu`;
  return (
    <Menu.Root open={open} onOpenChange={onOpen}>
      <Menu.Trigger className="gal-menu" data-eid={eid} aria-label={`${pane.label} actions`} data-tip="Actions" tabIndex={-1}>
        <EllipsisVertical size={16} strokeWidth={1.75} aria-hidden="true" />
      </Menu.Trigger>
      <MenuPop align="end" data-eid={`${eid}.list`}>
        <Menu.Item className="tb-item" data-eid={`${eid}.popup`} onClick={onPopup}>
          Open as popup
        </Menu.Item>
        <Menu.Item className="tb-item" data-eid={`${eid}.pin`} onClick={() => pin(pane.kind, !pinned)}>
          {pinned ? "Unpin" : "Pin to dock"}
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}

/** `onLeave` closes the popover host when a card's drag leaves it (or Get more plugins opens the Plugins sheet). */
export default function Gallery({ deskId, onLeave }: { deskId: string; onLeave?: () => void }) {
  const [query, setQuery] = useState("");
  const [current, setCurrent] = useState(0);
  const [said, say] = useSaid();
  const [menu, setMenu] = useState<string | null>(null);
  useEffect(() => {
    draw(1);
    return () => draw(-1);
  }, []);
  const pinned = usePins();
  const search = useRef<HTMLInputElement>(null);
  const deck = useRef<HTMLDivElement>(null);
  const uid = useId();
  const sections = matching(sectionsOf(panes(), useNode<PluginRow[]>("plugins").data), query);
  const node = useNode<LayoutNode>(`desk/${deskId}/layout`).data;
  const counts = placed(node);
  const popup = node?.panes.find((pane) => pane.paneId === node.popup)?.kind;
  const firsts = sections.map((_, i) => sections.slice(0, i).reduce((n, one) => n + one.panes.length, 0));
  const stop = Math.min(current, sections.reduce((n, one) => n + one.panes.length, 0) - 1);
  const cards = () => [...(deck.current?.querySelectorAll<HTMLElement>(".gal-card") ?? [])];

  const add = async (kind: string) => {
    say(null);
    // The kernel's sentence alone: an add at its place is refused only when no stack has room.
    say(await layoutAct(deskId, addPane(deskId, kind), (_, body) => sentence(body)));
  };
  const popUp = async (kind: string) => {
    say(null);
    say(await openKind(deskId, kind, node));
  };
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const all = cards();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = at < 0 ? null : cardTo(all.map((card) => card.getBoundingClientRect()), at, event.key);
    if (to === null) return;
    event.preventDefault();
    if (to === "search") search.current?.focus();
    else all[to]!.focus();
  };

  return (
    <div className="gal">
      <label className="gal-find">
        <Search size={16} strokeWidth={1.75} aria-hidden="true" />
        <input
          ref={search}
          type="search"
          data-eid="gallery.search"
          aria-label="Search panes"
          placeholder="Search panes"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setCurrent(0);
          }}
          onKeyDown={(event) => {
            if (event.key !== "ArrowDown" || stop < 0) return;
            event.preventDefault();
            cards()[stop]?.focus();
          }}
        />
      </label>
      <Said as="p" className="refusal" data-eid="gallery.said" said={said} />
      <div className="gal-body tb-scroll">
        <div ref={deck} onKeyDown={move}>
          {sections.map((section, si) => (
            <section key={section.id} className="gal-sec" data-eid={`gallery.sec.${section.id}`} aria-labelledby={`${uid}${section.id}`}>
              <h3 className="gal-sec-name" id={`${uid}${section.id}`}>
                {section.name}
                {section.dev && <span className="gal-tag">Development</span>}
              </h3>
              <div className="gal-cards">
                {section.panes.map((pane, pi) => {
                  const n = counts.get(pane.kind) ?? 0;
                  const placed = n === 0 ? null : n === 1 ? "On this layout" : `${n} on this layout`;
                  const pinnedHere = pinned.includes(pane.kind);
                  const index = firsts[si]! + pi;
                  const marks = [placed?.toLowerCase(), pane.kind === popup && "open as the popup", pinnedHere && "pinned to the dock"].filter(Boolean).join(", ");
                  return (
                    <div
                      key={pane.kind}
                      className="gal-cell"
                      onContextMenu={(event) => {
                        event.preventDefault();
                        setMenu(pane.kind);
                      }}
                    >
                      <button
                        type="button"
                        className="gal-card"
                        data-eid={`gallery.card.${pane.kind}`}
                        // The name holds the words shown: the marks' too.
                        aria-label={marks ? `Add ${pane.label}, ${marks}` : `Add ${pane.label}`}
                        // The deck has no composite role: the card says how the keys move.
                        aria-description="Arrow keys move among panes; the menu key opens this pane's actions"
                        tabIndex={index === stop ? 0 : -1}
                        onFocus={() => setCurrent(index)}
                        onClick={() => void add(pane.kind)}
                        onPointerDown={(event) =>
                          event.button === 0 &&
                          dragKind({
                            start: event,
                            kind: pane.kind,
                            label: pane.label,
                            tree: node?.layout.kind === "tree" ? node.layout.value : null,
                            onStart: onLeave,
                            onDrop: async (at) => {
                              say(null);
                              say(await landKind(deskId, pane.kind, at));
                            },
                          })
                        }
                        onKeyDown={(event) => {
                          if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return;
                          event.preventDefault();
                          setMenu(pane.kind);
                        }}
                      >
                        <span className="gal-head">
                          <span className="gal-label">{pane.label}</span>{" "}
                          {pinnedHere && <Pin className="gal-pin" data-eid={`gallery.card.${pane.kind}.pinned`} size={12} strokeWidth={1.75} aria-hidden="true" />}
                          {placed && (
                            <span className="gal-mark" data-eid={`gallery.card.${pane.kind}.placed`}>
                              <i className="gal-dot" aria-hidden="true" />
                              {placed}
                            </span>
                          )}
                        </span>
                        <span className="gal-well" aria-hidden="true" data-popup={pane.kind === popup || undefined}>
                          <Face pane={pane} />
                        </span>
                      </button>
                      <CardMenu pane={pane} pinned={pinnedHere} open={menu === pane.kind} onOpen={(open) => setMenu(open ? pane.kind : null)} onPopup={() => void popUp(pane.kind)} />
                    </div>
                  );
                })}
              </div>
            </section>
          ))}
        </div>
        {stop < 0 && (
          <p className="gal-none" data-eid="gallery.none">
            No pane matches {query.trim()}
          </p>
        )}
        <button
          type="button"
          className="gal-more"
          data-eid="gallery.more"
          onClick={() => {
            onLeave?.();
            openApps();
          }}
        >
          Get more plugins…
        </button>
      </div>
    </div>
  );
}

/** The gallery as a popover from its trigger (inside the trigger's `Popover.Root`), staying open as panes are added. */
export const GalleryPop = ({ deskId, side, onLeave }: { deskId: string; side?: "left" | "right" | "top"; onLeave: () => void }) => (
  <PopoverPop side={side} align={side ? "center" : "end"} className="gal-pop" data-eid="gallery" aria-label="Add pane">
    <Gallery deskId={deskId} onLeave={onLeave} />
  </PopoverPop>
);
