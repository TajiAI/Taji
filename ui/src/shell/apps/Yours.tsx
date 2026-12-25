// Yours: what this Taji holds, each row with its state and its switch; what else can be done to a plugin is in its detail.
// A connection's read that is refused or still out says so among the connected, never that nothing is there.
import type { ReactNode } from "react";
import { RowList } from "../../connections/Row";
import { Agents, PHONE, Providers, Reaches, Voices } from "./Connected";
import { Part, Reading, Refusal } from "./Discover";
import { held, rowTool, SOURCE, type Row, type Tool } from "./model";
import type { Reads } from "./reads";
import { PluginLine } from "./Tools";

/** The reads the connected rows are drawn from, by category. */
const CONNECTS = ["data", "agents", "phone", "reach", "voice"] as const;

export default function Yours({ reads }: { reads: Reads }) {
  const { waits } = reads;
  if (waits.tools.refused) return <Refusal eid="apps.tools.refused">{waits.tools.refused}</Refusal>;
  if (!reads.plugins) return <Reading />;
  const mine = held(reads.plugins);
  const source = (which: Row["source"]) => {
    const rows = mine.filter((row) => row.source === which).map((row) => rowTool(row, reads.lineOf(row)) as Tool & { row: Row });
    return (
      rows.length > 0 && (
        <Part key={which} id={which} name={SOURCE[which]}>
          <div className="pl-rows">
            <RowList>
              {rows.map((tool) => (
                <PluginLine key={tool.id} tool={tool} />
              ))}
            </RowList>
          </div>
        </Part>
      )
    );
  };
  const linked = (reads.cards.rows ?? []).filter((row) => row.linked && row.form).map((row) => row.key);
  const agents = reads.agents.filter((row) => row.current).map((row) => row.id);
  const reaches = [...(reads.phone && reads.phone.state !== "unset" ? [PHONE] : []), ...reads.channels.filter((row) => row.state === "linked").map((row) => row.id)];
  const voices = reads.voices.filter((row) => row.state === "linked").map((row) => row.id);
  const connected: ReactNode[] = [
    linked.length > 0 && <Providers key="providers" reads={reads} ids={linked} />,
    agents.length > 0 && <Agents key="agents" ids={agents} />,
    reaches.length > 0 && <Reaches key="reaches" ids={reaches} />,
    voices.length > 0 && <Voices key="voices" reads={reads} ids={voices} />,
  ].filter(Boolean);
  const refused = CONNECTS.filter((id) => waits[id].refused);
  const reading = CONNECTS.some((id) => waits[id].reading && !waits[id].refused);
  const parts = [
    source("written"),
    (connected.length > 0 || reading || refused.length > 0) && (
      <Part key="connected" id="connected" name="Connected">
        {connected.length > 0 && <div className="pl-rows">{connected}</div>}
        {reading && <Reading />}
        {refused.map((id) => (
          <Refusal key={id} eid={`apps.${id}.refused`}>
            {waits[id].refused}
          </Refusal>
        ))}
      </Part>
    ),
    source("installed"),
    source("dev"),
    source("build"),
  ].filter(Boolean);
  return parts.length > 0 ? parts : <p className="pl-none">Nothing installed or connected yet.</p>;
}
