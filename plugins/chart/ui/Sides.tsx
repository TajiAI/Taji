// Sell | Buy under the phone's legend: each opens the ticket on its side, its price the bid or the ask. While the link is
// down the words stand alone in `--ink-2`, and a tap opens nothing: it is answered by the line under them.
import { useEffect, useId, useState } from "react";
import { LINK, useLink } from "@taji/kit/state/link";

export type Side = "Sell" | "Buy";

export default function Sides({ bid, ask, price, onSide }: { bid: number | null; ask: number | null; price: (px: number) => string; onSide: (side: Side) => void }) {
  const { state } = useLink();
  const off = state !== "on";
  const [tapped, setTapped] = useState(false);
  const line = useId();
  useEffect(() => void (!off && setTapped(false)), [off]);
  return (
    <>
      <div className="ch-sides" data-eid="ph.chart.sides" data-off={off || undefined}>
        {(["Sell", "Buy"] as const).map((side) => {
          const px = side === "Buy" ? ask : bid;
          return (
            <button key={side} type="button" className={side.toLowerCase()} data-eid={`ph.chart.${side.toLowerCase()}`} aria-describedby={off && tapped ? line : undefined} onClick={() => (off ? setTapped(true) : onSide(side))}>
              {off || px === null ? side : `${side} ${price(px)}`}
            </button>
          );
        })}
      </div>
      {off && tapped && (
        <p className="ch-refused" role="status" data-eid="ph.chart.refusal" id={line}>
          {LINK[state]}. Orders are refused, not queued.
        </p>
      )}
    </>
  );
}
