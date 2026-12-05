// The navigation bar over the plot's foot: zoom, scroll and reset, shown while the pointer is near it.
import { ChevronLeft, ChevronRight, Minus, Plus, RotateCcw, type LucideIcon } from "lucide-react";
import type { Ref } from "react";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

/** The reach (`BarVisibleDistance`): 100px either side of the bar and below it, 73 above. */
export const navShown = (bar: { left: number; right: number; top: number; bottom: number }, x: number, y: number) =>
  x >= bar.left - 100 && x <= bar.right + 100 && y >= bar.top - 73 && y <= bar.bottom + 100;

export default function NavBar({
  ref,
  active,
  onZoom,
  onScroll,
  onReset,
}: {
  ref: Ref<HTMLDivElement>;
  /** The pane is the focused one: its keys act on it, so its buttons name them. */
  active: boolean;
  onZoom: (dir: 1 | -1) => void;
  onScroll: (dir: 1 | -1) => void;
  onReset: () => void;
}) {
  useKeymap();
  const button = (label: string, Icon: LucideIcon, act: () => void, hint?: ReturnType<typeof tipKeys>) => (
    <button type="button" aria-label={label} data-tip={label} data-tip-side="top" {...hint} onClick={act}>
      <Icon size={18} strokeWidth={1.5} />
    </button>
  );
  return (
    <div className="pane-nav" data-eid="pane.nav" data-on="false" ref={ref}>
      <div className="grp">
        {button("Zoom out", Minus, () => onZoom(-1), tipKeys("zoomOut", { here: active }))}
        {button("Zoom in", Plus, () => onZoom(1), tipKeys("zoomIn", { here: active }))}
      </div>
      <div className="grp">
        {button("Scroll to the left", ChevronLeft, () => onScroll(-1), tipKeys("panLeftFar", { here: active }))}
        {button("Scroll to the right", ChevronRight, () => onScroll(1), tipKeys("panRightFar", { here: active }))}
      </div>
      {/* Hidden while the view is the default (the pane's `paintCamera` writes `data-on`) */}
      <div className="grp" data-eid="pane.nav.reset" data-on="false">
        {button("Reset chart view", RotateCcw, onReset, tipKeys("resetView", { here: active }))}
      </div>
    </div>
  );
}
