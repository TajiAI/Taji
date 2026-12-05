// A CSS colour as channels, resolved on a canvas; no three, so the page's first load can hold it (`colorOf.ts` makes a renderer's colour of it).

/** A CSS colour as channels 0–1 in `space`, which a P3 colour outside sRGB keeps: what `colorOf` makes a three colour of. */
export type Resolved = { r: number; g: number; b: number; space: "srgb" | "display-p3" };

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;

type Space = Resolved["space"];

/** A 1×1 canvas per document and space to paint a colour on; null without a DOM (tests). */
function probe(space: Space): CanvasRenderingContext2D | null {
  if (typeof document === "undefined") return null;
  const mine = probes.get(document) ?? probes.set(document, {}).get(document)!;
  if (mine[space] !== undefined) return mine[space];
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  return (mine[space] = canvas.getContext("2d", { colorSpace: space, willReadFrequently: true }));
}
const probes = new WeakMap<Document, Partial<Record<Space, CanvasRenderingContext2D | null>>>();

/**
 * Any colour the cascade computes (`oklch()`, `color(display-p3 …)`, `color-mix()`, a keyword, `#rrggbbaa`) painted
 * opaque on a canvas in `space` and read back in the space the canvas keeps (sRGB where it keeps no other); a 3- or
 * 6-digit hex is parsed as sRGB, exactly as three parses it, so an sRGB screen draws the hex unchanged.
 * Alpha is dropped, as three's colour holds none: a mark's opacity is its own.
 */
export function resolveColor(css: string, space: Space, canvas?: CanvasRenderingContext2D | null): Resolved {
  const value = css.trim();
  if (HEX.test(value)) {
    const hex = value.slice(1);
    const full = hex.length === 3 ? [...hex].map((c) => c + c).join("") : hex;
    const [r, g, b] = [0, 2, 4].map((at) => Number.parseInt(full.slice(at, at + 2), 16) / 255);
    return { r: r!, g: g!, b: b!, space: "srgb" };
  }
  const ctx = canvas === undefined ? probe(space) : canvas;
  if (!ctx) throw new Error(`no canvas to resolve ${value}`);
  const known = painted.get(ctx)?.get(value);
  if (known) return known;
  const kept: Space = ctx.getContextAttributes().colorSpace === "display-p3" ? "display-p3" : "srgb";
  ctx.fillStyle = "#000";
  // Its channels at alpha 1: painted translucent, an 8-bit canvas would keep them premultiplied, `transparent`'s as black.
  ctx.fillStyle = `color(from ${value} ${kept} r g b / 1)`;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1, { colorSpace: kept }).data;
  const read: Resolved = { r: r! / 255, g: g! / 255, b: b! / 255, space: kept };
  painted.set(ctx, (painted.get(ctx) ?? new Map()).set(value, read));
  return read;
}

/** Each canvas's reads, kept: a pan rebuilds the drawings, and a paint and read per colour each time would cost the frame. */
const painted = new WeakMap<CanvasRenderingContext2D, Map<string, Resolved>>();
