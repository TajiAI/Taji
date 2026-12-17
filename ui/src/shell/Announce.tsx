// The frame's live region: a feed or a venue going stale, down or back is said once, politely, off the states the
// Connections dot reads (`status.ts`). A source first seen is only remembered, never announced; reconnecting and
// reconnected are said only after a fault was, so a boot's dialing and binding stay quiet.
import { useEffect, useRef } from "react";
import { sentence } from "@taji/kit/book/rows";
import Said, { useSaid } from "@taji/kit/ui/Said";
import type { AccountRow } from "@taji/plugin";
import type { components } from "@taji/wire";

type Fed = components["schemas"]["Fed"];

const FEED = { lapsed: "is stale", dialing: "is reconnecting", live: "reconnected" } as const;
const VENUE = { failed: "is down", locked: "is locked", connecting: "is reconnecting", bound: "reconnected" } as const;
const FEED_ORDER = ["lapsed", "dialing", "live"] as const;
const VENUE_ORDER = ["failed", "locked", "connecting", "bound"] as const;
const FAULT = new Set<string>(["lapsed", "failed", "locked"]);

/** Each source's line by key: a feed's provider at its worst upstream, a venue (never the sim book) at its worst account. */
function lines(upstreams: Fed[], accounts: AccountRow[]): Map<string, { state: string; text: string }> {
  const out = new Map<string, { state: string; text: string }>();
  for (const provider of new Set(upstreams.map((up) => up.provider))) {
    const state = FEED_ORDER.find((s) => upstreams.some((up) => up.provider === provider && up.state === s))!;
    out.set(`data:${provider}`, { state, text: `${sentence(provider)} data ${FEED[state]}` });
  }
  for (const brokerage of new Set(accounts.filter((row) => row.brokerage !== "sim").map((row) => row.brokerage))) {
    const state = VENUE_ORDER.find((s) => accounts.some((row) => row.brokerage === brokerage && row.state === s));
    if (state) out.set(`venue:${brokerage}`, { state, text: `${sentence(brokerage)} account ${VENUE[state]}` });
  }
  return out;
}

export default function Announce({ upstreams, accounts }: { upstreams: Fed[]; accounts: AccountRow[] }) {
  const [said, say] = useSaid();
  const before = useRef(new Map<string, { state: string; text: string }>());
  const faulted = useRef(new Set<string>());
  useEffect(() => {
    const now = lines(upstreams, accounts);
    const changed = [...now].filter(([key, line]) => {
      const was = before.current.get(key);
      if (was === undefined || was.state === line.state) return false;
      if (FAULT.has(line.state)) {
        faulted.current.add(key);
        return true;
      }
      const back = faulted.current.has(key);
      if (line.state === "live" || line.state === "bound") faulted.current.delete(key);
      return back;
    });
    before.current = now;
    if (changed.length > 0) say(changed.map(([, line]) => line.text).join(". "));
  }, [upstreams, accounts, say]);
  return <Said className="said-unseen" data-eid="frame.said" said={said} />;
}
