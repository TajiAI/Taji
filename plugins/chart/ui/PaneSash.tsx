// The separator between two of a chart's panes: the open panes either side trade height (`resize`), the one below
// naming and sizing it. Its bands have no element of their own, so it controls the plot.
import type { StackPane } from "@taji/kit/chart/view";
import Sash from "@taji/kit/ui/Sash";
import { resize, sashOf } from "./panes";

export default function PaneSash({
  stack,
  k,
  plotH,
  top,
  controls,
  names,
  onDrag,
  onSize,
}: {
  /** The stack as stored: a drag and a key both measure from it. */
  stack: readonly StackPane[];
  k: number;
  plotH: number;
  top: number;
  controls: string;
  /** Each pane's words, in stack order: "Price", "RSI". */
  names: string[];
  onDrag: (next: StackPane[] | null) => void;
  onSize: (next: StackPane[]) => void;
}) {
  const { below, size, min, max, defaultSize } = sashOf(stack, k, plotH);
  const to = (px: number) => resize(stack, k, size - px, plotH);
  return (
    <Sash
      className="pane-sep"
      eid="pane.separator"
      style={{ top }}
      size={size}
      min={min}
      max={max}
      defaultSize={defaultSize}
      onDrag={(px) => onDrag(px === null ? null : to(px))}
      onSize={(px) => onSize(to(px))}
      controls={controls}
      name={`${names[below]} pane height`}
      orientation="horizontal"
    />
  );
}
