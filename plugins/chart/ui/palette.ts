// The marks' colours, read off the same tokens the DOM draws from, so the
// canvas and the chrome can never disagree.
import { useSyncExternalStore } from "react";
import { look, onLook } from "@taji/plugin";
import { HUE_TOKENS, type Hue } from "./drawings";

export type Palette = {
  ink: string;
  ground: string;
  accent: string;
  up: string;
  down: string;
  series: string[];
  hline: string;
  /** The last close's line across the plot. */
  priceLine: string;
  /** A fib level's colour by its ratio, written as the number prints. */
  fib: Record<string, string>;
  stroke: number;
  volumeAlpha: number;
  /** A drawing's colours by role (`drawings.ts`). */
  hues: Record<Hue, string>;
};

function readPalette(host: HTMLElement): Palette {
  const style = getComputedStyle(host);
  const token = (name: string) => style.getPropertyValue(name).trim();
  return {
    ink: token("--ink"),
    ground: token("--ground"),
    accent: token("--accent"),
    up: token("--up"),
    down: token("--down"),
    series: [1, 2, 3, 4, 5, 6].map((n) => token(`--series-${n}`)),
    hline: token("--hline"),
    priceLine: token("--price-line"),
    fib: {
      "0": token("--fib-grey"),
      "0.236": token("--down"),
      "0.382": token("--fib-orange"),
      "0.5": token("--fib-green"),
      "0.618": token("--up"),
      "0.786": token("--up"),
      "1": token("--fib-grey"),
      "1.618": token("--up"),
      "2.618": token("--down"),
      "3.618": token("--fib-purple"),
      "4.236": token("--fib-pink"),
    },
    stroke: Number.parseFloat(token("--stroke")),
    volumeAlpha: percent(token("--volume-alpha"), 0.35),
    hues: Object.fromEntries(Object.entries(HUE_TOKENS).map(([hue, name]) => [hue, token(name)])) as Record<Hue, string>,
  };
}

/** The stamped accent, which changes only on a switch. */
export const useLook = (): string => useSyncExternalStore(onLook, look, look);

let held: { shade: string; palette: Palette } | null = null;

/** The document's palette under `shade`, the stamped look: read once per look, the same object until it changes. */
export function paletteAt(shade: string): Palette {
  if (held?.shade !== shade) held = { shade, palette: readPalette(document.documentElement) };
  return held.palette;
}

/** The document's palette, re-read when the look changes and the same object until then. */
export const usePalette = (): Palette => paletteAt(useLook());

function percent(value: string, fallback: number): number {
  const read = Number.parseFloat(value);
  if (!Number.isFinite(read)) return fallback;
  return value.includes("%") ? read / 100 : read;
}
