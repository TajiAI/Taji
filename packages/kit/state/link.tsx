// The page's link to Taji in words, one source (`ui/mock/phone/skeleton.html`'s LINK, REF and RUNS; the desktop window's
// own words, which name Taji, not a device): the provider (`ui/src/remote/Linked.tsx`) derives it from the page's one
// socket; every commit reads it here.
import Said from "../ui/Said";
import { createContext, useContext, useId, type ReactNode } from "react";

/** `on` the socket open, `off` down, `nonet` down with the phone itself offline; `heard` the last frame's time in words while down or stale (null while fresh),
 *  `stale` that frame 15 s old though the socket is open; `window` the desktop window, where the kernel is on
 *  this machine, not the phone's device. */
export type Link = { state: "on" | "off" | "nonet"; heard: string | null; stale: boolean; window?: boolean };

export const LinkNow = createContext<Link>({ state: "on", heard: null, stale: false });
export const useLink = () => useContext(LinkNow);

export const LINK = { off: "Can't reach your device", nonet: "You're offline" } as const;
export const RUNS = "Orders at your broker keep working. Alerts and your agent need your device.";
/** The window's words: it is the kernel that is not answering, and what it runs is on this machine. */
const WINDOW = { off: "Taji isn't answering", runs: "Orders at your broker keep working.", stale: "Taji has not answered" } as const;

/** The link's words while down, with when it was last heard; null while up. */
function linkWords({ state, heard, window }: Link): string | null {
  if (state === "on") return null;
  if (window) return heard === null ? WINDOW.off : `${WINDOW.off} · last heard ${heard}`;
  if (heard === null) return LINK[state];
  return state === "off" ? `${LINK.off} · last heard ${heard}` : `${LINK.nonet} · figures as of ${heard}`;
}

/** The link's words, then what still runs while the device is off, then `tail`; null while up. */
export function downLine(link: Link, tail: string): string | null {
  const words = linkWords(link);
  return words && `${words}. ${link.state === "off" ? `${link.window ? WINDOW.runs : RUNS} ` : ""}${tail}`;
}

/** `downLine`, else the stale line (socket open, nothing heard for 15 s); null while up and fresh. */
export function reachLine(link: Link, tail: string): string | null {
  const stale = `${link.window ? WINDOW.stale : "Your device has not been heard from"}${link.heard ? ` since ${link.heard}` : ""}.`;
  return downLine(link, tail) ?? (link.stale ? `${stale} ${tail}` : null);
}

/** A commit refused while the link is down or its last frame is stale: its words, the line drawn over it (a status region
 *  in the tree while empty, so its words are announced), and `describe` for the commit it describes. */
export function useRefused(what: string): { refused: boolean; words: string | null; line: ReactNode; describe: { "aria-describedby"?: string } } {
  const id = useId();
  const link = useLink();
  const tail = `${what} are refused, not queued.`;
  const words = reachLine(link, tail);
  return {
    refused: words !== null,
    words,
    line: (
      <Said as="p" className="ph-refusal" data-eid="ph.refusal" id={id}>
        {words}
      </Said>
    ),
    describe: words ? { "aria-describedby": id } : {},
  };
}
