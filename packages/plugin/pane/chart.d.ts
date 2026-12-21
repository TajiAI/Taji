// What a written pane may import from "@taji/plugin/chart". Imports react's types alone; Shapes and Columns are inline.
import type { ReactElement } from "react";

export type PlotTokens = { up: number; down: number; ink: number; muted: number; surface1: number; surface2: number };
type Unit = "price" | "usd" | "shares" | "contracts" | "ratio" | "percent" | "count";
export type Units<R> = Partial<Record<keyof R & string, Unit | { unit: Unit; signed: true }>>;
type Columns<R> = { length: number } & { [K in keyof R]: R[K] extends readonly number[] ? Float64Array[] : NonNullable<R[K]> extends string ? string[] : Float64Array };
type Shapes = {
  rects?: { x0: Float64Array; x1: Float64Array; y0: Float64Array; y1: Float64Array; rgba: Uint32Array; row: Uint32Array; cell?: Uint32Array };
  labels?: { x: Float64Array; y: Float64Array; row: Uint32Array; column: string; x1?: Float64Array; y1?: Float64Array; align?: "start" | "end"; cell?: Uint32Array; suffix?: string; name?: string }[];
  note?: string;
  // Marks in pixels over the rects: `points`, `upper` and `lower` interleaved x, y (a non-finite pair is a gap), colours 0xRRGGBBAA (`stroke` an area's top edge), at most 10,000 points in all.
  lines?: { points: Float64Array; rgba: number; width?: number; dashed?: boolean; label?: string }[];
  areas?: { points: Float64Array; baseline: number; rgba: number; stroke?: number; label?: string }[];
  bands?: { upper: Float64Array; lower: Float64Array; rgba: number; label?: string }[];
  // Each point is picked, focused and named as a rect is; `r` is its radius, 4 px where absent.
  scatter?: { x: Float64Array; y: Float64Array; r?: Float64Array; rgba: Uint32Array; row: Uint32Array };
};
export function Chart<R>(p: { rows: Columns<R>; units?: Units<R>; shapes(size: { w: number; h: number }, tokens: PlotTokens): Shapes; tip?: readonly (keyof R & string)[]; label: string; onPick?(row: number): void }): ReactElement;
export function stepped(v: number, step: number, tokens: PlotTokens): number;
export function treemap<R>(rows: Columns<R>, opts: { size: keyof R & string; group?: keyof R & string; colour?: keyof R & string; step?: number; labels?: readonly (keyof R & string)[]; header?: number; gap?: number }, size: { w: number; h: number }, tokens: PlotTokens): Shapes;
