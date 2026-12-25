// The rows Connections draws, by category, as the Plugins sheet lists them: each a function of the ids to draw, in order.
import { Lock } from "lucide-react";
import { Button } from "@taji/kit/liquikit/button";
import { openView } from "@taji/plugin/window";
import AgentApps from "../../connections/AgentApps";
import { ProviderLine } from "../../connections/Cards";
import Channels, { doorOf } from "../../connections/Channels";
import type { ProviderRow } from "../../connections/model";
import Remote from "../../connections/Remote";
import ListRow, { ProviderLogo, RowList } from "../../connections/Row";
import { openLink } from "../../link/Sheet";
import type { Reads, VoiceRow } from "./reads";
import { closeApps, connections } from "./store";

export function Providers({ reads, ids }: { reads: Reads; ids: string[] }) {
  const rows = ids.flatMap((id) => reads.cards.rows?.find((row) => row.key === id) ?? []);
  return (
    <RowList>
      {rows.map((row) => (
        <ProviderLine key={row.key} row={row} data={reads.cards} joined />
      ))}
    </RowList>
  );
}

/** The keyless sources that are on: a small mark and a name each, a press opening its page. */
export function Free({ rows }: { rows: ProviderRow[] }) {
  if (rows.length === 0) return null;
  return (
    <div className="pl-free" data-eid="apps.free">
      <span className="pl-free-say">On already, no account</span>
      {rows.map((row) => (
        <button key={row.key} type="button" className="pl-free-one" data-eid={`apps.free.${row.key}`} onClick={() => connections(row.key)}>
          <ProviderLogo provider={row.key} />
          {row.label}
        </button>
      ))}
    </div>
  );
}

export const PHONE = "phone";
/** The channels by id, `PHONE` the phone's row. */
export function Reaches({ ids }: { ids: string[] }) {
  const channels = ids.filter((id) => id !== PHONE);
  return (
    <>
      {ids.includes(PHONE) && <Remote name="Your phone" />}
      {channels.length > 0 && <Channels only={channels} />}
    </>
  );
}

export const Agents = ({ ids }: { ids: string[] }) => <AgentApps only={ids} />;

export const TALKS = "Talk to your agent and hear it answer";
/** A voice provider's row; a press opens Settings, where a voice is picked and a key unlinked. */
function VoiceLine({ row, door }: { row: VoiceRow; door: string | null }) {
  return (
    <ListRow
      eid={`voice.${row.id}`}
      logo={<ProviderLogo provider={row.id} />}
      name={row.name}
      sub={TALKS}
      trailing={
        row.state === "linked" ? (
          <span className="linked">
            <span className="dot" />
            Linked
          </span>
        ) : row.state === "locked" ? (
          <span className="mark">
            <Lock size={16} strokeWidth={1.75} aria-hidden />
            Vault locked
          </span>
        ) : (
          <Button size="small" data-eid={`voice.${row.id}.link`} aria-label={`Link ${row.name}`} disabled={!door} onClick={() => door && openLink(door)}>
            Link
          </Button>
        )
      }
      onOpen={() => {
        closeApps();
        openView("settings");
      }}
    />
  );
}
export function Voices({ reads, ids }: { reads: Reads; ids: string[] }) {
  const rows = ids.flatMap((id) => reads.voices.find((row) => row.id === id) ?? []);
  return (
    <RowList>
      {rows.map((row) => (
        <VoiceLine key={row.id} row={row} door={doorOf("voice/link", "provider", row.id, reads.cards.forms)} />
      ))}
    </RowList>
  );
}
