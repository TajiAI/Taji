// The Agent's own window in Taji's app (`window/src/preload.ts` `agent`); a browser tab has none.
import type { ChatAsk } from "./chats";

export type DockAt = "desk" | "board";

/** Where the main window keeps the conversation (`taji.agent`): hidden, floating, or in its own window. */
export type AgentAt = "" | "float" | "window";

export type AgentWindow = {
  open(): Promise<void>;
  close(dock: boolean): Promise<void>;
  on(back: (docked: boolean) => void): () => void;
  out(back: () => void): () => void;
  /** The main page says where it can take the Agent (`"desk"`, `"board"`, or `null`). */
  docks(at: DockAt | null): Promise<void>;
  /** Calls `heard` with where the main page can take the Agent, now and on each change; the returned function stops it. */
  canDock(heard: (at: DockAt | null) => void): () => void;
  /** Opens or fronts the Agent's own window and hands it `ask` to start. */
  ask(ask: ChatAsk): Promise<void>;
  /** Calls `heard` with any pending ask now and on each later ask; the returned function stops it. */
  asked(heard: (ask: ChatAsk) => void): () => void;
};

export const agentWindow = (): AgentWindow | undefined => (globalThis as { taji?: { agent?: AgentWindow } }).taji?.agent;

/** Calls `popOut` when the link sheet asks the Agent into its own window; a browser tab has no bridge and no ask. */
export const onAskedOut = (bridge: AgentWindow | undefined, popOut: () => void): (() => void) => bridge?.out(popOut) ?? (() => {});

/** The kept Agent, `""` hidden: `window` only where there is a window to open; else it floats. */
export function columnOf(kept: unknown, windowed: boolean): AgentAt {
  if (kept === "window") return windowed ? "window" : "float";
  return kept === "float" ? "float" : "";
}

/** The Agent window's acts: any mode asked docks it back into the main window; Close hides the conversation and closes it. */
export function windowActs(bridge: AgentWindow | undefined, keepAt: (at: "") => void) {
  return {
    onAt: () => void bridge?.close(true),
    onClose: async () => {
      keepAt("");
      await bridge?.close(false);
    },
  };
}
