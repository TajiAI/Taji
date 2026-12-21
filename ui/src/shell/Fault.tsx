// A written pane's fault (Fault2): the kernel's sentence in place of the body, never its last rows, and three acts, each
// with its key on the focused pane: Fix asks the agent about the pane (its chip carries the sentence), Show as table
// toggles the pane to the product's stored rows (`Canvas.tsx` draws them under the sentence), Revert seats the newest
// older version that runs. The keys act on the focused written pane from `Frame.tsx`. Under them, on a written tool's pane,
// a switch that lets the user's agent start on the tool's next fault unasked (`taji.agent.wakes`), outside the alert so
// its turning is not announced as the fault. A framed pane's fault (`FrameFault`) is the host's: its sentence naming the plugin,
// the frame's words set apart as the plugin's, and Reload, Fix, Show as table over its own product, and Revert on a written one.
import { useState, useSyncExternalStore } from "react";
import { read, runsBefore, seatAt, seatSaid, useNode } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import type { LayoutNode } from "@taji/kit/shell/layout";
import Act from "@taji/kit/ui/Act";
import Switch from "@taji/kit/ui/Switch";
import type { components } from "@taji/wire";
import { askPrompt, faultMention, paneMention, stampOf, useMention } from "../agent/composer";
import { useWakeOptIn } from "../agent/wakeOptIn";
import { bindFrameFault, type FrameFaultProps } from "./installed";

type Pane = LayoutNode["panes"][number];
type Versions = components["schemas"]["PluginVersions"];

/** The written plugin whose product the pane shows: its `origin`'s `<id>@N` less the version; null for any other pane. */
export const pluginOf = (pane: Pick<Pane, "origin">): string | null => {
  const name = pane.origin?.name;
  return name ? name.slice(0, name.lastIndexOf("@")) : null;
};

export const versionsPath = (id: string) => `plugins/${id}/versions`;

/** `base`'s tool seated at the newest older version that runs, as read now, and its line: what runs now, else why not. */
export async function revertBase(base: string): Promise<{ line: string; seated: boolean }> {
  const back = runsBefore((await read(`${base}/versions`)) as Versions);
  return back === null ? { line: "No earlier version runs.", seated: false } : seatSaid(base, back);
}

/** The Desk custom a `taji.card` over a custom's source shows, its `@N` pin dropped; null for any other props. */
export function bareIndicator(props: unknown): string | null {
  const name = (props as { indicator?: unknown } | null | undefined)?.indicator;
  return typeof name === "string" ? name.split("@")[0]! : null;
}

/** The product read a `taji.table` or `taji.card` over a product draws; null for any other props. */
export function productOf(props: unknown): { product: string; words: Record<string, string> } | null {
  const own = props as { source?: { product?: unknown; words?: unknown }; product?: unknown; words?: unknown } | null | undefined;
  const read = own?.source ?? own;
  return typeof read?.product === "string" ? { product: read.product, words: (read.words ?? {}) as Record<string, string> } : null;
}

/** A `taji.table`'s props over the pane's product and words as stored: the seated version throws, so nothing is fetched. */
export function storedTable(pane: Pick<Pane, "props">): { source: { product: string; words: Record<string, string> } } | null {
  const read = productOf(pane.props);
  return read && { source: { product: read.product, words: { ...read.words, store_only: "1" } } };
}

/** The faulted panes Show as table turned to their stored rows, by `<desk>/<pane>`: the window's alone, never the kernel's. */
const shown = new Set<string>();
const told = new Set<() => void>();
let turns = 0;

export const tabled = (deskId: string, paneId: number) => shown.has(`${deskId}/${paneId}`);

/** Show as table, or back to the fault view. */
export function toggleTable(deskId: string, paneId: number): void {
  const key = `${deskId}/${paneId}`;
  if (!shown.delete(key)) shown.add(key);
  turns++;
  told.forEach((tell) => tell());
}

function hear(tell: () => void): () => void {
  told.add(tell);
  return () => void told.delete(tell);
}
const turned = () => turns;

/** Re-renders on each toggle; read `tabled` after it. */
export const useTabled = (): number => useSyncExternalStore(hear, turned);

/** The toggle, on the fault view and on the sentence over the stored rows; its key named on the focused pane alone. */
export function TableToggle({ deskId, pane, here }: { deskId: string; pane: Pick<Pane, "paneId" | "props">; here: boolean }) {
  useTabled();
  if (!productOf(pane.props)) return null;
  const on = tabled(deskId, pane.paneId);
  return (
    <Act eid="pane.fault.table" {...tipKeys("showTable", { here })} onClick={() => toggleTable(deskId, pane.paneId)}>
      {on ? "Show the fault" : "Show as table"} {here && <kbd>{keyLabel("showTable")}</kbd>}
    </Act>
  );
}

function WakeSwitch({ id }: { id: string }) {
  const [on, set] = useWakeOptIn("plugins", id);
  return <Switch eid="pane.fault.wake" label="Let my agent fix this unprompted" caption on={on} onValueChange={set} />;
}

export default function Fault({ deskId, pane, word, here }: { deskId: string; pane: Parameters<typeof paneMention>[1]; word: string; here: boolean }) {
  useKeymap();
  const mention = useMention();
  const [line, setLine] = useState<string | null>(null);
  const id = pluginOf(pane);
  const back = useNode<Versions, number | null>(id ? versionsPath(id) : null, runsBefore).data ?? null;
  const say = (next: Promise<string | null>) => void next.then(setLine);
  const fix = () => {
    mention(paneMention(deskId, pane, word));
    askPrompt();
  };
  return (
    <div className="center pane-fault" data-eid="pane.fault">
      <div className="pane-fault-said" role="alert">
        <p data-eid="pane.fault.sentence">{pane.sentence}</p>
        <div className="pane-fault-acts">
          <Act eid="pane.fault.fix" {...tipKeys("askPane", { here })} onClick={fix}>
            Fix {here && <kbd>{keyLabel("askPane")}</kbd>}
          </Act>
          <TableToggle deskId={deskId} pane={pane} here={here} />
          {id && back !== null && (
            <Act eid="pane.fault.revert" {...tipKeys("revert", { here })} onClick={() => say(seatAt(`plugins/${id}`, back))}>
              Revert to @{back} {here && <kbd>{keyLabel("revert")}</kbd>}
            </Act>
          )}
        </div>
        {line && <p role="status">{line}</p>}
      </div>
      {id && <WakeSwitch id={id} />}
    </div>
  );
}

/** A framed pane held on its fault (`Framed`'s `fault`): `product` the plugin's own, which Show as table draws from the store. */
export function FrameFault({ pane, kind, word, row, product, sentence, message, stack, reload }: FrameFaultProps) {
  useTabled();
  const mention = useMention();
  const [line, setLine] = useState<string | null>(null);
  const written = row.source === "written";
  const back = useNode<Versions, number | null>(written ? versionsPath(row.id) : null, runsBefore).data ?? null;
  // On no desk (a page), nothing to mention or toggle under.
  const desk = pane.deskId;
  const own = { paneId: pane.paneId, props: product ? { source: { product, words: {} } } : null };
  const stored = desk !== null && tabled(desk, pane.paneId) ? storedTable(own) : null;
  const Table = stored && panes().find((one) => one.kind === "taji.table")?.Body;
  if (desk !== null && stored && Table)
    return (
      <>
        <p className="pane-state" role="status" data-eid="pane.state">
          <span>{sentence}</span>
          <TableToggle deskId={desk} pane={own} here={false} />
        </p>
        <div className="pane-body">
          <Table {...pane} props={stored} />
        </div>
      </>
    );
  const fix = (desk: string) => {
    mention(faultMention(desk, { paneId: pane.paneId, kind }, word, row.id, stampOf(row.id, row), { message, stack }));
    askPrompt();
  };
  return (
    <div className="center pane-fault" data-eid="pane.fault">
      <div className="pane-fault-said" role="alert">
        <p data-eid="pane.fault.sentence">{sentence}</p>
        {message && (
          <figure data-eid="pane.fault.plugin">
            <figcaption>{row.id} said, not Taji:</figcaption>
            <blockquote>{message}</blockquote>
          </figure>
        )}
        <div className="pane-fault-acts">
          <Act eid="pane.fault.reload" onClick={reload}>
            Reload
          </Act>
          {desk !== null && (
            <>
              <Act eid="pane.fault.fix" data-tip="Draft a question to your agent about this fault" onClick={() => fix(desk)}>
                Fix
              </Act>
              <TableToggle deskId={desk} pane={own} here={false} />
            </>
          )}
          {back !== null && (
            <Act eid="pane.fault.revert" onClick={() => void seatAt(`plugins/${row.id}`, back).then(setLine)}>
              Revert to @{back}
            </Act>
          )}
        </div>
        {line && <p role="status">{line}</p>}
      </div>
    </div>
  );
}
bindFrameFault(FrameFault);
