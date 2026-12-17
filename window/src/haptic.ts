// The trackpad's haptic tap (`native/haptic.mm`, built to `dist/haptic.node` by `native/build.sh`), asked by the page's
// `taji.haptic(kind)` and felt only under a finger. macOS alone; elsewhere the bridge omits it.
import { createRequire } from "node:module";
import { join } from "node:path";

/** `NSHapticFeedbackPattern`: the kinds the page may ask. */
const PATTERNS: Record<string, number> = { generic: 0, alignment: 1, level: 2 };

type Perform = (pattern: number) => void;

let native: Perform | null | undefined;
const addon: Perform = (pattern) => {
  native ??= (() => {
    try {
      return createRequire(import.meta.url)(join(import.meta.dirname, "haptic.node")).haptic as Perform;
    } catch {
      return null;
    }
  })();
  native?.(pattern);
};

/** Taps the trackpad for the page's `kind` when the ask is `ours` and the kind is known; anything else is dropped. */
export function haptic(ours: boolean, kind: unknown, perform: Perform = addon): boolean {
  const pattern = typeof kind === "string" && Object.hasOwn(PATTERNS, kind) ? PATTERNS[kind]! : null;
  if (!ours || pattern === null) return false;
  perform(pattern);
  return true;
}
