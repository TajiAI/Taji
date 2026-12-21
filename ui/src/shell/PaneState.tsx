// The line a pane states its one condition on, under its head: `no_data`'s sentence (a chart's with what it needs, any
// other's with the providers that would serve it), a written product's `checking`, `waiting` (its plugin as the provider)
// and `stale` sentence (`checking` under its phase's label), or a faulted product's sentence over its stored rows (Show as
// table). The canvas and an answer draw it alike; `hidesBody` is whether the pane draws no body under it.
import Needs, { Providers } from "../link/Needs";
import { pluginOf, TableToggle } from "./Fault";
import { PhaseLabel } from "./NotBuilt";
import type { LayoutNode } from "@taji/kit/shell/layout";

type Pane = LayoutNode["panes"][number];

/** A written pane's states whose sentence is a line under the head: a fault's replaces the body (`Fault`) until Show as
 *  table turns it to the stored rows, and a stale pane draws no body, since its version no longer loads to read one. */
const SAID = new Set(["checking", "waiting", "stale"]);

const noData = (pane: Pane | undefined, bare: boolean) => (pane?.state === "no_data" && !bare ? pane.sentence ?? null : null);

/** Whether the pane's line replaces its body: a `no_data` sentence on any pane but a chart, a `stale` one on every pane. */
export const hidesBody = (pane: Pane | undefined, kind: string, bare: boolean) => (!!noData(pane, bare) && kind !== "chart") || pane?.state === "stale";

export default function PaneState({ deskId, pane, kind, bare, stored, here }: { deskId: string; pane: Pane | undefined; kind: string; bare: boolean; stored: boolean; here: boolean }) {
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
    <>
      {pane.state === "checking" && <PhaseLabel phase="checking" />}
      <p className="pane-state" role="status" data-eid="pane.state">
        {pane.state === "waiting" ? <Providers would={plugin ? [plugin] : undefined} sentence={pane.sentence} /> : <span>{pane.sentence}</span>}
        {stored && <TableToggle deskId={deskId} pane={pane} here={here} />}
      </p>
    </>
  );
}
