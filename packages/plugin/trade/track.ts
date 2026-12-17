// The ticket's limit follows the live quote's Bid, Mid or Ask until Send (the kernel re-prices; the window only picks
// the side). The last pick is one setting, `taji.ticket.track`, shared by every ticket and the phone.
import { is } from "@taji/kit/shell/keymap";
import { keep, setting } from "../state/settings";

export type Anchor = "bid" | "mid" | "ask";
export type TrackChip = { label: string; value: string; on: boolean };
export const TRACK_KEY = "taji.ticket.track";

type Choice = { anchor: Anchor; on: boolean };
const ANCHORS: readonly string[] = ["bid", "mid", "ask"];
const isAnchor = (value: unknown): value is Anchor => typeof value === "string" && ANCHORS.includes(value);

/** The last choice; Mid, on, until one is kept. */
export function trackChoice(): Choice {
  const kept = setting<unknown>(TRACK_KEY, null) as Partial<Choice> | null;
  return { anchor: isAnchor(kept?.anchor) ? kept.anchor : "mid", on: typeof kept?.on === "boolean" ? kept.on : true };
}

/** What a stage or edit that prices a limit the user named no price for adds to its body. */
export function trackTerms(): { track?: Anchor } {
  const { anchor, on } = trackChoice();
  return on ? { track: anchor } : {};
}

/** A pick in the control: the patch to post, the choice kept. `off` posts `track: null` and keeps the anchor. */
export function trackPick(value: string, edit: (patch: { track: Anchor | null }) => unknown): void {
  if (value === "off") {
    edit({ track: null });
    keep(TRACK_KEY, { anchor: trackChoice().anchor, on: false });
  } else if (isAnchor(value)) {
    edit({ track: value });
    keep(TRACK_KEY, { anchor: value, on: true });
  }
}

/** The `track` chord on a ticket whose control is offered: tracking → off, else on at the last anchor; false for any other key or no chips. */
export function trackKey(event: KeyboardEvent | React.KeyboardEvent, chips: TrackChip[], edit: (patch: { track: Anchor | null }) => unknown): boolean {
  if (chips.length === 0 || !is(event, "track")) return false;
  event.preventDefault();
  trackPick(chips.some((chip) => chip.on) ? "off" : trackChoice().anchor, edit);
  return true;
}
