// A request to an agent as the kernel's `agent/requests` holds it, and the press that takes it back or does it again: what
// its line in the chat (`Changed.tsx`) and its toast (`shell/Notices.tsx`) share.
import { useState } from "react";
import { invalidate, useNode, verb } from "@taji/plugin";
import { useSaid } from "@taji/kit/ui/Said";
import type { components } from "@taji/wire";
import { said } from "./transcript";

export type Request = components["schemas"]["AgentRequest"];
/** Request `id`'s row, live; undefined where the kernel holds none. */
export const useRequest = (id: string) => useNode<{ rows: Request[] }, Request | undefined>("agent/requests", (node) => node.rows.find((row) => row.id === id)).data;

/** What a request did, as its line and its toast say it. */
export const requestLine = ({ redo, changed, stays }: Request): string => {
  if (redo > 0) return `Took back ${redo}`;
  const n = changed.length + stays.length;
  return `Changed ${n} ${n === 1 ? "thing" : "things"}`;
};

/** The one press of a request's button: which act is on its way, the refusal in the kernel's words, and `press`, which answers the row as the act left it, null where it was refused. */
export function useTakeBack(request: string) {
  const [sent, setSent] = useState<"undo" | "redo" | null>(null);
  const [refusal, say] = useSaid();
  const press = async (redo: boolean): Promise<Request | null> => {
    if (sent) return null;
    say(null);
    setSent(redo ? "redo" : "undo");
    const { status, body } = await verb("agent/undo", { request, ...(redo && { redo }) });
    if (status === 200) await invalidate("agent/requests");
    else say(said(body, status));
    setSent(null);
    return status === 200 ? (body as Request) : null;
  };
  return { sent, refusal, say, press };
}
