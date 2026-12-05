// A drawing's preview in the price's pane while it is drawn or reshaped.
import { memo } from "react";
import { fibShape, shapeOf, type Edge, type Shape } from "./drawings";
import { useSignal, type Signal } from "./frames";
import type { DrawnObject } from "./objects";
import type { Region as Band } from "./panes";

/** The preview draws geometry in the stroke's colour alone. */
const PLAIN = { level: () => undefined, up: "currentColor", down: "currentColor", tone: () => undefined };

/** The plot a ghost is drawn over, read at each of its renders: `w` px wide, the price's pane `band`, the window `edge`. */
export type GhostView = { x: (i: number) => number; y: (price: number) => number; w: number; band: Band; edge: () => Edge };

/**
 * A drawing as it is drawn, moved or reshaped, before the kernel holds it, over the plot `view` holds. `shape` is a getter
 * where a gesture moves it: then the ghost alone re-renders on each of `stroke`'s fires, and on each of `camera`'s frames
 * (a pan, or a tick that fits the price again mid-drag), never the pane.
 */
function Ghost({ shape, view, camera, stroke }: { shape: DrawnObject | (() => DrawnObject | null); view: { current: GhostView }; camera: Signal; stroke: Signal }) {
  useSignal(camera, true);
  useSignal(stroke, typeof shape === "function");
  const one = typeof shape === "function" ? shape() : shape;
  if (!one) return null;
  const { x, y, w, band, edge } = view.current;
  return <Drawn shape={one} x={x} y={y} w={w} band={band} edge={edge()} />;
}

export default memo(Ghost);

/** `shape` in the stroke's colour over a `w` px wide plot; the price's pane is `band`, the plot's window `edge`. */
function Drawn({ shape, x, y, w, band, edge }: { shape: DrawnObject; x: (i: number) => number; y: (price: number) => number; w: number; band: Band; edge: Edge }) {
  if (shape.kind === "horizontal") return <line className="ghost" x1={0} y1={y(shape.price)} x2={w} y2={y(shape.price)} />;
  if (shape.kind === "vertical") return <line className="ghost" x1={x(shape.i)} y1={band.top} x2={x(shape.i)} y2={band.top + band.h} />;
  if (shape.kind === "text") return null;
  if (shape.kind === "position") {
    const [x0, x1, e] = [x(shape.entry.i), x(shape.end), y(shape.entry.price)];
    return (
      <>
        {[shape.stop, shape.target].map((price) => (
          <rect className="ghost" key={price} x={x0} y={Math.min(e, y(price))} width={x1 - x0} height={Math.abs(y(price) - e)} />
        ))}
      </>
    );
  }
  if (shape.kind === "fib") return <Lines shape={fibShape(shape, edge, () => undefined)} x={x} y={y} />;
  if (shape.kind === "drawing") return <Lines shape={shapeOf(shape, edge, PLAIN)} x={x} y={y} />;
  const { a, b } = shape;
  if (shape.kind === "trendline") return <line className="ghost" x1={x(a.i)} y1={y(a.price)} x2={x(b.i)} y2={y(b.price)} />;
  const [x0, x1] = [x(a.i), x(b.i)].sort((m, n) => m - n);
  const [y0, y1] = [y(a.price), y(b.price)].sort((m, n) => m - n);
  return <rect className="ghost" x={x0} y={y0} width={x1! - x0!} height={y1! - y0!} />;
}

function Lines({ shape, x, y }: { shape: Shape; x: (i: number) => number; y: (price: number) => number }) {
  return (
    <>
      {shape.fills.map((fill, k) => (
        <polygon className="ghost-fill" key={`f${k}`} points={fill.pts.map((p) => `${x(p.i)},${y(p.price)}`).join(" ")} />
      ))}
      {shape.segs.map((seg, k) => (
        <line
          className="ghost"
          key={k}
          strokeDasharray={seg.dashed ? "6 4" : undefined}
          strokeWidth={seg.width}
          strokeOpacity={seg.alpha}
          x1={x(seg.a.i)}
          y1={y(seg.a.price)}
          x2={x(seg.b.i)}
          y2={y(seg.b.price)}
        />
      ))}
    </>
  );
}
