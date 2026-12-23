import type { Locator } from "playwright-core";

/** `p`, or a throw naming `what` at `ms`: a dead renderer, a hung Electron or a kernel that never answers fails its step at the deadline instead of hanging the walk. */
export function within<T>(p: Promise<T>, ms: number, what: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => (timer = setTimeout(() => reject(new Error(`${what} did not answer within ${ms} ms`)), ms)));
  return Promise.race([p, late]).finally(() => clearTimeout(timer));
}

/** `fetch`, aborted at `ms` with an error naming `what`. */
export async function fetched(what: string, url: string, init: RequestInit = {}, ms = 15_000): Promise<Response> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), ms);
  try {
    return await fetch(url, { ...init, signal: abort.signal });
  } catch (e) {
    throw abort.signal.aborted ? new Error(`${what} did not answer within ${ms} ms`) : e;
  } finally {
    clearTimeout(timer);
  }
}

/** What `seen` answers with `target` hovered, `null` at `ms`. Hovered again, a pixel on, while it answers `null`: a redraw under a pointer at rest takes a tooltip down. */
export async function hovered<T>(target: Locator, seen: () => Promise<T | null>, ms: number): Promise<T | null> {
  for (const end = Date.now() + ms, at = { x: 8, y: 8 }; Date.now() < end; at.x = at.x === 8 ? 9 : 8) {
    // Forced: a tip that shows between two tries may cover its own trigger.
    await target.hover({ position: at, timeout: ms, force: true });
    const found = await seen();
    if (found !== null) return found;
  }
  return null;
}
