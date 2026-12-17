// A custom layer builder's framed document and policy, matching `engine/crates/taji/src/wire/plugin_ui.rs`.
import { framesLabel } from "@taji/plugin/state/wire";

/** `plugin_ui::key`: a single 64-lowercase-hex `key` query word, else empty. */
export function frameKey(search: string): string {
  const keys = search
    .split("#")[0]!
    .replace(/^\?/, "")
    .split("&")
    .filter((w) => w.startsWith("key="))
    .map((w) => w.slice(4));
  return keys.length === 1 && /^[0-9a-f]{64}$/.test(keys[0]!) ? `?key=${keys[0]!}` : "";
}

/** `plugin_ui::document` for a custom layer renderer `ui/<name>.js`. */
export const layerDocument = (id: string, name: string, search: string) =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/${id}/ui/${name}.js${frameKey(search)}"></script></body></html>`;

/**
 * The frame's own origin for `layerCsp`, matching `engine/crates/taji/src/wire/mod.rs`:
 * `<label>.localhost:<port>` when `host` names `id`'s frames host, else the page's `origin`.
 */
export function layerFrameOrigin(origin: string, id: string, host: string | undefined): string {
  const label = framesLabel(id);
  const name = (host ?? "").split(":")[0]!.toLowerCase();
  if (name !== `${label}.localhost`) return origin;
  const base = new URL(origin);
  return `${base.protocol}//${label}.localhost${base.port ? `:${base.port}` : ""}`;
}

/** `plugin_ui::csp` for a custom layer renderer `ui/<name>.js` and its document: `origin` is the page's (`frame-ancestors`), `own` the frame's (`script-src`). */
export const layerCsp = (origin: string, id: string, name: string, own = origin) =>
  `sandbox allow-scripts; default-src 'none'; script-src ${own}/plugin/${id}/ui/${name}.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`;
