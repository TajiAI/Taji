// Connections' Channels: every messaging arm `GET /read/channels` lists, as provider rows. Linking is the link sheet's
// (each channel's served form, seated on `channels/link`); the switch unlinks. The page takes no secret.
import { createColumnHelper } from "@tanstack/react-table";
import { CircleAlert } from "lucide-react";
import { useDisplayTz, useNode } from "@taji/plugin";
import Switch from "@taji/kit/ui/Switch";
import Table, { features } from "@taji/kit/table/Table";
import Card from "@taji/kit/ui/Card";
import { markOf } from "@taji/kit/book/AccountFace";
import type { FormsNode, LinkForm } from "../link/forms";
import type { FlowsNode } from "../link/flows";
import { openLink, unlockAgain } from "../link/Sheet";
import { OffSwitch } from "./Confirm";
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
  if (row.state === "pairing") return "Not paired: click for a new code";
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

/** A list shows a mark at 1.2x its matrix-head height (20 to 24 px): the providers' and the channels'. */
export const LIST_LOGO = 1.2;

/** A list row's name cell: its mark (an empty box keeps a row whose mark is missing in line; `null` draws none), its
 *  name, and under it the bound owner (when set) and the caption, or `error` behind the alert mark, or `warn` behind it uncoloured. */
export function RowName({ mark, name, eid, caption, error, warn, owner }: { mark: string | null; name: string; eid: string; caption: string; error?: string | null; warn?: string | null; owner?: string | null }) {
  const logo = mark === null ? undefined : markOf(mark);
  const alert = error || warn;
  return (
    <span className="prov-id">
      <span className="prov-name">
        {mark !== null && (logo ? <img className="prov-logo" src={logo.src} style={{ height: logo.height * LIST_LOGO }} alt="" data-eid={`${eid}.logo`} /> : <span className="prov-mark" />)}
        {name}
      </span>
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

const col = createColumnHelper<typeof features, Shown>();
const columns = col.columns([
  col.display({
    id: "name",
    header: "",
    cell: (c) => {
      const { row, zone } = c.row.original;
      return <RowName mark={row.id} name={row.name} eid={`chan.${row.id}`} caption={caption(row, zone)} error={row.state === "linked" ? row.error : null} owner={row.state === "linked" ? row.owner : null} />;
    },
  }),
  col.display({
    id: "link",
    header: "",
    cell: (c) => <ChannelLink {...c.row.original} />,
  }),
]);

/** The Channels card and its hint; nothing while the build has no arm or the link forms have not answered. */
export default function Channels({ board }: { board: boolean }) {
  const read = useNode<ChannelRow[]>("channels");
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const zone = useDisplayTz();
  if (!forms) return null;
  const rows = (read.data ?? [])
    .map((row) => ({ row, door: doorOf("channels/link", "channel", row.id, forms), zone }))
    // The first run's board names no terminal.
    .filter((one) => !board || one.door !== null);
  if (!read.error && rows.length === 0) return null;
  return (
    <>
      <Card>
        <div className="arms" data-eid="chan.list">
          <Table
            columns={columns}
            rows={rows}
            rowKey={(one) => one.row.id}
            empty={read.error ? `Taji could not read its channels: ${read.error.message}` : ""}
            group={() => "Channels"}
            onRow={({ row, door }) => (row.state === "locked" ? unlockAgain() : openLink(door!))}
            picks={({ row, door }) => row.state === "locked" || door !== null}
            rowProps={({ row }) => ({ className: "prov", "data-eid": `chan.${row.id}` })}
          />
        </div>
      </Card>
      <div className="hint" data-eid="chan.hint">
        An alert goes to every linked channel.
      </div>
    </>
  );
}

function ChannelLink(shown: Shown) {
  const flows = useNode<FlowsNode>("flows").data;
  if (shown.row.state === "locked") return <RowState state="locked" />;
  const flow = shown.door ? flows?.[shown.door] : undefined;
  if (flow?.hand) return <HandRow flow={flow} />;
  return <ChannelSwitch {...shown} />;
}

function ChannelSwitch({ row, door }: Shown) {
  const eid = `chan.${row.id}.link`;
  // A click on the switch is not a pick of the row.
  const keep = { onClick: (event: { stopPropagation: () => void }) => event.stopPropagation() };
  return (
    <span className="prov-sw" {...keep}>
      {row.state === "unlinked" ? (
        <Switch eid={eid} label={`Link ${row.name}`} on={false} disabled={door ? undefined : ""} onValueChange={(next) => next && door && openLink(door)} />
      ) : (
        <OffSwitch
          eid={eid}
          label={`Unlink ${row.name}`}
          title={`Unlink ${row.name}?`}
          words={row.fields.length > 0 ? "Its key leaves your vault." : "Taji stops sending to it."}
          act="Unlink"
          ask="chan.unlink"
          route="channels/unlink"
          body={{ channel: row.id }}
          node="channels"
        />
      )}
    </span>
  );
}
