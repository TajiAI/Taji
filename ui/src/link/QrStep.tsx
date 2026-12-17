import QRCode from "qrcode";
import { useMemo } from "react";

const QUIET = 4;

/** A QR as one path of unit squares over a white plate; `how` is the line above it, none where the step's head says it;
 *  `label` its name where the place can say what it opens. */
export default function QrStep({ qr, how, label = "QR code to scan with your phone" }: { qr: string; how?: string; label?: string }) {
  const { n, d } = useMemo(() => {
    const { size, data } = QRCode.create(qr, { errorCorrectionLevel: "M" }).modules;
    let d = "";
    for (let i = 0; i < data.length; i++) {
      if (data[i]) d += `M${(i % size) + QUIET} ${Math.floor(i / size) + QUIET}h1v1h-1z`;
    }
    return { n: size + 2 * QUIET, d };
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
