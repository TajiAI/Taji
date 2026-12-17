// Whether a study tested a signal: the kernel's short form, else its sentence, as muted caption text cut to its line; the sentence whole in the tip.
// No fill and no colour: a verdict is not good news.
import type { components } from "@taji/wire";
import "./badge.css";

export type Verdict = components["schemas"]["Badge"];

export default function Badge({ badge }: { badge?: Verdict | null }) {
  if (!badge) return null;
  return (
    <span className="badge" data-tip={badge.text}>
      {badge.short ?? badge.text}
    </span>
  );
}

/** What an agent read, one line each: the kernel's lead and the custom's badge, or its `said` where it has no badge (a written plugin); it points nowhere. */
export function Origins({ origin, className, eid }: { origin: components["schemas"]["Sourced"][]; className: string; eid: string }) {
  return origin.map((one, i) => (
    <p key={i} className={className} data-eid={eid}>
      {one.badge ? (
        <>
          {one.lead}
          <Badge badge={one.badge} />
        </>
      ) : (
        one.said
      )}
    </p>
  ));
}
