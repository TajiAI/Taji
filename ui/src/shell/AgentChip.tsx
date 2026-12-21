// The toolbar's agent chip, beside the book chip: the first of `read/agent`'s `hands` (the kernel orders them), else the
// last-used agent's quiet mark and name, none before an agent was used and nothing Taji started waits unread; a count of
// those while any is. Its popover a strip per hand, Open chat and the turns Taji started (`Wakes.tsx`); a hand's Review
// closes it onto that chat's approval card, a started turn's row onto its chat on its desk.
import { Popover } from "@base-ui/react/popover";
import { useRef, useState } from "react";
import { invalidate, say, switchDesk, useNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import { PopoverTrigger } from "@taji/kit/ui/Pop";
import { Item } from "@taji/kit/ui/bar";
import { Updown } from "@taji/kit/ui/Select";
import { refusalLine } from "@taji/kit/trade/refusal";
import { badge } from "@taji/kit/chart/alerts";
import HandStrip, { Quiet } from "../agent/HandStrip";
import Wakes, { useWakes } from "../agent/Wakes";
import type { ChatAsk } from "../agent/chats";
import type { AgentRow } from "../link/Ask";
import type { Hand } from "../link/flows";
import { tileOf } from "./Approvals";
import "./side.css";

/** `GET /read/agent`, the part the chip reads; `hands` absent reads as none. */
type AgentNode = { hands?: Hand[] };

/** `onChat(null)` shows the conversation; an ask opens that chat. `deskId` is the active desk's. */
export default function AgentChip({ deskId, onChat }: { deskId: string | null; onChat: (ask: ChatAsk | null) => void }) {
  const hands = useNode<AgentNode>("agent").data?.hands ?? [];
  const last = useNode<AgentRow[]>("agent/adapters").data?.find((one) => one.last && one.installed);
  const [open, setOpen] = useState(false);
  /** The chat whose Review closed the popover: focus lands on its card, else back on the chip. */
  const review = useRef<string | null>(null);
  const unread = useWakes()?.unread ?? 0;
  const top = hands[0];
  if (top === undefined && last === undefined && unread === 0) return null;
  const chat = () => {
    setOpen(false);
    onChat(null);
  };
  /** Another desk's chat opens on that desk, as the left bar's thread does. */
  const wake = async (ask: { desk: string; agent: string; session: string }) => {
    setOpen(false);
    if (ask.desk !== deskId) {
      const answer = await switchDesk(ask.desk);
      if (answer.status !== 200) return say(refusalLine(answer.status, answer.body));
      await invalidate("ui");
    }
    onChat(ask);
  };
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Item render={<PopoverTrigger />} className="select hand-trigger" data-eid="toolbar.agent">
        {top ? <HandStrip hand={top} size="chip" /> : last ? <Quiet agent={last.id} name={last.name} /> : <Quiet agent={null} name="Agent" />}
        {unread > 0 && (
          <span className="sd-badge" role="img" aria-label={`${unread} unread`}>
            {badge(unread)}
          </span>
        )}
        <Updown />
      </Item>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          <Popover.Popup
            className="hand-pop"
            data-eid="toolbar.agent.popup"
            render={(props) => <Float {...props} />}
            finalFocus={() => {
              const session = review.current;
              review.current = null;
              return (session !== null && tileOf(session)) || true;
            }}
          >
            <div className="hand-pop-head">
              <Popover.Title className="hand-pop-title">Agent</Popover.Title>
              <Button size="small" type="button" data-eid="toolbar.agent.chat" onClick={chat}>
                Open chat
              </Button>
            </div>
            {hands.map((hand) => (
              <HandStrip
                key={hand.session}
                hand={hand}
                size="strip"
                onChat={chat}
                onReview={() => {
                  review.current = hand.session;
                  setOpen(false);
                }}
              />
            ))}
            <Wakes onOpen={(row) => void wake(row)} />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
