// The first run's Plugins step: what a plugin is, the four built in (each with its manifest's `card.value`), and that
// the user's agent writes more, its ask typed out as a demo.
import { useEffect, useState } from "react";
import { useReducedMotion } from "motion/react";
import { Check, Sparkles } from "lucide-react";
import { Button } from "@taji/kit/liquikit/button";
import { useNode } from "@taji/plugin";
import type { components } from "@taji/wire";
import { chosenAgent } from "../agent/chats";
import type { AgentRow } from "../link/Ask";
import { PLUGIN_ART } from "./plugin-art";

type Plugin = Pick<components["schemas"]["Plugin"], "id" | "name" | "card">;

/** The plugins every Taji carries, in the step's order. */
const BUILT_IN = ["taji-orderflow", "taji-gex", "taji-darkpool", "taji-sectors"];
const ASK = "Build a pane of unusual options volume on my watchlist";
// The demo's beats in 28 ms ticks: the placeholder, one tick a letter, a pause, then the pane made.
const TICK = 28;
const WAIT = 25;
const PAUSE = 18;
const CYCLE = WAIT + ASK.length + PAUSE + 93;

/** The ask typed out and the pane it made, again and again; whole and still under reduced motion. */
function Demo() {
  const still = useReducedMotion() ?? false;
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (still) return;
    const timer = setInterval(() => setTick((at) => (at + 1) % CYCLE), TICK);
    return () => clearInterval(timer);
  }, [still]);
  const typed = still ? ASK.length : Math.max(0, Math.min(tick - WAIT, ASK.length));
  const made = still || tick >= WAIT + ASK.length + PAUSE;
  return (
    <div className="first-plug-run" aria-hidden="true">
      <span className="first-plug-demo" data-eid="first.plugins.demo">
        {tick < WAIT && !still ? <span className="first-plug-ph">Ask your agent</span> : ASK.slice(0, typed)}
        {!still && tick >= WAIT && <span className="first-plug-caret" />}
      </span>
      <span className="first-plug-made" data-on={made} data-eid="first.plugins.made">
        <Check size={14} strokeWidth={2.4} />
        Unusual volume · new pane
      </span>
    </div>
  );
}

export default function Plugins({ onContinue }: { onContinue: () => void }) {
  const plugins = useNode<Plugin[]>("plugins").data;
  const agents = useNode<AgentRow[]>("agent/adapters").data ?? null;
  const chosen = chosenAgent(agents);
  const agent = agents?.find((one) => one.id === chosen) ?? agents?.find((one) => one.installed);
  const built = BUILT_IN.flatMap((id) => plugins?.find((row) => row.id === id) ?? []);
  return (
    <div className="first-plugins" data-eid="first.plugins">
      <div>
        <h1>Plugins make Taji yours</h1>
        <p className="first-lede">A plugin adds a pane, an indicator or a data source. These four come built in.</p>
      </div>
      <div className="first-plug-grid">
        <ul>
          {built.map((row) => (
            <li key={row.id} className="first-plug" data-eid={`first.plugin.${row.id}`}>
              <div className="first-plug-art">{PLUGIN_ART[row.id]}</div>
              <div>
                <b>
                  {row.name}
                  <span className="first-plug-chip">Built in</span>
                </b>
                {row.card && <p>{row.card.value}</p>}
              </div>
            </li>
          ))}
        </ul>
        <div className="first-plug-write" data-eid="first.plugins.write">
          <span className="first-plug-icon" aria-hidden="true">
            <Sparkles size={18} strokeWidth={1.75} />
          </span>
          <div>
            <b>{agent ? `${agent.name} writes new ones` : "Your agent writes new ones"}</b>
            <span className="first-plug-sub">{agent ? "Describe a pane, an indicator or a data source." : "Connect an agent, then describe what you want."}</span>
          </div>
          <Demo />
        </div>
      </div>
      <div className="first-next">
        <span className="first-status">Find more in Catalog, any time.</span>
        <Button variant="prominent" data-eid="first.continue" onClick={onContinue}>
          Open my desk
        </Button>
      </div>
    </div>
  );
}
