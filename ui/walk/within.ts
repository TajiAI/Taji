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
