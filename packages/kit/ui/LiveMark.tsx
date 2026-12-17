// The red mark on a plugin or a strategy that trades real money on its own; the caller names its `data-eid`.
import "./livemark.css";

export default function LiveMark({ eid }: { eid: string }) {
  return (
    <span className="live-mark" data-eid={eid}>
      LIVE
    </span>
  );
}
