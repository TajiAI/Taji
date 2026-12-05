// The Agent window's page (`?view=agent`, `window/src/main.ts` `openAgent`): the Agent alone on the frame's field,
// on the active desk, and its focused chart while the main window shows the desk, read off the kernel, so it follows a desk switch.
import { keep, useNode } from "@taji/plugin";
import { useEffect, useState } from "react";
import "../shell/frame.css";
import { focusedChartOf } from "../shell/layout";
import type { LayoutNode } from "@taji/kit/shell/layout";
import type { DeskRow } from "@taji/kit/shell/layout";
import { windowKey } from "@taji/kit/shell/keys";
import Tip from "@taji/kit/shell/Tip";
import Agent from "./Agent";
import Chat from "./Chat";
import type { ChatAsk } from "./chats";
import { agentWindow, type DockAt, windowActs } from "./popout";

export function focusOf(active: Pick<DeskRow, "id"> | null, layout: LayoutNode | null | undefined, shown: boolean): { deskId: string | null; chart: string | null } {
  const followed = shown && layout ? focusedChartOf(layout) : null;
  return { deskId: active?.id ?? null, chart: active && followed !== null ? `desk/${active.id}/chart/${followed}` : null };
}

export default function AgentPage() {
  const active = useNode<DeskRow[]>("desks").data?.find((desk) => desk.active) ?? null;
  const layout = useNode<LayoutNode>(active ? `desk/${active.id}/layout` : null).data;
  const acts = windowActs(agentWindow(), (at) => keep("taji.agent", at));
  const [dock, setDock] = useState<DockAt | null>(null);
  const [chatAsk, setChatAsk] = useState<ChatAsk | null>(null);
  useEffect(() => agentWindow()?.canDock(setDock), []);
  useEffect(() => agentWindow()?.asked(setChatAsk), []);
  // ⌘W closes the conversation's own window, as it closes a pane in the main one (the menu's Close Window is ⇧⌘W).
  useEffect(() => {
    const close = (event: KeyboardEvent) => {
      if (windowKey(event) !== "closePane") return;
      event.preventDefault();
      if (!event.repeat) void acts.onClose();
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [acts]);
  const { deskId, chart } = focusOf(active, layout, dock === "desk");
  return (
    <div className="cp-window">
      <Chat deskId={deskId} chart={chart} popped agentPage chatAsk={chatAsk} onAsked={() => setChatAsk(null)}>
        <Agent at="window" canDock={dock !== null} onAt={acts.onAt} onClose={() => void acts.onClose()} />
      </Chat>
      <Tip />
    </div>
  );
}
