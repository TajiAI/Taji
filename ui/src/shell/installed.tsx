// The installed plugins' window halves: each enabled row of `GET /read/plugins` with a `ui` key becomes a `Plugin` whose
// bodies are `Framed` at the row's frame, held to the row (`Grant`), and the rows replace the installed set as they move
// (`changed plugins`). A pane stays mounted across its row's change: its body is one component per plugin and kind for the
// window's life, so its `Framed` takes the new row as a new seat, never a remount. A pane hidden (a tab, a page, a maximized neighbour, a folded
// answer) keeps its frame mounted, up to `KEPT_MAX` of them. A pane marked `page` is also a left bar entry opening it. A plugin declaring items gets one hidden home frame. Only Taji's window and a paired phone mount a
// frame: the window holds it to no host (the bridge's `frames`), the phone loads it under its frame key (`pluginUrl`) and
// its browser's own containment; a local plain browser gets the sentence saying so and no frame is made. The phone's door
// serves no written plugin's frame: there its pane is the stock table over the plugin's first own product, else a sentence.
// A frame held on its fault draws the fault's view `Fault.tsx` binds (`bindFrameFault`), over that same product where it has one.
import { useLayoutEffect, useMemo, useState, type ComponentType, type ReactElement } from "react";
import { useNode, usePaneShown, type CommandAt, type Item, type MenuAt, type PaneProps, type Plugin } from "@taji/plugin";
import { callHome, Framed, onPhone, panes, pluginUrl, setInstalled, useRegistry, type Grant } from "@taji/plugin/host";
import type { Faulted } from "@taji/plugin/frame/host";
import type { components } from "@taji/wire";
import { Loading } from "./NotBuilt";

/** A row's `ui`, as the kernel writes it (`wire/mod.rs`, `GET /read/plugins`). */
export type UiRow = {
  frame: string;
  name: string;
  panes: { kind: string; label: string; icon: string | null; page?: boolean }[];
  items: { slot: string; id: string; label: string; order: number }[];
  reads: string[];
  trades: boolean;
};
type Upstream = components["schemas"]["PluginUpstreamRow"];
export type PluginRow = {
  id: string;
  source: "installed" | "dev" | "build" | "written";
  enabled: boolean;
  claims: string[];
  verbs: { route: string }[];
  /** Its manifest's. */
  version?: string;
  ui?: UiRow | null;
  written?: { upstream: Upstream | null; head?: number | null; seated?: number | null } | null;
};
type Shown = PluginRow & { ui: UiRow };

/** Whether this page mounts frames: Taji's window, where a frame reaches no host, or a paired phone's. */
const framesHere = () => (window as unknown as { taji?: { frames?: unknown } }).taji?.frames === true || onPhone();

/** The plugin's id for each left bar page it holds in the installed set. */
const PAGES = new Map<string, string>();
/** The tip of the left bar page `id`: its plugin by id, never a name it claims (P9); undefined for one it does not hold. */
export const pageTip = (id: string): string | undefined => (PAGES.has(id) ? `From the plugin ${PAGES.get(id)}` : undefined);
/** The installed plugin's name for each pane kind it holds in the installed set. */
const NAMES = new Map<string, string>();
/** The written plugin's id for each pane kind it holds there. */
const WRITTEN = new Map<string, string>();
/** The Taji pane each written plugin there was forked from, by its id. */
const UPSTREAM = new Map<string, Upstream>();
/** The name of the installed plugin holding `word`, null for a compiled-in, written or absent one. */
export const installedName = (word: string): string | null => NAMES.get(word) ?? null;
/** The id of the written plugin holding `word`, else null. */
export const writtenBy = (word: string): string | null => WRITTEN.get(word) ?? null;
/** The Taji pane the written plugin `id` was forked from, else null. */
export const upstreamOf = (id: string): Upstream | null => UPSTREAM.get(id) ?? null;
/** The tip of an installed contribution. */
export const installedTip = (name: string) => `${name}, an installed plugin`;

/** What a framed pane held on its fault draws: the frame's fault, the pane, its kind and word, its row and its plugin's own product. */
export type FrameFaultProps = Faulted & { pane: PaneProps; kind: string; word: string; row: Pick<PluginRow, "id" | "source" | "version" | "written">; product: string | null };
/** Bound by `Fault.tsx`, which this module cannot import: its composer reaches back here. Unbound, a held fault is its sentence alone. */
let FrameFault: ComponentType<FrameFaultProps> | null = null;
export const bindFrameFault = (view: ComponentType<FrameFaultProps>) => void (FrameFault = view);

/** The plugin's first own product among its pane's reads, which its stock table draws; null for none. */
export const ownProduct = (row: Shown): string | null => row.ui.reads.find((one) => one.startsWith(`${row.id}.`)) ?? null;

/** A written pane on the phone. */
function OnPhone({ row, pane }: { row: Shown; pane: PaneProps }) {
  const product = ownProduct(row);
  const Table = panes().find((one) => one.kind === "taji.table")?.Body;
  return product && Table ? (
    <Table {...pane} props={{ source: { product } }} />
  ) : (
    <div className="framed-off" data-eid="framed.off">
      {row.id}'s pane draws only in Taji's window
    </div>
  );
}

/** Each row's `Plugin` by its row, so a reread that leaves a row as it was keeps its label and icon. */
let made = new Map<string, Plugin>();
/** Each shown row by its id, with its grant and its seat (the frame's generation): what its panes' bodies draw now. */
const ROWS = new Map<string, { row: Shown; grant: Grant; seat: string }>();
/** One body per `<id>/<kind>`, made once: a changed row redraws it with a new seat instead of mounting another. */
const BODIES = new Map<string, ComponentType<PaneProps>>();

/** The most frames kept mounted out of sight. */
export const KEPT_MAX = 4;
/** What drops each frame kept out of sight, the longest hidden first. */
const KEPT = new Set<() => void>();

/** `children` from the first time they are shown, and once hidden until `KEPT_MAX` others were hidden after them. */
function Kept({ shown, children }: { shown: boolean; children: ReactElement }) {
  const [alive, setAlive] = useState(shown);
  if (shown && !alive) setAlive(true);
  useLayoutEffect(() => {
    if (shown || !alive) return;
    const drop = () => setAlive(false);
    KEPT.add(drop);
    if (KEPT.size > KEPT_MAX) {
      const [longest] = KEPT;
      KEPT.delete(longest!);
      longest!();
    }
    return () => void KEPT.delete(drop);
  }, [shown, alive]);
  return alive ? children : null;
}

function bodyOf(id: string, kind: string): ComponentType<PaneProps> {
  const key = `${id}/${kind}`;
  const held = BODIES.get(key);
  if (held) return held;
  const Body = (props: PaneProps) => {
    useRegistry();
    const shown = usePaneShown();
    const at = ROWS.get(id);
    if (!at) return null;
    const { row, grant, seat } = at;
    if (!shown && (!framesHere() || (grant.written && onPhone()))) return null;
    if (grant.written && onPhone()) return <OnPhone row={row} pane={props} />;
    if (!framesHere())
      return (
        <div className="framed-off" data-eid="framed.off">
          {grant.written ? row.id : row.ui.name} runs only in Taji's window
        </div>
      );
    const word = row.ui.panes.find((one) => one.kind === kind)?.label ?? kind;
    const View = FrameFault;
    return (
      <Kept shown={shown}>
        <Framed
          src={row.ui.frame}
          plugin={id}
          region="panes"
          id={kind}
          props={props as unknown as Record<string, unknown>}
          grant={grant}
          seat={seat}
          hidden={!shown}
          loading={(step) => <Loading kind={kind} step={step} />}
          fault={View ? (faulted) => <View pane={props} kind={kind} word={word} row={row} product={ownProduct(row)} {...faulted} /> : undefined}
        />
      </Kept>
    );
  };
  BODIES.set(key, Body);
  return Body;
}

const grantOf = (row: Shown): Grant => {
  const sorted = (words: string[]) => words.toSorted();
  const { ui } = row;
  return {
    name: ui.name,
    verbs: sorted(row.verbs.map((one) => one.route)),
    claims: sorted(row.claims),
    reads: ui.reads,
    offer: {
      id: row.id,
      panes: sorted(ui.panes.map((one) => one.kind)),
      items: sorted(ui.items.map((one) => `${one.slot}/${one.id}`)),
    },
    written: row.source === "written",
    trades: ui.trades,
  };
};

/** A pane's glyph: its package's icon, in an `svg` so the dock's and the gallery's sizes hold it, else its label's first letter, drawn by CSS so a card's name holds the words shown. */
const iconOf =
  ({ label, icon }: UiRow["panes"][number], written: boolean) =>
  (): ReactElement =>
    // The phone's door serves no written plugin's files, its icon among them.
    icon && !(written && onPhone()) ? (
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <image href={pluginUrl(icon)} width="24" height="24" />
      </svg>
    ) : (
      <span className="pane-letter" data-letter={label.slice(0, 1)} />
    );

/** A page pane's left bar id: its kind (`<id>.<word>`, so its plugin's id leads), each character outside `[a-z0-9]` written `_` and its two hex digits, so two kinds never share one. */
export const pageId = (kind: string) => kind.replace(/[^a-z0-9]/g, (c) => `_${c.charCodeAt(0).toString(16).padStart(2, "0")}`);

export function pluginOf(row: Shown): Plugin {
  const { ui } = row;
  const written = row.source === "written";
  return {
    id: row.id,
    panes: ui.panes.map((pane) => ({ kind: pane.kind, label: pane.label, Icon: iconOf(pane, written), Body: bodyOf(row.id, pane.kind), keep: true })),
    pages: ui.panes
      .filter((pane) => pane.page)
      .map((pane, i) => ({ id: pageId(pane.kind), label: pane.label, order: 1000 + i, Icon: iconOf(pane, written), pane: pane.kind })),
    items: ui.items.map((one) =>
      one.slot === "composer.command@1"
        ? ({ ...one, slot: "composer.command@1", run: async (arg: string, at: CommandAt) => void (await callHome(row.id, "item", one.slot, one.id, { arg, at })) } satisfies Item)
        : ({ ...one, slot: one.slot as "chart.menu@1", run: (at: MenuAt) => void callHome(row.id, "item", one.slot, one.id, at) } satisfies Item),
    ),
  };
}

const NONE = {};

/** Sentences already logged, each once. */
const said = new Set<string>();

export default function Installed() {
  const rows = useNode<PluginRow[]>("plugins").data;
  const shown = useMemo(() => (rows ?? []).filter((row): row is Shown => row.enabled && !!row.ui), [rows]);
  const [kept, setKept] = useState<Shown[]>([]);
  useLayoutEffect(() => {
    ROWS.clear();
    for (const row of shown) ROWS.set(row.id, { row, grant: grantOf(row), seat: JSON.stringify(row) });
    const next = new Map(shown.map((row) => [JSON.stringify(row), made.get(JSON.stringify(row)) ?? pluginOf(row)]));
    made = next;
    const left = setInstalled([...next.values()]);
    NAMES.clear();
    WRITTEN.clear();
    UPSTREAM.clear();
    PAGES.clear();
    for (const row of shown.filter((one) => !(one.id in left))) {
      if (row.written?.upstream) UPSTREAM.set(row.id, row.written.upstream);
      for (const page of next.get(JSON.stringify(row))?.pages ?? []) PAGES.set(page.id, row.id);
      for (const { kind } of row.ui.panes) {
        if (row.source === "written") WRITTEN.set(kind, row.id);
        else NAMES.set(kind, row.ui.name);
      }
    }
    for (const sentence of Object.values(left)) {
      if (said.has(sentence)) continue;
      said.add(sentence);
      console.warn(`An installed plugin is left out: ${sentence}`);
    }
    setKept(shown.filter((one) => !(one.id in left)));
  }, [shown]);
  if (!framesHere()) return null;
  return (
    <>
      {kept
        .filter((row) => row.ui.items.length > 0)
        .map((row) => (
          <div hidden key={JSON.stringify(row)}>
            <Framed src={row.ui.frame} plugin={row.id} region="home" id={row.id} props={NONE} grant={grantOf(row)} seat={JSON.stringify(row)} />
          </div>
        ))}
    </>
  );
}
