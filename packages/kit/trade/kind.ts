// The wire's `OrderKind` for a plain order the window places: one `Order` on
// one instrument, no exits.
import type { KernelInstrument } from "../chart/instrument";

export function orderKind(o: { instrument: KernelInstrument; side: "Buy" | "Sell"; qty: string; entry: unknown; tif: string }) {
  return { Order: { instrument: o.instrument, side: o.side, qty: o.qty, entry: o.entry, tif: o.tif } };
}
