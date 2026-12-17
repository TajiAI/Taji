// The turns Taji started on an event (`read/agent/wakes`), in the agent chip's popover: newest first, each its kind, its
// line, when, and where it is (a running turn's live standing, else how it ended); a row with a chat opens it.
import { useNode, verb } from "@taji/plugin";
import type { components } from "@taji/wire";
import { Button } from "@taji/kit/liquikit/button";
import { ago } from "@taji/kit/news/rows";
import HandStrip from "./HandStrip";
import type { Hand } from "../link/flows";

export type WakeLog = components["schemas"]["WakeLog"];
export type Wake = components["schemas"]["Wake"];

const KIND: Record<Wake["kind"], string> = { watch: "Alert", fault: "Fault", strategy: "Strategy" };
const ENDED: Record<Exclude<Wake["state"], "running">, string> = { done: "Done", failed: "Failed", stopped: "Stopped", skipped: "Not started" };
const SHOWN = 20;

export const useWakes = () => useNode<WakeLog>("agent/wakes").data;

/** `onOpen` takes a row to its chat; the read is posted here. */
export default function Wakes({ onOpen }: { onOpen: (chat: { desk: string; agent: string; session: string }) => void }) {
  const rows = useWakes()?.rows ?? [];
  const hands = useNode<{ hands?: Hand[] }>("agent").data?.hands ?? [];
  if (rows.length === 0) return null;
  const now = Date.now();
  return (
    <section className="wakes" aria-labelledby="wakes-title" data-eid="toolbar.agent.wakes">
      <div className="wakes-head">
        <h3 id="wakes-title" className="t-label">
          Started by Taji
        </h3>
        {rows.some((row) => !row.read) && (
          <Button size="small" variant="clear" type="button" data-eid="toolbar.agent.wakes.read" onClick={() => void verb("agent/wakes/read", {})}>
            Mark all read
          </Button>
        )}
      </div>
      <ul className="wakes-rows">
        {rows.slice(0, SHOWN).map((row) => {
          const hand = row.session === null ? undefined : hands.find((one) => one.session === row.session);
          const body = (
            <>
              <span className="wakes-line">
                <i className={row.read ? "wakes-seen" : "hand-dot"} aria-label={row.read ? undefined : "Unread"} role={row.read ? undefined : "img"} />
                <span className="wakes-kind">{KIND[row.kind]}</span>
                <span className="wakes-text">{row.title}</span>
                <span className="wakes-at">{ago(row.at_utc * 1000, now)}</span>
              </span>
              <span className="wakes-state">
                {hand ? <HandStrip hand={hand} size="thread" /> : <span className="wakes-word">{row.state === "running" ? "Running" : ENDED[row.state]}</span>}
                {row.folded > 0 && <span className="wakes-folded">+{row.folded} more</span>}
              </span>
              {(row.state === "failed" || row.state === "skipped") && row.why && <span className="wakes-why">{row.why}</span>}
            </>
          );
          const { session, desk, agent } = row;
          return (
            <li key={row.id}>
              {session !== null && desk !== null && agent !== null ? (
                <button
                  type="button"
                  className="wakes-row"
                  data-eid="toolbar.agent.wake"
                  onClick={() => {
                    void verb("agent/wakes/read", { ids: [row.id] });
                    onOpen({ desk, agent, session });
                  }}
                >
                  {body}
                </button>
              ) : (
                <div className="wakes-row" data-eid="toolbar.agent.wake">
                  {body}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
