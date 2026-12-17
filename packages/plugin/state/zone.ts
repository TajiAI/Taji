// The zone every time label is shown in, which the kernel holds at
// `ui.display_tz` and the agent sets through `ui/display_tz`.
import { wallToUtc } from "@taji/kit/shell/zones";
import { act } from "./act";
import { useNode } from "./store";

/** The zone times are shown in until one is kept. */
export const DEFAULT_ZONE = "America/New_York";

/** The IANA zone times are shown in. */
export function useDisplayTz(): string {
  return useNode<{ display_tz?: string | null }>("ui").data?.display_tz || DEFAULT_ZONE;
}

/** The wall clock in `zone` at UTC millisecond `ms`. */
export const wallParts = (zone: string, ms: number) =>
  Object.fromEntries(
    new Intl.DateTimeFormat("en-US", { timeZone: zone, year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", hourCycle: "h23" })
      .formatToParts(ms)
      .filter((part) => part.type !== "literal")
      .map((part) => [part.type, Number(part.value)]),
  ) as Record<"year" | "month" | "day" | "hour" | "minute", number>;

/** The UTC second of a wall-clock time in `zone`. */
export const wallUtc = (zone: string, year: number, month: number, day: number, hour: number, minute: number): number =>
  wallToUtc(zone, year, month, day, hour, minute);

/** The `ui/display_tz` post. */
export const displayTzPost = (zone: string): { path: string; body: unknown } => ({ path: "ui/display_tz", body: { display_tz: zone } });

/** Sets the zone in the cache before the kernel hears it; a refusal restores it. */
export async function setDisplayTz(zone: string): Promise<void> {
  const post = displayTzPost(zone);
  await act(post.path, post.body, [
    {
      key: "ui",
      field: ["display_tz"],
      apply: (prior) => {
        const ui = prior as { display_tz?: string | null } | undefined;
        return !ui || ui.display_tz === zone ? prior : { ...ui, display_tz: zone };
      },
    },
  ]);
}
