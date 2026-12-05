/** A chip's dot alone is an image named by its words; with its word shown, the word is its name. */
const dotOnly = (short: boolean | undefined, words: string) => (short ? ({ role: "img", "aria-label": words } as const) : {});

/** A quote the kernel marks `delayed`: the status chip, its word whole or, in a row too narrow for it, its dot alone. */
export default function DelayedChip({ eid, short }: { eid: string; short?: boolean }) {
  return (
    <span className="chip delayed" data-eid={eid} data-tip="Delayed quote" {...dotOnly(short, "Delayed quote")}>
      <span className="d" aria-hidden="true">●</span>
      {short ? null : "Delayed"}
    </span>
  );
}

/** A quote that is not live: its stream refused (`Not live`) or its upstream lapsed (`Disconnected`), the kernel's
 *  words as its title; the word whole or, `short`, its dot alone. */
export function OffChip({ eid, lapsed, why, short }: { eid: string; lapsed: boolean; why: string; short?: boolean }) {
  const word = lapsed ? "Disconnected" : "Not live";
  return (
    <span className={lapsed ? "chip stale" : "chip notconn"} data-eid={eid} data-tip={why} {...dotOnly(short, `${word}: ${why}`)}>
      <span className="d" aria-hidden="true">●</span>
      {short ? null : word}
    </span>
  );
}
