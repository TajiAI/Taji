/**
 * The walk's non-blank test: a drawn chart has many colours, a cleared canvas
 * one or two. Pure so it can be pinned without a browser; the pixels come from
 * a screenshot of the canvas, sampled on a grid in the page.
 */
export function distinctColours(rgba: ArrayLike<number>, cap = 4096): number {
  const seen = new Set<number>();
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    seen.add(((rgba[i]! << 24) | (rgba[i + 1]! << 16) | (rgba[i + 2]! << 8) | rgba[i + 3]!) >>> 0);
    if (seen.size >= cap) return cap;
  }
  return seen.size;
}

/**
 * On this grid, a chart with no marks counts 8–10 colours,
 * a drawn one 22–31. Halfway between is the line.
 */
export const NOT_BLANK = 16;
