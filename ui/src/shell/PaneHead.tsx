// The host's head on every pane, 28px: its title (the kind's word; none on a lone chart) or one tab per pane of its
// stack, a slot for the kind's own tools, `⋮` and `✕`; on the phone Expand before `⋮`, into the phone's theatre.
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import { EllipsisVertical, Expand, X } from "lucide-react";
import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { SHORTCUTS } from "@taji/kit/shell/shortcuts";
import { useCompact } from "@taji/kit/shell/compact";
import { said as sentence } from "@taji/kit/trade/refusal";
import { textOf } from "@taji/kit/state/item";
import { askPrompt, useMention } from "../agent/composer";
import { installedName, installedTip } from "./installed";
import { chartWord, closePaneAct, focusPane, groupChartOf, layoutAct, movePane, neighbour, refusedLine, splitRightAct, stackOf, tabWord, wordOf, type Side } from "./layout";
import Linking from "./Linking";
import Orb from "./Orb";
import type { LayoutNode, PaneKind } from "@taji/kit/shell/layout";
import Float from "@taji/kit/ui/Float";

const MOVES: { dir: "left" | "right" | "up" | "down"; word: string; side: Side; key: string }[] = [
  { dir: "left", word: "Move left", side: "left", key: "ArrowLeft" },
  { dir: "right", word: "Move right", side: "right", key: "ArrowRight" },
  { dir: "up", word: "Move up", side: "above", key: "ArrowUp" },
  { dir: "down", word: "Move down", side: "below", key: "ArrowDown" },
];

/** A move's refusal as the kernel's sentence alone, as `gallery.said` says an add's. */
export const told = (_: number, body: unknown) => sentence(body);

export default function PaneHead({
  deskId,
  node,
  paneId,
  kind,
  popup = false,
  maximized = false,
  onMaximize = null,
  refusal = null,
  onSay,
  linkable = false,
  tools = null,
}: {
  deskId: string;
  node: LayoutNode;
  paneId: number;
  kind: PaneKind;
  /** The popup is in no stack and has no neighbour: a title and ✕. */
  popup?: boolean;
  /** This pane fills the canvas. */
  maximized?: boolean;
  /** Toggles Maximize; null while the layout holds one pane. On the phone, the theatre's Expand. */
  onMaximize?: (() => void) | null;
  /** Refusal line from a canvas drag of this pane (or tab in this stack). */
  refusal?: { line: string | null; n: number } | null;
  onSay?: () => void;
  /** The kind follows a chart (`Pane.link`): the link key leads the tools. */
  linkable?: boolean;
  /** The kind's own `Tools`, after the title. */
  tools?: ReactNode;
}) {
  useKeymap();
  const phone = useCompact() === "compact";
  const [said, setSaid] = useState<string | null>(null);
  useEffect(() => {
    if (refusal) setSaid(refusal.line);
  }, [refusal]);
  const say = (line: Promise<string | null>) =>
    void line.then((next) => {
      onSay?.();
      setSaid(next);
    });
  const run = (act: Promise<{ status: number; body: unknown }>) => say(act.then(refusedLine));
  const word = wordOf(kind);
  const by = installedName(kind);
  const stack = popup ? null : stackOf(node.layout, paneId);
  const tabs = stack && stack.panes.length > 1 ? stack : null;
  const tree = node.layout.kind === "tree" ? node.layout.value : null;
  // The pane keys act on the focused pane: its controls alone name them.
  const here = tree?.focused === paneId;
  const item = chartWord(node, paneId);
  // A lone chart's title repeats its legend; two or more need theirs to tell them apart.
  const titled = kind !== "chart" || node.panes.filter((one) => one.kind === "chart").length > 1;
  const own = node.panes.find((one) => one.paneId === paneId);
  const link = own?.link ?? null;
  const mention = useMention();
  // Ask: this pane as a chip on the draft, then the composer shown and focused as ⌘K does.
  const ask = () => {
    const path = kind === "chart" ? `desk/${deskId}/chart/${paneId}/view` : `desk/${deskId}/layout`;
    const symbol = own?.symbol ? textOf(own.symbol) : null;
    mention({ uri: `taji://${path}`, path, name: symbol ? `${word} · ${symbol}` : word, text: [word, symbol, own?.timeframe].filter(Boolean).join(" ") });
    askPrompt();
  };
  // The pane's Move row for `dir`: to that side of its neighbour, none at an edge.
  const moveTo = (id: number, { dir, side }: (typeof MOVES)[number]) => {
    const to = tree ? neighbour(tree, id, dir) : null;
    if (to !== null) say(layoutAct(deskId, movePane(deskId, id, side, to), told));
  };
  // ⌥ + an arrow on the head or one of its tabs, as the Move rows; ahead of the tab list's own arrows.
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const move = MOVES.find(({ key }) => key === event.key);
    if (!event.altKey || !move || popup || !event.currentTarget.contains(event.target as Node)) return;
    event.preventDefault();
    event.stopPropagation();
    const tab = (event.target as Element).closest<HTMLElement>('[data-eid="pane.tab"]');
    moveTo(tab ? Number(tab.dataset.pane) : paneId, move);
  };

  return (
    <div className="pane-head" data-eid="pane.head" data-drag="" onKeyDownCapture={onKey}>
      {tabs ? (
        <Tabs.Root className="ph-tabs" value={String(tabs.active)} onValueChange={(value) => run(focusPane(deskId, Number(value)))}>
          <Tabs.List className="ph-tablist" data-eid="pane.tabs" aria-label="Panes in this stack" activateOnFocus>
            {tabs.panes.map((id) => (
              <Tabs.Tab key={id} className="ph-tab" value={String(id)} data-eid="pane.tab" data-pane={id}>
                {tabWord(node, id)}
              </Tabs.Tab>
            ))}
          </Tabs.List>
        </Tabs.Root>
      ) : titled ? (
        <>
          <span className="ph-kind" data-eid="pane.kind" data-tip={by === null ? undefined : installedTip(by)}>
            {word}
          </span>
          {item && <span className="ph-item" data-eid="pane.item">{item}</span>}
        </>
      ) : null}
      <div className="ph-tools" data-eid="pane.tools">
        {linkable && <Linking deskId={deskId} paneId={paneId} link={link} idle={link !== null && groupChartOf(node, paneId) === null} say={say} />}
        {tools}
      </div>
      {said && <span className="ph-said" role="status">{said}</span>}
      <button type="button" className="ph-place ph-ask" data-eid="pane.ask" aria-label={`Ask about the ${word} pane`} data-tip="Ask the agent about this pane" onClick={ask}>
        <Orb size={16} />
      </button>
      {phone && onMaximize && (
        <button type="button" className="ph-x" data-eid="pane.expand" aria-label={`Expand ${word}`} data-tip={`Expand ${word}`} onClick={onMaximize}>
          <Expand size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      )}
      {!popup && (
        <Menu.Root>
          <Menu.Trigger className="ph-x" data-eid="pane.menu" aria-label="Pane menu" data-tip="Pane menu">
            <EllipsisVertical size={16} strokeWidth={1.75} />
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={4}>
              <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="pane.actions">
                {tabs && (
                  <Menu.Item className="ctx" data-eid="pane.split_out" onClick={() => say(layoutAct(deskId, movePane(deskId, paneId, "right", paneId), told))}>
                    <span className="lb">Split out</span>
                  </Menu.Item>
                )}
                <Menu.Item className="ctx" data-eid="pane.split_right" onClick={() => say(splitRightAct(deskId, node, paneId, told))}>
                  <span className="lb">{SHORTCUTS.splitRight.label}</span>
                  {here && <span className="kb">{keyLabel("splitRight")}</span>}
                </Menu.Item>
                {MOVES.map((move) => (
                  <Menu.Item
                    className="ctx"
                    key={move.dir}
                    data-eid={`pane.move.${move.dir}`}
                    disabled={!tree || neighbour(tree, paneId, move.dir) === null}
                    onClick={() => moveTo(paneId, move)}
                  >
                    <span className="lb">{move.word}</span>
                  </Menu.Item>
                ))}
                <Menu.Item className="ctx" data-eid="pane.maximize" disabled={onMaximize === null} onClick={() => onMaximize?.()}>
                  <span className="lb">{maximized ? "Restore" : "Maximize"}</span>
                  {here && <span className="kb">{keyLabel("maximize")}</span>}
                </Menu.Item>
                <Menu.Item className="ctx" data-eid="pane.close_row" onClick={() => run(closePaneAct(deskId, paneId))}>
                  <span className="lb">Close</span>
                  {here && <span className="kb">{keyLabel("closePane")}</span>}
                </Menu.Item>
              </Menu.Popup>
            </Menu.Positioner>
          </Menu.Portal>
        </Menu.Root>
      )}
      {popup && (
        <button type="button" className="ph-place" data-eid="popup.place" data-tip="Place in the layout; drag to choose where" onClick={() => say(layoutAct(deskId, movePane(deskId, paneId, "right"), told))}>
          Place
        </button>
      )}
      <button
        type="button"
        className="ph-x"
        data-eid="pane.close"
        aria-label={`Close the ${word} pane`}
        data-tip={`Close the ${word} pane`}
        {...tipKeys("closePane", { here })}
        onClick={() => run(closePaneAct(deskId, paneId))}
      >
        <X size={16} strokeWidth={1.75} />
      </button>
    </div>
  );
}
