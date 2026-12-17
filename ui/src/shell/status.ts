// What the right bar's Connections icon says on its dot and in its tooltip: the venue, the kernel's feed (not the page's
// link to the kernel) and this page's own connection to the kernel.
import { sentence } from "@taji/kit/book/rows";
import type { AccountRow, Dot } from "@taji/plugin";

export type Feed = "none" | "live" | "dialing" | "lapsed";

const WORD: Record<AccountRow["state"], string> = { bound: "linked", connecting: "connecting", locked: "vault locked", failed: "failed", unbound: "not linked" };
const FEED: Record<Feed, string> = { none: "No live feed", live: "Live feed", dialing: "Feed connecting", lapsed: "Feed reconnecting" };

export type Said = { dot: Dot; word: string; lines: string[] };

/** The dot: reconnecting while the page, the feed or the venue is (re)dialing, live with the feed live on a bound venue,
 *  else closed. The lines: one each for the venue, the feed and this window's link to Taji. */
export function status(at: { venue: string; state: AccountRow["state"]; feed: Feed; open: boolean }): Said {
  const dot: Dot =
    !at.open || at.feed === "dialing" || at.feed === "lapsed" || at.state === "connecting"
      ? "reconnecting"
      : at.feed === "live" && at.state === "bound"
        ? "live"
        : "closed";
  const word = at.open ? "connected" : "reconnecting";
  const venue = at.venue !== "sim" ? `${sentence(at.venue)} · ${WORD[at.state]}` : at.state === "bound" ? "Paper account" : `Paper account · ${WORD[at.state]}`;
  return { dot, word, lines: [venue, FEED[at.feed], `Taji ${word}`] };
}
