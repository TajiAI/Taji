// A tool's picture and mark, the tiles Discover and a detail's More tools draw, and a held plugin's row, its state and switch.
import { useId, useState } from "react";
import { Blocks, FlaskConical, Sparkles } from "lucide-react";
import { Button } from "@taji/kit/liquikit/button";
import { useMarks } from "@taji/kit/book/AccountFace";
import LiveMark from "@taji/kit/ui/LiveMark";
import ListRow from "../../connections/Row";
import { openLink } from "../../link/Sheet";
import { relaunchOf, switchedOn } from "../plugins";
import { whyOff, type Row, type Tool } from "./model";
import { go } from "./store";

/** The mark a plugin declares, else a glyph of how it came: written, from a development folder, or neither. */
export function PluginMark({ id, source, size = 20 }: { id: string; source?: Row["source"]; size?: number }) {
  const src = useMarks()(id)?.src;
  const Glyph = source === "dev" ? FlaskConical : source === "written" ? Sparkles : Blocks;
  return src ? <img src={src} alt="" style={{ maxWidth: size, maxHeight: size }} /> : <Glyph size={size} strokeWidth={1.75} aria-hidden="true" />;
}

/** A press opens the tool's detail; `eid` names the tile where the same tool is drawn twice. */
export function Tile({ tool, eid = tool.eid, small }: { tool: Tool; eid?: string; small?: boolean }) {
  const [broken, setBroken] = useState(false);
  const id = useId();
  return (
    <li>
      <button type="button" className="pl-tile" data-small={small ? "" : undefined} data-eid={`${eid}.open`} data-tip={tool.line || undefined} data-tip-cut={tool.line ? id : undefined} onClick={() => go({ picked: tool.key })}>
        <span className="pl-pic">
          {tool.shot && !broken ? <img src={tool.shot.src} alt="" loading="lazy" onError={() => setBroken(true)} /> : <PluginMark id={tool.id} source={tool.row?.source} size={small ? 20 : 32} />}
        </span>
        <span className="pl-tile-words">
          <span className="pl-tile-name">
            <span className="pl-cut">{tool.name}</span>
            {tool.off && <span className="pl-off">Off</span>}
          </span>
          {tool.line && (
            <span className="pl-tile-line pl-cut" id={id}>
              {tool.line}
            </span>
          )}
        </span>
      </button>
    </li>
  );
}

/** Whether the plugin runs, why it is off where that is not your switch, and what the next launch makes of a switch since this one. */
export function RunState({ row, eid }: { row: Row; eid: string }) {
  const why = whyOff(row);
  const relaunch = relaunchOf(row);
  return (
    <span className="pl-run">
      <span className={row.enabled ? "st yours" : "pl-off"} data-eid={`${eid}.state`}>
        {row.enabled ? "On" : "Off"}
      </span>
      {why && <span data-eid={`${eid}.why`}>{why}</span>}
      {relaunch && <span data-eid={`${eid}.relaunch`}>{relaunch}</span>}
    </span>
  );
}

/** The link sheet's list of plugins, where Turn off, Turn on and Remove are posted by hand. */
export const byHand = () => openLink("plugins");

/** Turn off or Turn on; a development plugin has no switch. */
export function Turn({ row, eid }: { row: Row; eid: string }) {
  if (row.source === "dev") return null;
  const word = (row.source === "build" ? switchedOn(row) : row.enabled) ? "Turn off" : "Turn on";
  return (
    <Button size="small" data-eid={`${eid}.turn`} aria-label={`${word} ${row.name}`} onClick={byHand}>
      {word}
    </Button>
  );
}

/** A held plugin's row: its state, a written one's hosts, its switch; a press opens its detail. */
export function PluginLine({ tool }: { tool: Tool & { row: Row } }) {
  const { row, eid } = tool;
  const hosts = row.written?.hosts ?? [];
  return (
    <ListRow
      eid={eid}
      logo={<PluginMark id={row.id} source={row.source} />}
      name={row.name}
      chips={row.live === true ? <LiveMark eid={`${eid}.live`} /> : undefined}
      sub={
        <>
          <RunState row={row} eid={eid} />
          {hosts.length > 0 && <span data-eid={`${eid}.hosts`}> · Reaches {hosts.join(", ")}</span>}
        </>
      }
      trailing={<Turn row={row} eid={eid} />}
      onOpen={() => go({ picked: tool.key })}
      tip={hosts.length > 0 ? `Reaches ${hosts.join(", ")}` : undefined}
    />
  );
}
