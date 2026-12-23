// The host's head on every pane, 28px: its title (a stock pane's served title, else the kind's word; none on a chart alone in its layout), a
// stored table's badge and the kernel's sentence of the hosts each written plugin it folds reaches, or of the written plugin whose
// product the pane shows (a lone chart's too), or one tab per pane of its stack, led by a mark on a written plugin's pane, whatever it reads,
// saying Taji does not check what it draws (C1; on a fork, the Taji pane it was forked from, and once that pane changed an act asking the agent what changed), a slot for the kind's own tools, `⋮` and `✕`; on the phone Expand
// before `⋮`, into the phone's theatre; in Taji's window Pop out there, into a mini-monitor.
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import { EllipsisVertical, Expand, GitCompareArrows, PenLine, PictureInPicture2, ReceiptText, X } from "lucide-react";
import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import { SHORTCUTS } from "@taji/kit/shell/shortcuts";
import Badge from "@taji/kit/ui/Badge";
import { useCompact } from "@taji/kit/shell/compact";
import { said as sentence } from "@taji/kit/trade/refusal";
import { storedTableNode, type StoredTable } from "@taji/kit/state/study";
import { ask, useNode, Versions } from "@taji/plugin";
import type { components } from "@taji/wire";
import { askPrompt, paneMention, selectedObjects, selectionMention, useMention } from "../agent/composer";
import { installedName, installedTip, upstreamOf, writtenBy, type PluginRow } from "./installed";
import { chartWord, closePaneAct, focusPane, groupChartOf, layoutAct, movePane, neighbour, refusedLine, splitRightAct, stackOf, tabWord, wordOf, type Side } from "./layout";
import Linking from "./Linking";
import Orb from "./Orb";
import type { LayoutNode, PaneKind } from "@taji/kit/shell/layout";
import Float from "@taji/kit/ui/Float";
import { bareIndicator, pluginOf } from "./Fault";

const TRADES = "Trades · reads every account, stages orders in your ticket and asks to send them; each send waits for you";

const MOVES: { dir: "left" | "right" | "up" | "down"; word: string; side: Side; key: string }[] = [
  { dir: "left", word: "Move left", side: "left", key: "ArrowLeft" },
  { dir: "right", word: "Move right", side: "right", key: "ArrowRight" },
  { dir: "up", word: "Move up", side: "above", key: "ArrowUp" },
  { dir: "down", word: "Move down", side: "below", key: "ArrowDown" },
];

/** The mark on a written plugin's pane, on its head and its answer's: its id, that your agent wrote it, a fork's Taji pane, and that Taji
 *  does not check the figures it draws (C1), keyed on its kind alone, never on what it reads. Nothing for any other pane. */
export function WrittenMark({ kind }: { kind: string }) {
  const writer = writtenBy(kind);
  if (writer === null) return null;
  const upstream = upstreamOf(writer);
  const said = [
    `${writer}, written by your agent${upstream ? `, forked from ${upstream.title}` : ""}.`,
    upstream?.diverged && "Taji's has changed since.",
    "Taji does not check the figures it draws.",
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <span className="ph-written" data-eid="pane.written" role="img" aria-label={said} data-tip={said} data-tip-side="bottom" tabIndex={0}>
      <PenLine size={16} strokeWidth={1.75} aria-hidden="true" />
    </span>
  );
}

/** Beside it on the same heads: that the plugin's panes may trade (`[ui] trades`), and what that lets them do. */
export function TradesMark({ kind }: { kind: string }) {
  const trades = useNode<PluginRow[], boolean>("plugins", (rows) => rows.some((row) => row.enabled && row.ui?.trades && row.ui.panes.some((one) => one.kind === kind))).data === true;
  if (!trades) return null;
  return (
    <span className="ph-written" data-eid="pane.trades" role="img" aria-label="Trades" data-tip={TRADES} data-tip-side="bottom" tabIndex={0}>
      <ReceiptText size={16} strokeWidth={1.75} aria-hidden="true" />
    </span>
  );
}

/** Taji's window pops a pane out (`window/src/preload.ts` `monitor`); a browser tab and a phone have none. */
type Monitors = { open(ask: { desk: string; pane: number; title: string }): Promise<string | null>; setOnTop(pane: number, onTop: boolean): Promise<void> };
export const monitors = () => (globalThis as { taji?: { monitor?: Monitors } }).taji?.monitor;

/** A move's refusal as the kernel's sentence alone, as `gallery.said` says an add's. */
export const told = (_: number, body: unknown) => sentence(body);

/** Ask: `pane` as a chip on the draft (a chart with objects selected adds them, once read), then the composer shown and focused as ⌘K does. */
export function AskPane({ deskId, pane, word, here, onSaid }: { deskId: string; pane: Parameters<typeof paneMention>[1]; word: string; here: boolean; onSaid: (line: string) => void }) {
  const mention = useMention();
  const ask = () => {
    mention(paneMention(deskId, pane, word));
    if (pane.kind === "chart") {
      void selectedObjects(deskId, pane.paneId).then(
        (objects) => {
          if (objects.length) mention(selectionMention(deskId, pane.paneId, objects));
        },
        (error: unknown) => onSaid(`Could not read the selection: ${error instanceof Error ? error.message : String(error)}`),
      );
    }
    askPrompt();
  };
  return (
    <button type="button" className="ph-place ph-ask" data-eid="pane.ask" aria-label={`Ask about the ${word} pane`} data-tip="Ask the agent about this pane" {...tipKeys("askPane", { here })} onClick={ask}>
      <Orb size={16} />
    </button>
  );
}

type Sourced = components["schemas"]["Sourced"];

/** Each distinct `reach` of the written plugins whose columns a stored table folds, in column order. */
const reachesOf = (table: StoredTable) => [...new Set(table.columns.flatMap((column) => (column.origin?.reach ? [column.origin.reach] : [])))].join(" ");

/** After the badge, on a pane's head and an answer's: the kernel's sentence naming the written plugin whose product the pane shows (`origin`),
 * which opens its versions (its key named on the focused pane, `here`); on a `taji.card` over a Desk custom's source, the trigger of that
 * custom's versions; else that of the hosts each written plugin a stored table folds reaches; nothing for any other pane. */
export function Reach({ deskId, kind, props, origin, here, onSaid }: { deskId: string; kind: string; props: unknown; origin: Sourced | null | undefined; here: boolean; onSaid?: (line: string) => void }) {
  const folded = useNode<StoredTable, string>(storedTableNode(deskId, props), reachesOf).data;
  const reach = origin?.said ?? folded;
  const id = origin ? pluginOf({ origin }) : null;
  const custom = kind === "taji.card" ? bareIndicator(props) : null;
  if (custom)
    return (
      <Versions base={`desk/${deskId}/indicators/${custom}`} tip={`Versions of ${custom}`} className="ph-reach" eid="pane.reach" keys={tipKeys("versions", { here })} onSaid={onSaid}>
        <span className="ph-reach-said">Written on this desk</span>
      </Versions>
    );
  if (!reach) return null;
  return id ? (
    <Versions base={`plugins/${id}`} tip={reach} className="ph-reach" eid="pane.reach" keys={tipKeys("versions", { here })} onSaid={onSaid}>
      <span className="ph-reach-said">{reach}</span>
    </Versions>
  ) : (
    <span className="ph-reach" data-eid="pane.reach" data-tip={reach}>
      {reach}
    </span>
  );
}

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
  const monitor = monitors();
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
  const own = node.panes.find((one) => one.paneId === paneId);
  // A stock pane's title is the kernel's words for what it shows (View8); every other pane wears its kind's word.
  const title = own?.title ?? null;
  const word = title ?? wordOf(kind);
  const by = installedName(kind);
  const writer = writtenBy(kind);
  const upstream = writer === null ? null : upstreamOf(writer);
  const stack = popup ? null : stackOf(node.layout, paneId);
  const tabs = stack && stack.panes.length > 1 ? stack : null;
  const tree = node.layout.kind === "tree" ? node.layout.value : null;
  // The pane keys act on the focused pane: its controls alone name them.
  const here = tree?.focused === paneId;
  const item = chartWord(node, paneId);
  // A lone pane's title repeats its legend; a chart beside any other pane wears its kind word as they do.
  const titled = kind !== "chart" || node.panes.length > 1;
  const link = own?.link ?? null;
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
      <WrittenMark kind={kind} />
      <TradesMark kind={kind} />
      {upstream?.diverged && (
        <button
          type="button"
          className="ph-x"
          data-eid="pane.upstream"
          aria-label={`Ask your agent what changed in Taji's ${upstream.title.toLowerCase()}`}
          data-tip={`Ask your agent what changed in Taji's ${upstream.title.toLowerCase()}`}
          onClick={() =>
            say(ask({ text: `What changed in Taji's ${upstream.title.toLowerCase()} since I forked ${writer}, and should my fork take it?` }).then((answer) => (answer === "none" ? "Open the Agent panel to ask." : null)))
          }
        >
          <GitCompareArrows size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      )}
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
          <span className="ph-kind" data-eid="pane.kind" data-tip={by !== null ? installedTip(by) : (title ?? undefined)} data-tip-cut={by === null && title !== null ? "" : undefined}>
            {word}
          </span>
          {item && <span className="ph-item" data-eid="pane.item">{item}</span>}
          <Badge badge={own?.badge} />
          <Reach deskId={deskId} kind={kind} props={own?.props} origin={own?.origin} here={here} onSaid={setSaid} />
        </>
      ) : (
        <Reach deskId={deskId} kind={kind} props={own?.props} origin={own?.origin} here={here} onSaid={setSaid} />
      )}
      {own?.from && <span className="ph-from" data-eid="pane.from" data-tip={`Built from ${own.from}`}>{own.from}</span>}
      <div className="ph-tools" data-eid="pane.tools">
        {linkable && <Linking deskId={deskId} paneId={paneId} link={link} idle={link !== null && groupChartOf(node, paneId) === null} say={say} />}
        {tools}
      </div>
      {said && <span className="ph-said" role="status">{said}</span>}
      <AskPane deskId={deskId} pane={own ?? { paneId, kind }} word={word} here={here} onSaid={setSaid} />
      {phone && onMaximize && (
        <button type="button" className="ph-x" data-eid="pane.expand" aria-label={`Expand ${word}`} data-tip={`Expand ${word}`} onClick={onMaximize}>
          <Expand size={16} strokeWidth={1.75} aria-hidden="true" />
        </button>
      )}
      {/* The Agent pane's own Pop out is its tool: `Frame` lays the conversation over it, which a mini-monitor has none of. */}
      {!popup && monitor && kind !== "agent" && (
        <button type="button" className="ph-x" data-eid="pane.popout" aria-label={`Pop out the ${word} pane`} data-tip="Pop out into a mini-monitor" onClick={() => say(monitor.open({ desk: deskId, pane: paneId, title: word }))}>
          <PictureInPicture2 size={16} strokeWidth={1.75} aria-hidden="true" />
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
