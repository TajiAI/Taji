// A panel chat's standing, in four sizes: `strip` (the link sheet, the chip's popover), `row` (a Connections row),
// `chip` (the toolbar) and `thread` (a left bar row: the sign and the word, the row draws the agent's mark). The row, chip
// and thread are faces: the surface around them owns their press.
import { verb } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import Said from "@taji/kit/ui/Said";
import { AGENT_LOGOS } from "../link/Ask";
import { STATE_LABEL, type Hand } from "../link/flows";
import "./hand.css";

/** States only a running turn reads; `needs_you` reads either way, so it offers no Stop. */
const RUNNING = new Set<Hand["state"]>(["working", "asking"]);
const CHAT = new Set<Hand["state"]>(["asking", "needs_you", "stopped", "failed"]);
/** States whose `why` is the sentence behind them, read whole on its own line. */
const WHY = new Set<Hand["state"]>(["asking", "needs_you", "failed"]);

/** The chip with nothing to say, and an approval's byline: the agent's mark and name alone (no mark for none). */
export function Quiet({ agent, name }: { agent: string | null; name: string }) {
  return (
    <span className="hand hand-chip hand-quiet">
      {agent !== null && <img className="hand-mark" src={AGENT_LOGOS[agent]} alt="" />}
      {name}
    </span>
  );
}

/** `onReview` opens the corner tile of the act the chat parked, where the surface can reach it (the window, not the sheet). */
export default function HandStrip({ hand, size, onChat, onReview }: { hand: Hand; size: "strip" | "row" | "chip" | "thread"; onChat?: () => void; onReview?: () => void }) {
  const mark = <img className="hand-mark" src={AGENT_LOGOS[hand.agent]} alt="" />;
  const sign = hand.state === "working" ? <i className="spin" aria-hidden="true" /> : <i className="hand-dot" aria-hidden="true" />;
  const label = STATE_LABEL[hand.state];
  const why = WHY.has(hand.state) ? hand.why : null;
  if (size === "chip" && hand.state === "done") return <Quiet agent={hand.agent} name={hand.name} />;
  if (size === "thread")
    return (
      <span className="hand hand-thread" data-state={hand.state}>
        {sign}
        <span className="hand-label">{label}</span>
      </span>
    );
  if (size !== "strip")
    return (
      <span className={`hand hand-${size}`} data-state={hand.state}>
        {mark}
        {sign}
        {size === "row" ? `${hand.name} · ${label}` : (
          <>
            {hand.name}
            <span className="hand-label">{label}</span>
          </>
        )}
      </span>
    );
  return (
    <div role="group" aria-label="Your agent" className="hand hand-strip" data-eid="hand" data-state={hand.state}>
      {mark}
      <Said as="p" className="hand-say">
        <span className="hand-name">{hand.name}</span>
        {sign}
        {label}
      </Said>
      {hand.last && <span className="hand-last">{hand.last.text}</span>}
      <span className="hand-acts">
        {hand.state === "asking" && onReview && (
          <Button size="small" type="button" data-eid="hand.review" onClick={onReview}>
            Review
          </Button>
        )}
        {CHAT.has(hand.state) && onChat && (
          <Button size="small" type="button" data-eid="hand.chat" onClick={onChat}>
            Show chat
          </Button>
        )}
        {hand.flow !== null && (
          <Button size="small" variant="clear" type="button" data-eid="hand.take" onClick={() => void verb("flow/take", { flow: hand.flow })}>
            Take over
          </Button>
        )}
        {RUNNING.has(hand.state) && (
          <Button size="small" type="button" data-eid="hand.stop" onClick={() => void verb("agent/cancel", { session: hand.session })}>
            Stop
          </Button>
        )}
      </span>
      {why && <p className="hand-why">{why}</p>}
    </div>
  );
}
