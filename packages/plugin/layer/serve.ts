// A custom builder's side of the layer frame (a packed `ui/<name>.js`): the port the host posts once is the frame's only
// line out. Its window never hears the host again, and an opaque frame's origin is "null", so the port is taken by
// `source` alone.
import type { Input, Shapes } from "./index";

type Ask = { id: number; input: Input<never> };

/** Every typed array's buffer once: a buffer listed twice is a `DataCloneError`. */
function buffers(shapes: Shapes): ArrayBuffer[] {
  const found = new Set<ArrayBuffer>();
  const walk = (v: unknown) => {
    if (ArrayBuffer.isView(v)) found.add(v.buffer as ArrayBuffer);
    else if (v && typeof v === "object") Object.values(v).forEach(walk);
  };
  walk(shapes);
  return [...found];
}

export function serveLayer(l: { build(i: Input<never>): Shapes }): void {
  const heard = (e: MessageEvent) => {
    if (e.source !== parent || e.data?.type !== "taji.layer" || !e.ports[0]) return;
    removeEventListener("message", heard);
    const port = e.ports[0];
    port.onmessage = ({ data: { id, input } }: MessageEvent<Ask>) => {
      try {
        const shapes = l.build(input);
        port.postMessage({ id, shapes }, buffers(shapes));
      } catch (error) {
        port.postMessage({ id, error: error instanceof Error ? error.message : String(error) });
      }
    };
  };
  addEventListener("message", heard);
}
