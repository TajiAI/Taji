// Connections' agent apps: each platform `GET /read/agent` lists, with Connect, which posts `agent/connect` for that one and
// says the kernel's answer on its row until the next press. Mounting posts `agent/detect` once, so an app installed since Taji started is listed. Nothing where this build has no `taji-register` (`platforms` null).
import { createColumnHelper } from "@tanstack/react-table";
import { useEffect, useRef, useState } from "react";
import type { components } from "@taji/wire";
import { invalidate, useNode, verb } from "@taji/plugin";
import Act from "@taji/kit/ui/Act";
import Card from "@taji/kit/ui/Card";
import Table, { features } from "@taji/kit/table/Table";
import { refusal } from "../link/forms";
import { RowName } from "./Channels";
import type { Platform } from "./apps";
import { agentAppsAsked } from "../shell/asked";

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

export default function AgentApps() {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  const [said, setSaid] = useState<Record<string, Said>>({});
  const [busy, setBusy] = useState(false);
  useEffect(() => void verb("agent/detect", {}).then(() => invalidate("agent")), []);
  const found = read.data?.platforms;
  // Asked from the desk's Connect an agent: the list scrolls into view once drawn, and stays there while what draws
  // above it later (the provider cards, the channels) grows, until the person scrolls or acts.
  const box = useRef<HTMLDivElement>(null);
  const [asked] = useState(agentAppsAsked);
  const shown = read.error !== null || found != null;
  useEffect(() => {
    if (!shown || !asked) return;
    const list = box.current!;
    const grown = new ResizeObserver(() => list.scrollIntoView({ block: "center" }));
    for (const part of list.closest(".connections-main")?.children ?? [list]) grown.observe(part);
    const stop = () => grown.disconnect();
    const until = setTimeout(stop, 3000);
    const acts = ["wheel", "pointerdown", "keydown"] as const;
    for (const act of acts) addEventListener(act, stop, { once: true });
    return () => {
      stop();
      clearTimeout(until);
      for (const act of acts) removeEventListener(act, stop);
    };
  }, [shown, asked]);
  if (!shown) return null;
  const platforms = found ?? [];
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
      <div className="arms" data-eid="agentapps.list" ref={box}>
        <Table
          columns={columns}
          rows={platforms.map((row) => ({ row, said: said[row.id], busy, connect: (one: Platform) => void connect(one) }))}
          rowKey={(one) => one.row.id}
          empty={read.error ? `Taji could not read your agent apps: ${read.error.message}` : "Taji found no agent app on this device."}
          group={() => "Your agent apps"}
          rowProps={({ row }) => ({ className: "prov", "data-eid": `agentapp.${row.id}` })}
        />
      </div>
    </Card>
  );
}
