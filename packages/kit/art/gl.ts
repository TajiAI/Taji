let forced = false;

/** The page's boot reads `?gl=1` and drops the query from the address; a gate page never boots, so its `gl` is still there. */
export function forceWebGL(on: boolean): void {
  forced = on;
}

/** Whether the page asked for WebGL drawing (`?gl=1`). */
export function wantsWebGL(): boolean {
  return forced || new URLSearchParams(location.search).get("gl") === "1";
}
