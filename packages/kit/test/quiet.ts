import { afterEach, beforeEach } from "bun:test";

// A test's console.error fails it unless a pattern allows it. These two come from happy-dom itself: it never loads an
// iframe page (a frame's `src` is only an attribute under test), and has no layout, so motion measures NaN.
const allowed: RegExp[] = [/Iframe page loading is disabled/, /`NaN` is an invalid value for the `%s` css style property/];

/** Allows a console.error a test provokes on purpose, for the rest of its file. */
export function allowConsoleError(pattern: RegExp): void {
  allowed.push(pattern);
}

const real = console.error;
let unexpected: string[] = [];

beforeEach(() => {
  unexpected = [];
  console.error = (...args: unknown[]) => {
    const line = args.map(String).join(" ");
    if (!allowed.some((pattern) => pattern.test(line))) unexpected.push(line);
  };
});

afterEach(() => {
  console.error = real;
  if (unexpected.length) throw new Error(`unexpected console.error: ${unexpected.join(" | ")}`);
});
