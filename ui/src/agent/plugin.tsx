// The `agent` pane: an empty slot the conversation lies over (`Frame` draws it, `Canvas` publishes the slot), its
// switcher, Float and Pop out in the host's head. A second `agent` pane, or any while the conversation is in its own
// window, says where it is instead.
import { AppWindow, PictureInPicture2, Sparkles } from "lucide-react";
import type { Pane, PaneProps } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";
import { closePaneAct } from "../shell/layout";
import { Switcher } from "./Agent";
import { showAgent, useAgentAt, usePlacedPane } from "./place";
import { agentWindow } from "./popout";
import Act from "@taji/kit/ui/Act";

/** Whether this pane holds the conversation: none does while its own window has it. */
function useHolds({ paneId }: PaneProps): boolean {
  const placed = usePlacedPane();
  return useAgentAt() !== "window" && placed === paneId;
}

function Body(props: PaneProps) {
  const holds = useHolds(props);
  const out = useAgentAt() === "window";
  if (holds) return <div className="agent-slot" data-eid="agent.slot" />;
  return (
    <div className="framed-off agent-elsewhere" data-eid="agent.elsewhere">
      <p>{out ? "The conversation is in its own window" : "The conversation is in another pane"}</p>
      {out ? (
        <Act eid="agent.back" onClick={() => void agentWindow()?.close(true)}>
          Bring back
        </Act>
      ) : (
        props.deskId && (
          <Act eid="agent.elsewhere.close" onClick={() => void closePaneAct(props.deskId!, props.paneId)}>
            Close
          </Act>
        )
      )}
    </div>
  );
}

function Tools(props: PaneProps) {
  if (!useHolds(props)) return null;
  const float = () => {
    // Floating first, so the conversation leaves the pane for the float, never unmounting on the way.
    showAgent("float");
    if (props.deskId) void closePaneAct(props.deskId, props.paneId);
  };
  return (
    <>
      <Switcher />
      <button type="button" className="ph-x" data-eid="agent.float" aria-label="Float" data-tip="Float" onClick={float}>
        <PictureInPicture2 size={16} strokeWidth={1.75} />
      </button>
      {agentWindow() && (
        <button type="button" className="ph-x" data-eid="agent.window" aria-label="Pop out" data-tip="Pop out" onClick={() => showAgent("window")}>
          <AppWindow size={16} strokeWidth={1.75} />
        </button>
      )}
    </>
  );
}

export const agentPane: Pane = { kind: "agent", label: "Agent", Icon: lucide(Sparkles), size: { min: { w: 320, h: 400 } }, Body, Tools };
