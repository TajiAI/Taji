// The line a pane states its one condition on, under its head: `no_data`'s sentence (a chart's with what it needs, any
// other's with the providers that would serve it), a written product's `checking`, `waiting` (its plugin as the provider)
// and `stale` sentence, a faulted product's sentence over its stored rows (Show as table), or an `unread` pane's (`Unread`). The canvas and an answer draw it
// alike; `hidesBody` is whether the pane draws no body under it. `PaneUnder` is a pane under its head, that line then its body,
// as the canvas and a mini-monitor (`Monitor.tsx`) draw it; `propsOf` what a body is handed; `Sourced` a body with its pane's pick
// (`PaneSource`), set over every body the window mounts.
import { useMemo, useReducer, type ReactNode } from "react";
import { PaneSource, SourceRefused, type PaneProps } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import { Reloadable } from "../failed";
import Needs, { Providers } from "../link/Needs";
import Fault, { pluginOf, storedTable, tabled, TableToggle, useTabled } from "./Fault";
import { followedChartOf, groupChartOf, tabWord } from "./layout";
import NotBuilt from "./NotBuilt";
import type { LayoutNode } from "@taji/kit/shell/layout";

type Pane = LayoutNode["panes"][number];

/** A written pane's states whose sentence is a line under the head: a fault's replaces the body (`Fault`) until Show as
 *  table turns it to the stored rows, and a stale pane draws no body, since its version no longer loads to read one. */
const SAID = new Set(["checking", "waiting", "stale"]);

/** The state a pane is drawn by: none for a view that reads, whose parts each say their own. */
export const drawnState = (pane: Pane | undefined) => (pane?.kind === "taji.view" && pane.state !== "unread" ? undefined : pane?.state ?? undefined);

const noData = (pane: Pane | undefined, bare: boolean) => (drawnState(pane) === "no_data" && !bare ? pane?.sentence ?? null : null);

/** Whether the pane's line replaces its body: a `no_data` sentence on any pane but a chart, a `stale` or an `unread` one on every pane. */
export const hidesBody = (pane: Pane | undefined, kind: string, bare: boolean) => (!!noData(pane, bare) && kind !== "chart") || pane?.state === "stale" || pane?.state === "unread";

/** What an `unread` pane, whose stored props this Taji cannot read, draws: the kernel's sentence, then why. */
export const Unread = ({ pane }: { pane: Pick<Pane, "sentence" | "unread"> }) => (
  <p className="pane-state" role="status" data-eid="pane.state" data-fill>
    <span>{pane.sentence}</span>
    <span className="pane-state-why">{pane.unread}</span>
  </p>
);

export default function PaneState({ deskId, pane, kind, bare, stored, here }: { deskId: string; pane: Pane | undefined; kind: string; bare: boolean; stored: boolean; here: boolean }) {
  if (pane?.state === "unread") return <Unread pane={pane} />;
  const none = noData(pane, bare);
  if (none)
    return kind === "chart" ? (
      <p className="pane-state" role="status" data-eid="pane.state">
        <span>{none}</span>
        {!!pane?.would?.length && <Needs would={pane.would} sentence={none} />}
      </p>
    ) : (
      <p className="pane-state" role="status" data-eid="pane.state" data-fill>
        <Providers would={pane?.would} sentence={none} />
      </p>
    );
  if (!pane || !(SAID.has(pane.state ?? "") || stored) || !pane.sentence || bare) return null;
  const plugin = pluginOf(pane);
  return (
    <p className="pane-state" role="status" data-eid="pane.state">
      {pane.state === "waiting" ? <Providers would={plugin ? [plugin] : undefined} sentence={pane.sentence} /> : <span>{pane.sentence}</span>}
      {stored && <TableToggle deskId={deskId} pane={pane} here={here} />}
    </p>
  );
}

/** `children`, a pane's body, reading `source` (`Pane.source`) from the provider `provider` pins, null on Auto. A line before the body says
 *  the pin and the way back to Auto where a pinned read was refused, and in a pane of `any` product, which has no mark to say it on, always. */
export function Sourced({ deskId, paneId, source, provider, children }: { deskId: string; paneId: number; source: string | undefined; provider: string | null; children: ReactNode }) {
  const [refusals, tell] = useReducer((held: ReadonlyMap<string, Error>, { read, refusal }: { read: string; refusal: Error | null }) => {
    const next = new Map(held);
    if (refusal) next.set(read, refusal);
    else next.delete(read);
    return next;
  }, new Map());
  const at = useMemo(() => ({ deskId, paneId, product: source ?? null, provider, tell }), [deskId, paneId, source, provider]);
  const [refusal] = refusals.values();
  return (
    <PaneSource value={at}>
      {(refusal || source === "any") && <SourceRefused error={refusal} />}
      {children}
    </PaneSource>
  );
}

/** The provider a pane's row pins; null on Auto. */
export const pinOf = (row: { provider?: string | null } | undefined): string | null => row?.provider ?? null;

type DeskPane = PaneProps & { deskId: string };

/** What the body of `node`'s pane `paneId` is handed; `watched`, a chart follows itself, not the desk's focused one. */
export function propsOf(deskId: string, node: LayoutNode, paneId: number, { watched, ...at }: Pick<PaneProps, "active" | "maximized" | "onMaximize"> & { watched: boolean }): DeskPane {
  const record = node.panes.find((pane) => pane.paneId === paneId);
  const followed = watched && record?.kind === "chart" ? paneId : followedChartOf(node, paneId);
  return {
    deskId,
    chart: followed === null ? null : `desk/${deskId}/chart/${followed}`,
    linked: groupChartOf(node, paneId) !== null,
    place: `${deskId}/${paneId}`,
    paneId,
    props: record?.props,
    ...at,
  };
}

/** The pane under its head: its state's line, then its kind's body, its fault or, shown as a table, its stored rows. `headless`: the surface draws a bare pane no head. */
export function PaneUnder({ node, props, headless = false }: { node: LayoutNode; props: DeskPane; headless?: boolean }) {
  useTabled();
  const { deskId, paneId, active } = props;
  const record = node.panes.find((pane) => pane.paneId === paneId);
  const kind = record?.kind ?? "chart";
  const one = panes().find((pane) => pane.kind === kind);
  const built = !!record && !!one && drawnState(record) !== "not_built";
  const fault = record?.state === "fault";
  const stored = fault && tabled(deskId, paneId) ? storedTable(record) : null;
  const table = stored && panes().find((pane) => pane.kind === "taji.table");
  const bare = headless && !!one?.bare;
  const body = !built ? (
    <NotBuilt kind={kind} sentence={record?.sentence} />
  ) : stored && table ? (
    <Reloadable key="taji.table">
      <table.Body {...props} props={stored} />
    </Reloadable>
  ) : fault ? (
    <Fault deskId={deskId} pane={record} word={tabWord(node, paneId)} here={active} />
  ) : (
    <Reloadable key={kind}>
      <one.Body {...props} />
    </Reloadable>
  );
  return (
    <>
      <PaneState deskId={deskId} pane={record} kind={kind} bare={bare} stored={!!(stored && table)} here={active} />
      {/* Keyed by `built`, so a body built in place is a fresh element and enters. */}
      {hidesBody(record, kind, bare) ? null : (
        <Sourced deskId={deskId} paneId={paneId} source={one?.source} provider={pinOf(record)}>
          {one?.bare && built ? body : <div className="pane-body" key={String(built)}>{body}</div>}
        </Sourced>
      )}
    </>
  );
}
