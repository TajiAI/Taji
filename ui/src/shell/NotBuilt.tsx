import "./enter.css";

const ROWS = (n: number, cells: number) =>
  Array.from({ length: n }, (_, i) => (
    <div key={i} className="skel-row">
      {Array.from({ length: cells }, (_, j) => (
        <i key={j} />
      ))}
    </div>
  ));

/** Candle heights, percent of the plot, a rising day. */
const BARS = [30, 38, 26, 44, 52, 40, 58, 50, 64, 56, 70, 62, 74, 68, 80, 72];

/** The skeleton a pane of `kind` wears; a table's for any kind without its own. */
function Skeleton({ kind }: { kind: string }) {
  if (kind === "chart")
    return (
      <div className="skel-chart">
        {BARS.map((h, i) => (
          <i key={i} style={{ height: `${h}%` }} />
        ))}
      </div>
    );
  if (kind === "ladder") return <div className="skel-ladder">{ROWS(18, 3)}</div>;
  if (kind === "ticket")
    return (
      <div className="skel-ticket">
        <i className="skel-title" />
        <div className="skel-sides">
          <i />
          <i />
        </div>
        {ROWS(3, 2)}
        <i className="skel-fill" />
      </div>
    );
  return <div className="skel-table">{ROWS(8, 4)}</div>;
}

/** The body of a pane the kernel calls not built, or of a kind no plugin registers: its kind's skeleton under one quiet
 *  centred line, the kernel's sentence (it opens "Not built:"), else "Not built". */
export default function NotBuilt({ kind = "", sentence }: { kind?: string; sentence?: string | null }) {
  return (
    <div className="skel">
      <div className="skel-art" aria-hidden data-eid="pane.skeleton" data-kind={kind}>
        <Skeleton kind={kind} />
      </div>
      <p data-eid="pane.missing">{sentence ?? "Not built"}</p>
    </div>
  );
}
