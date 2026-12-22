// Connections' Channels: every messaging arm `GET /read/channels` lists, as rows. Linking is the link sheet's (each
// channel's served form, seated on `channels/link`); Unlink asks first. The page takes no secret. `RowName` is the name
// cell of Settings' table rows (the Recorder, Voice).
import { CircleAlert } from "lucide-react";
import { useDisplayTz, useNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import type { FormsNode, LinkForm } from "../link/forms";
import type { FlowsNode } from "../link/flows";
import { openLink } from "../link/Sheet";
import { UnlinkAct } from "./Confirm";
import Row, { ProviderLogo, RowList } from "./Row";
import RowState, { HandRow } from "./RowState";

export type ChannelRow = {
  id: string;
  name: string;
  fields: string[];
  inbound: boolean;
  state: "unlinked" | "locked" | "pairing" | "linked";
  error: string | null;
  qr: string | null;
  /** The code to type on the phone instead of scanning the QR. */
  code: string | null;
  /** The pending pairing code the owner sends the bot while `pairing`. */
  pair: string | null;
  /** The bound owner's handle as the channel reports it; `null` when unbound. */
  owner: string | null;
  last_sent_utc: number | null;
};

const dayIn = (zone: string, ms: number) => new Date(ms).toLocaleDateString("en-CA", { timeZone: zone });

/** An epoch second in `zone`: its time today, else its day. */
export function stamp(utc: number, zone: string): string {
  const ms = utc * 1000;
  return dayIn(zone, ms) === dayIn(zone, Date.now())
    ? new Date(ms).toLocaleTimeString("en-US", { timeZone: zone, hour12: false, hour: "2-digit", minute: "2-digit" })
    : new Date(ms).toLocaleDateString("en-US", { timeZone: zone, month: "short", day: "numeric" });
}

/** A row's line under its name; `zone` is the display zone. */
export function caption(row: ChannelRow, zone: string): string {
  if (row.state === "locked") return "Unlock your vault to send";
  if (row.state === "pairing") return "Not paired: Pair for a new code";
  if (row.state === "unlinked") {
    if (!row.inbound) return "Alerts only";
    return "Alerts, and your agent from your phone";
  }
  if (row.error) return row.error;
  if (row.last_sent_utc === null) return "Nothing sent yet";
  return `Last sent ${stamp(row.last_sent_utc, zone)}`;
}

/** The form seated on `route` whose body's `key` is `id`: the one that links that arm. */
export const doorOf = (route: string, key: keyof NonNullable<LinkForm["post"]>["body"], id: string, forms: LinkForm[]): string | null =>
  forms.find((one) => one.post?.route === route && one.post.body[key] === id)?.form ?? null;

type Shown = { row: ChannelRow; door: string | null; zone: string };

/** A table row's name cell: its name (an `h2` of id `heading` where the row is its section's one row and its name the
 *  section's), and under it the bound owner (when set) and the caption, or `error` behind the alert mark, or `warn` behind
 *  it uncoloured. */
export function RowName(props: { name: string; eid: string; caption: string; error?: string | null; warn?: string | null; owner?: string | null; heading?: string }) {
  const { name, eid, caption, error, warn, owner, heading } = props;
  const alert = error || warn;
  return (
    <span className="prov-id">
      {heading ? (
        <h2 className="prov-name" id={heading}>
          {name}
        </h2>
      ) : (
        <span className="prov-name">{name}</span>
      )}
      {owner && (
        <span className="prov-cap" data-eid={`${eid}.owner`}>
          Bound to {owner}
        </span>
      )}
      <span className="prov-cap" data-eid={`${eid}.state`}>
        {alert ? (
          <span className={error ? "mark failed" : "mark"}>
            <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
            {alert}
          </span>
        ) : (
          caption
        )}
      </span>
    </span>
  );
}

/** The channels as rows with their doors: null while the build has no arm or the link forms have not answered. */
export function useChannels(): { rows: Shown[]; error: Error | null } | null {
  const read = useNode<ChannelRow[]>("channels");
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const zone = useDisplayTz();
  if (!forms) return null;
  const rows = (read.data ?? []).map((row) => ({ row, door: doorOf("channels/link", "channel", row.id, forms), zone }));
  if (!read.error && rows.length === 0) return null;
  return { rows, error: read.error };
}

/** The channels' rows, Channels' card's (Cards.tsx), or those of `only` in its order (the Plugins sheet); nothing where `useChannels` is null. */
export default function Channels({ only }: { only?: string[] }) {
  const list = useChannels();
  if (list === null) return null;
  if (list.error && list.rows.length === 0) return <p className="cx-refused">Taji could not read its channels: {list.error.message}</p>;
  const rows = only ? only.flatMap((id) => list.rows.find((one) => one.row.id === id) ?? []) : list.rows;
  return (
    <RowList eid="chan.list">
      {rows.map((shown) => {
        const { row, zone } = shown;
        const linked = row.state === "linked";
        const owner = linked ? row.owner : null;
        const error = linked ? row.error : null;
        return (
          <Row
            key={row.id}
            eid={`chan.${row.id}`}
            logo={<ProviderLogo provider={row.id} />}
            name={row.name}
            sub={
              <>
                {owner && <span data-eid={`chan.${row.id}.owner`}>Bound to {owner} · </span>}
                <span data-eid={`chan.${row.id}.state`}>
                  {error ? (
                    <span className="mark failed">
                      <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
                      {error}
                    </span>
                  ) : (
                    caption(row, zone)
                  )}
                </span>
              </>
            }
            trailing={<ChannelAct {...shown} />}
          />
        );
      })}
    </RowList>
  );
}

/** A row's one act: Link (Pair while its pairing waits), or Unlink once linked; the vault's lock or an agent's hand-off
 *  stands in its place. */
function ChannelAct({ row, door }: Shown) {
  const flows = useNode<FlowsNode>("flows").data;
  if (row.state === "locked") return <RowState state="locked" />;
  const flow = door ? flows?.[door] : undefined;
  if (flow?.hand) return <HandRow flow={flow} />;
  if (row.state === "linked")
    return (
      <UnlinkAct
        eid={`channel.${row.id}.unlink`}
        label={`Unlink ${row.name}`}
        title={`Unlink ${row.name}?`}
        words={row.fields.length > 0 ? "Its key leaves your vault." : "Taji stops sending to it."}
        act="Unlink"
        ask="chan.unlink"
        route="channels/unlink"
        body={{ channel: row.id }}
        node="channels"
      />
    );
  return (
    <Button variant="glass" size="small" data-eid={`chan.${row.id}.link`} aria-label={`${row.state === "pairing" ? "Pair" : "Link"} ${row.name}`} disabled={!door} onClick={() => door && openLink(door)}>
      {row.state === "pairing" ? "Pair" : "Link"}
    </Button>
  );
}
