// The page a load with no token shows. The window's own page is always on a loopback host (`window/src/main.ts`,
// `wire/app.rs`), so a reload there asks for the agent; on any other host it is the phone's, which keeps no mark of a
// pairing: the QR's fragment or the typed code's path opens Pair, anything else Unlock.
import { onPhone } from "@taji/plugin/host";

export type Unbooted = { page: "window" } | { page: "unlock" } | { page: "pair"; code: string | null };

/** Read before `boot()` drops the hash. `code: null` is the typed code's page. */
export function unbooted(at: Pick<Location, "hostname" | "pathname" | "hash">): Unbooted {
  if (!onPhone(at)) return { page: "window" };
  const code = new URLSearchParams(at.hash.slice(1)).get("pair");
  if (code !== null) return { page: "pair", code };
  return at.pathname === "/app/pair" ? { page: "pair", code: null } : { page: "unlock" };
}

export const WORKER = "/app/sw.js";

/** The `sw` Trusted Types policy's script URL rule (the page's CSP names that policy alone): `WORKER`, nothing else. */
export function workerScript(url: string): string {
  if (url !== WORKER) throw new TypeError(`not the service worker: ${url}`);
  return url;
}

/** Opened as a Home Screen app; iOS may report its display mode as `fullscreen` (WebKit 264218), never `standalone`. */
export function installed(): boolean {
  return matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;
}
