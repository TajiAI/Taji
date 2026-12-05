import { floor, type At } from "./floor";

/** Runs `check` as a framed pane at `at`: every verb the frame floor refuses is answered 403 `scope` before the test's
 *  own `fetch` hears it, as the host's channel answers it. */
export async function framed(at: At, check: () => Promise<void>): Promise<void> {
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = /^\/verb\/(.+)$/.exec(String(input))?.[1];
    const refused = path === undefined ? null : floor(path, init?.body ? JSON.parse(String(init.body)) : null, at);
    return refused ? Response.json(refused.body, { status: refused.status }) : real(input, init);
  }) as typeof fetch;
  try {
    await check();
  } finally {
    globalThis.fetch = real;
  }
}
