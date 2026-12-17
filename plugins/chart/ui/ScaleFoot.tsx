// A pane's axis foot, the price pane's and each indicator pane's:
// `A` fits the axis to what it draws, `L` is the log scale; percent is the price
// axis's right-click menu. The scale mode posts; Auto is this window's alone.
import type { Mode } from "@taji/kit/chart/view";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

export default function ScaleFoot({
  eid = "pane.scale",
  mode,
  onMode,
  auto,
  onAuto,
  foot,
  shown,
  ground,
  keyed,
}: {
  eid?: string;
  mode: Mode;
  onMode: (mode: Mode) => void;
  auto: boolean;
  onAuto: () => void;
  /** The pane's bottom, plot y; null while it is 0 tall. */
  foot: number | null;
  /** The pointer is on the pane's axis. */
  shown: boolean;
  /** The chart's ground under it (`groundAt`), else the default's. */
  ground: string | null;
  /** The main scale's foot: its L shows ⌥L, which acts on the main scale (an indicator pane's L is its own); `here` while
   *  this pane is the focused one. */
  keyed?: { here: boolean };
}) {
  useKeymap();
  if (foot === null) return null;
  return (
    <div className="axis-foot" data-eid={eid} data-shown={shown} style={{ top: foot - 30, ...(ground && { background: ground }) }}>
      <button type="button" data-eid={`${eid}.auto`} aria-pressed={auto} aria-label="Auto scale" data-tip="Auto (fits data to screen)" data-tip-side="top" onClick={onAuto}>
        A
      </button>
      <button
        type="button"
        data-eid={`${eid}.mode`}
        data-mode={mode}
        aria-pressed={mode === "log"}
        aria-label="Log scale"
        data-tip="Logarithmic"
        {...(keyed && tipKeys("logScale", keyed))}
        data-tip-side="top"
        onClick={() => onMode(mode === "log" ? "linear" : "log")}
      >
        L
      </button>
    </div>
  );
}
