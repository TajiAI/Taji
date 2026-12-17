// Connections' agent apps: each platform `GET /read/agent` lists, with Connect, which posts `agent/connect` for that one and
// says the kernel's answer on its row until the next press. Mounting posts `agent/detect` once, so an app installed since Taji started is listed. Nothing where this build has no `taji-register` (`platforms` null).
import { createColumnHelper } from "@tanstack/react-table";
import { useEffect, useState } from "react";
import type { components } from "@taji/wire";
import { invalidate, useNode, verb } from "@taji/plugin";
import Act from "@taji/kit/ui/Act";
import Card from "@taji/kit/ui/Card";
import Table, { features } from "@taji/kit/table/Table";
import { refusal } from "../link/forms";
import { RowName } from "./Channels";

type Platform = components["schemas"]["Platform"];
type Registration = components["schemas"]["AgentRegistration"];
/** A press's answer: `done`, connected; else the refusal's sentence. */
type Said = { done: true } | { error: string };
type Shown = { row: Platform; said: Said | undefined; busy: boolean; connect: (row: Platform) => void };

const caption = (row: Platform, said: Said | undefined) =>
  said && "done" in said ? `Connected: start a new session in ${row.name}` : row.current ? "Connected" : row.registered ? "Set up for another copy of Taji" : "Not connected";

const col = createColumnHelper<typeof features, Shown>();
const columns = col.columns([
  col.display({
    id: "name",
    header: "",
    cell: (c) => {
      const { row, said } = c.row.original;
      return <RowName mark={null} name={row.name} eid={`agentapp.${row.id}`} caption={caption(row, said)} error={said && "error" in said ? said.error : null} />;
    },
  }),
  col.display({
    id: "connect",
    header: "",
    cell: (c) => {
      const { row, said, busy, connect } = c.row.original;
      if (row.current || (said && "done" in said)) return null;
      return (
        <Act className="vr-act" eid={`agentapp.${row.id}.connect`} disabled={busy} aria-label={`Connect ${row.name}`} onClick={() => connect(row)}>
          Connect
        </Act>
      );
    },
  }),
]);

/** The apps a person most likely has, after any already set up: the order a short list keeps. */
const LIKELY = ["claude-code", "codex", "cursor", "claude-desktop"];
const rank = (row: Platform) => (row.current ? -2 : row.registered ? -1 : LIKELY.includes(row.id) ? LIKELY.indexOf(row.id) : LIKELY.length);
/** `platforms` with the set-up apps first, then the likely ones, then the rest in the kernel's order. */
export const rankApps = (platforms: Platform[]) => platforms.toSorted((a, b) => rank(a) - rank(b));

/** `few`: the rows shown, set-up and likely apps first, the rest behind More apps. */
export default function AgentApps({ few }: { few?: number }) {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  const [said, setSaid] = useState<Record<string, Said>>({});
  const [busy, setBusy] = useState(false);
  const [all, setAll] = useState(false);
  useEffect(() => void verb("agent/detect", {}).then(() => invalidate("agent")), []);
  const found = read.data?.platforms;
  if (!read.error && !found) return null;
  const ordered = few === undefined ? (found ?? []) : rankApps(found ?? []);
  const platforms = all || few === undefined ? ordered : ordered.slice(0, few);
  const more = ordered.length > platforms.length;
  const connect = async (row: Platform) => {
    setBusy(true);
    setSaid(({ [row.id]: _, ...rest }) => rest);
    const answer = await verb("agent/connect", { platforms: [row.id] });
    setBusy(false);
    const now = answer.status === 200 ? (answer.body as Registration).platforms?.find((one) => one.id === row.id) : undefined;
    const next: Said = now?.current ? { done: true } : { error: answer.status === 200 ? `${row.name} did not take Taji's entry` : refusal(answer.status, answer.body) };
    setSaid((was) => ({ ...was, [row.id]: next }));
    await invalidate("agent");
  };
  return (
    <Card>
      <div className="arms" data-eid="agentapps.list">
        <Table
          columns={columns}
          rows={platforms.map((row) => ({ row, said: said[row.id], busy, connect: (one: Platform) => void connect(one) }))}
          rowKey={(one) => one.row.id}
          empty={read.error ? `Taji could not read your agent apps: ${read.error.message}` : "Taji found no agent app on this device."}
          group={() => "Your agent apps"}
          rowProps={({ row }) => ({ className: "prov", "data-eid": `agentapp.${row.id}` })}
        />
      </div>
      {more && (
        <Act className="vr-act" eid="agentapps.more" onClick={() => setAll(true)}>
          More apps
        </Act>
      )}
    </Card>
  );
}
