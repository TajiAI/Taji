import { useMemo } from "react";
import { encode } from "uqr";

const QUIET = 4;

/** A QR as one path of unit squares over a white plate; `how` is the line above it, none where the step's head says it;
 *  `label` its name where the place can say what it opens. */
export default function QrStep({ qr, how, label = "QR code to scan with your phone" }: { qr: string; how?: string; label?: string }) {
  const { n, d } = useMemo(() => {
    const { size, data } = encode(qr, { ecc: "M", border: QUIET });
    let d = "";
    data.forEach((row, y) =>
      row.forEach((dark, x) => {
        if (dark) d += `M${x} ${y}h1v1h-1z`;
      }),
    );
    return { n: size, d };
  }, [qr]);
  return (
    <>
      {how !== undefined && (
        <p className="t-body ls-done" data-eid="link.sheet.how">
          {how}
        </p>
      )}
      <svg
        className="ls-qr"
        data-eid="link.sheet.qr"
        role="img"
        aria-label={label}
        viewBox={`0 0 ${n} ${n}`}
        shapeRendering="crispEdges"
      >
        <rect width={n} height={n} fill="#fff" />
        <path d={d} fill="#000" />
      </svg>
    </>
  );
}
