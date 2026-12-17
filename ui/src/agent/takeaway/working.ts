// The agent's working cards on screen. While one is, it says each act, so the act notices wait (`Notices`), those up leave,
// and all toast once the last goes.
let shown = 0;
const gone = new Set<() => void>();
const came = new Set<() => void>();

export const working = () => shown > 0;

/** One working card on screen until the returned call; the first to come calls each `onShown` listener, the last to go each `onGone`. */
export function show(): () => void {
  if (shown++ === 0) for (const fn of came) fn();
  let done = false;
  return () => {
    if (done) return;
    done = true;
    if (--shown === 0) for (const fn of gone) fn();
  };
}

/** `fn` called each time the last working card goes, until the returned call. */
export function onGone(fn: () => void): () => void {
  gone.add(fn);
  return () => void gone.delete(fn);
}

/** `fn` called each time a working card comes with none on screen, until the returned call. */
export function onShown(fn: () => void): () => void {
  came.add(fn);
  return () => void came.delete(fn);
}
