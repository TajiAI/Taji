// The agent apps `GET /read/agent` lists: their order, their marks, and the one the person connected, which every page
// that names "your agent" before a chat names (the first run's steps, the desk's first prompts).
import type { components } from "@taji/wire";
import { useNode } from "@taji/plugin";
import { AGENT_LOGOS } from "../link/Ask";

export type Platform = components["schemas"]["Platform"];

/** The apps a person most likely has, after any already set up: the order a short list keeps. */
const LIKELY = ["claude-code", "codex", "cursor", "claude-desktop"];
const rank = (row: Platform) => (row.current ? -2 : row.registered ? -1 : LIKELY.includes(row.id) ? LIKELY.indexOf(row.id) : LIKELY.length);
/** `platforms` with the set-up apps first, then the likely ones, then the rest in the kernel's order. */
export const rankApps = (platforms: Platform[]) => platforms.toSorted((a, b) => rank(a) - rank(b));

/** An app's mark: its id's own, else its id's first `-`-separated word's (Claude Desktop gets Claude's, Grok Build Grok's); undefined where Taji has none. */
export const appLogo = (id: string): string | undefined => AGENT_LOGOS[id] ?? AGENT_LOGOS[id.split("-")[0]];

/** The first app connected to this Taji (`current`), in `rankApps`' order: null with none, undefined until read. */
export function useConnectedApp(): Platform | null | undefined {
  const read = useNode<{ platforms: Platform[] | null }>("agent");
  if (read.data === undefined) return read.error ? null : undefined;
  return rankApps(read.data.platforms ?? []).find((row) => row.current) ?? null;
}
