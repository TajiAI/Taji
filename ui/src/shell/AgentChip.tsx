// The toolbar's agent chip, beside the book chip: the first of `read/agent`'s `hands` (the kernel orders them), else the
// last-used agent's quiet mark and name, none before an agent was used. Its popover a strip per hand and Open chat; a
// hand's Review closes it onto that chat's approval card.
import { Popover } from "@base-ui/react/popover";
import { useRef, useState } from "react";
import { useNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import { Item } from "@taji/kit/ui/bar";
import { Updown } from "@taji/kit/ui/Select";
import HandStrip, { Quiet } from "../agent/HandStrip";
import type { AgentRow } from "../link/Ask";
import type { Hand } from "../link/flows";
import { tileOf } from "./Approvals";

/** `GET /read/agent`, the part the chip reads; `hands` absent reads as none. */
type AgentNode = { hands?: Hand[] };

export default function AgentChip({ onChat }: { onChat: () => void }) {
  const hands = useNode<AgentNode>("agent").data?.hands ?? [];
  const last = useNode<AgentRow[]>("agent/adapters").data?.find((one) => one.last && one.installed);
  const [open, setOpen] = useState(false);
  /** The chat whose Review closed the popover: focus lands on its card, else back on the chip. */
  const review = useRef<string | null>(null);
  const top = hands[0];
  if (top === undefined && last === undefined) return null;
  const chat = () => {
    setOpen(false);
    onChat();
  };
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Item render={<Popover.Trigger />} className="select hand-trigger" data-eid="toolbar.agent">
        {top ? <HandStrip hand={top} size="chip" /> : <Quiet agent={last!.id} name={last!.name} />}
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
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
