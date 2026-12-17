// A desk's conversations: `GET /read/agent/chats/<desk>` (the kernel's book: pinned first in the user's order, then newest first) joined by `session` to the
// hand of `GET /read/agent`. The left bar's rows and the Agent's history list read it through this one hook. Under them the
// left bar lists what the user's own agent app did on the desk over MCP (`clientsOf`).
import { useMemo } from "react";
import { setting, useNode } from "@taji/plugin";
import type { Hand } from "../link/flows";

/** A chat of the desk's history: the agent's own list, `at` its last update, `pinned` by the user. */
export type Chat = { session: string; agent: string; title: string | null; at: string | null; pinned: boolean };
/** A chat whose prompts or replies hold the left bar's search (`GET /read/agent/search?q=`): the kernel's snippet round the first match. */
export type ChatMatch = { desk: string; session: string; agent: string; title: string | null; snippet: string };
/** A chat with the standing of its turn; `null` while no running agent holds it. */
export type ChatRow = Chat & { hand: Hand | null };

/** What the left bar asks of the Agent on `desk`: open a chat of the desk, or start a new one with `agent`. */
export type ChatAsk = { desk: string; agent: string } & ({ session: string } | { fresh: true });

/** The agent this window last started a chat with. */
export const AGENT_KEY = "taji.agent.adapter";

/** The agent a start lands on when none is picked: the kernel's last Desk agent, else this window's last pick, if installed. */
export const chosenAgent = (agents: { id: string; installed: boolean; last: boolean }[] | null): string | null => {
  const id = agents?.find((one) => one.last)?.id ?? setting<string | null>(AGENT_KEY, null);
  return agents?.some((one) => one.id === id && one.installed) ? id : null;
};

/** A new conversation on `desk` with the chosen agent; with none chosen, the ask that picks one. */
export const freshAsk = (desk: string, agents: Parameters<typeof chosenAgent>[0]): ChatAsk | null => {
  const agent = chosenAgent(agents);
  return agent ? { desk, agent, fresh: true } : null;
};

export const chatsOf = (desk: string) => `agent/chats/${desk}`;

/** An act on the desk over MCP, `at_utc` seconds; `undo` the act's own undo frame while it is still the desk's newest. */
export type ClientAct = { seq: number; at_utc: number; title: string; node: string | null; undo: { desk: string; seq: number } | null };
/** One MCP session of the user's own agent app on a desk (`GET /read/agent/clients/<desk>`): its self-reported name, `mark` an agent id or null, its acts newest first. */
export type ClientSession = { session: string; name: string; version: string | null; title: string | null; mark: string | null; first_at_utc: number; last_at_utc: number; acts: ClientAct[] };

export const clientsOf = (desk: string) => `agent/clients/${desk}`;

export const joined = (chats: Chat[], hands: Hand[]): ChatRow[] => chats.map((chat) => ({ ...chat, hand: hands.find((hand) => hand.session === chat.session) ?? null }));

export function useChats(desk: string | null): ChatRow[] {
  const chats = useNode<Chat[]>(desk === null ? null : chatsOf(desk)).data;
  const hands = useNode<{ hands?: Hand[] }>("agent").data?.hands;
  return useMemo(() => joined(chats ?? [], hands ?? []), [chats, hands]);
}
