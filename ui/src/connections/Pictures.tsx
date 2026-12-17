// The showcase cards' pictures: fixed sample figures drawn from kit parts, each `aria-hidden` in a figure captioned
// Sample, nothing in one pressable. Your phone's is the truth instead: the phone's door as a QR while Remote Control is on.
import type { ReactNode } from "react";
import { Smartphone } from "lucide-react";
import { AccountMark, StageTag } from "@taji/kit/book/AccountFace";
import Mark from "@taji/kit/shell/Mark";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { candles } from "../first/Preview";
import QrStep from "../link/QrStep";
import type { RemoteNode } from "./Remote";
import "../first/preview.css";

function Sample({ eid, children }: { eid: string; children: ReactNode }) {
  return (
    <figure className="cx-pic" data-eid={eid}>
      <figcaption>
        <span className="fa-chip">Sample</span>
      </figcaption>
      <div className="cx-pic-body" aria-hidden="true">
        {children}
      </div>
    </figure>
  );
}

const POSITIONS = [
  { symbol: "AAPL", qty: "25", pnl: "+312.50", up: true },
  { symbol: "NVDA", qty: "10", pnl: "+148.20", up: true },
  { symbol: "SPY Dec 740C", qty: "2", pnl: "−86.00", up: false },
];

/** Brokerages': three paper positions on Alpaca, each its quantity and P&L. */
export function Positions() {
  return (
    <Sample eid="cx.brokerages.picture">
      <div className="cx-pos">
        {POSITIONS.map((one) => (
          <div key={one.symbol} className="cx-pos-row">
            <AccountMark brokerage="alpaca" />
            <StageTag live={false} />
            <span className="cx-pos-sym">{one.symbol}</span>
            <span className="cx-pos-qty num">{one.qty}</span>
            <span className={one.up ? "cx-pos-pnl num up" : "cx-pos-pnl num down"}>{one.pnl}</span>
          </div>
        ))}
      </div>
    </Sample>
  );
}

const BARS = candles(7);

function Strip({ title, chip }: { title: string; chip: ReactNode }) {
  return (
    <div className="cx-strip">
      <div className="cx-strip-head">
        <span>{title}</span>
        {chip}
      </div>
      <svg viewBox="0 0 400 200" preserveAspectRatio="none">
        <path className="up" d={BARS.up} />
        <path className="down" d={BARS.down} />
      </svg>
    </div>
  );
}

/** Market data's: the same bars from a delayed source and a real-time one. */
export function Feeds() {
  return (
    <Sample eid="cx.data.picture">
      <div className="cx-feeds">
        <Strip title="SPY · Yahoo Finance" chip={<DelayedChip eid="cx.data.picture.delayed" delay={{ provider: "yahoo", delay_s: 900 }} />} />
        <Strip
          title="SPY · Databento"
          chip={
            <span className="cx-rt">
              <span className="cx-rt-dot" />
              Real-time
            </span>
          }
        />
      </div>
    </Sample>
  );
}

/** Channels': an alert as it arrives on a phone. */
export function Alert() {
  return (
    <Sample eid="cx.channels.picture">
      <div className="cx-alert">
        <Mark size={20} />
        <span className="cx-alert-words">
          <span className="cx-alert-head">
            <b>Taji</b>
            <span>Alert · 9:42</span>
          </span>
          <span>SPY crossed 740.00</span>
        </span>
      </div>
    </Sample>
  );
}

/** Your phone's: with Remote Control on, the QR of the phone's door, which opens only behind its passkey; else a phone
 *  and where its QR will be. A QR that scans to nothing would say something works that does not. */
export function PhonePicture({ node }: { node: RemoteNode | undefined }) {
  const door = node?.state === "on" && node.host ? `https://${node.host}/app/` : null;
  return (
    <figure className="cx-pic cx-phone" data-eid="cx.phone.picture">
      {door ? (
        <>
          <QrStep qr={door} label={`QR code to open your desk on your phone at ${node!.host}`} />
          <figcaption>Scan with your phone's camera</figcaption>
        </>
      ) : (
        <>
          <Smartphone size={48} strokeWidth={1.5} aria-hidden />
          <figcaption>Scan here once Remote Control is on.</figcaption>
        </>
      )}
    </figure>
  );
}
