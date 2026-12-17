// The link card over the composer: the flow a hand-off of the open chat is walking (`GET /read/flows?flow=<id>`), its
// steps as segments and its state in words; a press opens the link sheet on its form. It leaves when the hand does.
import { Plus } from "lucide-react";
import { useNode } from "@taji/plugin";
import { AccountMark, StageTag } from "@taji/kit/book/AccountFace";
import { openLink } from "../link/Sheet";
import type { FormsNode } from "../link/forms";
import { STATE_LABEL, type FlowsNode, type Hand } from "../link/flows";
import "./hand.css";

/** The hand's state as the card says it: what it is doing, what it waits on the user for, or why it failed. */
export function stateWords(hand: Hand): string {
  if (hand.state === "working") return hand.last?.text ?? "Working";
  if (hand.state === "asking" || hand.state === "needs_you") return hand.why ? `Waiting on you: ${hand.why}` : "Waiting on you";
  if (hand.state === "failed") return hand.why ?? STATE_LABEL.failed;
  return STATE_LABEL[hand.state];
}

export default function FlowCard({ session }: { session: string | null }) {
  const hand = useNode<{ hands?: Hand[] }>("agent").data?.hands?.find((one) => session !== null && one.session === session && one.flow !== null);
  const id = hand?.flow ?? null;
  const flow = useNode<FlowsNode>(id && `flows?flow=${encodeURIComponent(id)}`).data?.[id ?? ""];
  const form = useNode<FormsNode>(flow ? "link/forms" : null).data?.forms.find((one) => one.form === flow?.form);
  if (!hand || !flow) return null;
  const live = form?.env === "live";
  // Only a form the sheet can open is a press: the kernel's own flows (`first`) name none.
  const Card = form ? "button" : "div";
  return (
    <Card
      {...(form ? { type: "button" as const, onClick: () => openLink(flow.form) } : {})}
      className="flow-card"
      data-eid="agent.flowcard"
      data-state={hand.state}
      data-live={live || undefined}
    >
      <span className="flow-card-head">
        {flow.plugin ? (
          <AccountMark brokerage={flow.plugin} />
        ) : (
          <span className="flow-card-none" aria-hidden="true">
            <Plus size={12} strokeWidth={2} />
          </span>
        )}
        <span className="flow-card-title">{flow.title}</span>
        {live && <StageTag live />}
      </span>
      <span className="flow-card-foot">
        {flow.steps.length > 0 && (
          <span className="flow-card-steps" role="img" aria-label={`${flow.steps.filter((one) => one.done).length} of ${flow.steps.length} steps done`}>
            {flow.steps.map((one) => (
              <i key={one.id} data-done={one.done || undefined} />
            ))}
          </span>
        )}
        <span className="flow-card-state" data-eid="agent.flowcard.state">
          {stateWords(hand)}
        </span>
      </span>
    </Card>
  );
}
