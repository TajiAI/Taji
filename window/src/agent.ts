// Where the Agent's own window opens (`main.ts` `openAgent`): its bounds kept in `taji.agent.window`, reused only
// on a display that still exists, and the main page's chat ask validated across the bridge.

export type Rect = { x: number; y: number; width: number; height: number };
export type ChatAsk = { desk: string; agent: string } & ({ session: string } | { fresh: true });

export const MIN_WIDTH = 360;
const SIZE = { width: 440, height: 760 };
const ID = /^[\w.:-]{1,128}$/;

/** The main page's ask for the Agent window: each id held to `ID`, any other member dropped. */
export function chatAskOf(value: unknown): ChatAsk | null {
  if (typeof value !== "object" || value === null) return null;
  const { desk, agent, session, fresh } = value as Record<string, unknown>;
  if (typeof desk !== "string" || !ID.test(desk) || typeof agent !== "string" || !ID.test(agent)) return null;
  if (typeof session === "string" && ID.test(session)) return { desk, agent, session };
  if (fresh === true) return { desk, agent, fresh: true };
  return null;
}

const isRect = (r: unknown): r is Rect =>
  typeof r === "object" && r !== null && (["x", "y", "width", "height"] as const).every((k) => Number.isFinite((r as Rect)[k]));

/** The kept bounds where they overlap the work area `on` matches them to, else the default size centred on `home`, the Agent's unless another window names its own. */
export function placed(kept: unknown, on: (r: Rect) => Rect, home: Rect, { least, size } = { least: MIN_WIDTH, size: SIZE }): Rect {
  if (isRect(kept) && kept.width >= least && kept.height > 0) {
    const area = on(kept);
    const across = Math.min(kept.x + kept.width, area.x + area.width) - Math.max(kept.x, area.x);
    const down = Math.min(kept.y + kept.height, area.y + area.height) - Math.max(kept.y, area.y);
    if (across > 0 && down > 0) return kept;
  }
  const width = Math.min(size.width, home.width);
  const height = Math.min(size.height, home.height);
  return { x: Math.round(home.x + (home.width - width) / 2), y: Math.round(home.y + (home.height - height) / 2), width, height };
}
