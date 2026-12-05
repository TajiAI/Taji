// The installed plugins' window halves: each enabled row of `GET /read/plugins` with a `ui` key becomes a `Plugin` whose
// bodies are `Framed` at the row's frame, held to the row (`Grant`), and the rows replace the installed set as they move
// (`changed plugins`); a plugin declaring items gets one hidden home frame. Only Taji's window and a paired phone mount a
// frame: the window holds it to no host (the bridge's `frames`), the phone loads it under its frame key (`pluginUrl`) and
// its browser's own containment; a local plain browser gets the sentence saying so and no frame is made.
import { useLayoutEffect, useMemo, useState, type ReactElement } from "react";
import { useNode, type CommandAt, type Item, type MenuAt, type Plugin } from "@taji/plugin";
import { callHome, Framed, onPhone, pluginUrl, setInstalled, type Grant, type Region } from "@taji/plugin/host";

/** A row's `ui`, as the kernel writes it (`wire/mod.rs`, `GET /read/plugins`). */
export type UiRow = {
  frame: string;
  name: string;
  panes: { kind: string; label: string; icon: string | null }[];
  items: { slot: string; id: string; label: string; order: number }[];
  reads: string[];
};
export type PluginRow = { id: string; source: "installed" | "dev" | "build"; enabled: boolean; claims: string[]; verbs: { route: string }[]; ui?: UiRow | null };
type Shown = PluginRow & { ui: UiRow };

/** Whether this page mounts frames: Taji's window, where a frame reaches no host, or a paired phone's. */
const framesHere = () => (window as unknown as { taji?: { frames?: unknown } }).taji?.frames === true || onPhone();

/** The installed plugin's name for each pane kind it holds in the installed set. */
const NAMES = new Map<string, string>();
/** The name of the installed plugin holding `word`, null for a compiled-in or absent one. */
export const installedName = (word: string): string | null => NAMES.get(word) ?? null;
/** The tip of an installed contribution. */
export const installedTip = (name: string) => `${name}, an installed plugin`;

/** Each row's `Plugin` by its row, so a reread that leaves a row as it was keeps its bodies, and their frames, mounted. */
let made = new Map<string, Plugin>();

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
  };
};

/** A pane's glyph: its package's icon, in an `svg` so the dock's and the gallery's sizes hold it, else its label's first letter, drawn by CSS so a card's name holds the words shown. */
const iconOf =
  ({ label, icon }: UiRow["panes"][number]) =>
  (): ReactElement =>
    icon ? (
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <image href={pluginUrl(icon)} width="24" height="24" />
      </svg>
    ) : (
      <span className="pane-letter" data-letter={label.slice(0, 1)} />
    );

function pluginOf(row: Shown): Plugin {
  const grant = grantOf(row);
  const { ui } = row;
  const framed =
    (region: Region, id: string) =>
    (props: object): ReactElement =>
      framesHere() ? (
        <Framed src={ui.frame} plugin={row.id} region={region} id={id} props={props as Record<string, unknown>} grant={grant} />
      ) : (
        <div className="framed-off" data-eid="framed.off">
          {ui.name} runs only in Taji's window
        </div>
      );
  return {
    id: row.id,
    panes: ui.panes.map((pane) => ({ kind: pane.kind, label: pane.label, Icon: iconOf(pane), Body: framed("panes", pane.kind) })),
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
    const next = new Map(shown.map((row) => [JSON.stringify(row), made.get(JSON.stringify(row)) ?? pluginOf(row)]));
    made = next;
    const left = setInstalled([...next.values()]);
    NAMES.clear();
    for (const row of shown.filter((one) => !(one.id in left))) {
      for (const { kind } of row.ui.panes) NAMES.set(kind, row.ui.name);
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
            <Framed src={row.ui.frame} plugin={row.id} region="home" id={row.id} props={NONE} grant={grantOf(row)} />
          </div>
        ))}
    </>
  );
}
