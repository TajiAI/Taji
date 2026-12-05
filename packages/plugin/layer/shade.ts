// What a shader layer's draw is fed: the module's per-instance row fields and its style uniforms (docs/plugins/layer.md).
import type { Columns, Input, Shapes } from "./index";

/** The kernel's `GET /plugin/<id>/shader/<word>` answer: the window compiles `wrapper` and `module` as they come. */
export type ShaderModule = { wrapper: string; module: string; row: string[]; style: string[] };

/** Per rect: each row field as `r_<field>` (a list column at the rect's cell, 0 where it has none), and t: |value| over the largest |value| among the rects (0 with no `value` field, or when every value is 0). */
export function shadeInputs(rects: NonNullable<Shapes["rects"]>, rows: Columns<unknown>, m: ShaderModule): { attributes: Record<string, Float32Array>; t: Float32Array } {
  const n = rects.row.length;
  const served = rows as unknown as Record<string, Float64Array | Float64Array[]>;
  const attributes: Record<string, Float32Array> = {};
  for (const field of m.row) {
    const column = served[field]!;
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      const at = column[rects.row[i]!]!;
      out[i] = typeof at === "number" ? at : at[rects.cell?.[i] ?? 0]!;
    }
    attributes[`r_${field}`] = out;
  }
  const t = new Float32Array(n);
  const value = attributes.r_value;
  if (value) {
    let peak = 0;
    for (const v of value) if (Math.abs(v) > peak) peak = Math.abs(v);
    if (peak > 0) for (let i = 0; i < n; i++) t[i] = Math.abs(value[i]!) / peak;
  }
  return { attributes, t };
}

/** `s_<field>` for each style word of the module: opacity defaults to 1, a bool is 0 or 1, a word the style lacks is 0. */
export function styleInputs(style: Input<never>["style"], m: ShaderModule): Record<string, number> {
  const out: Record<string, number> = {};
  for (const field of m.style) {
    const v = style[field];
    out[`s_${field}`] = typeof v === "number" ? v : typeof v === "boolean" ? Number(v) : field === "opacity" ? 1 : 0;
  }
  return out;
}
