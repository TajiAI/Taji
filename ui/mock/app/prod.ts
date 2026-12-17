// The mock app as a production build on a preview server, for perf runs; or another config's, built once
// bare and once in each of `modes` into the same directory (`mock/frame/`: the host page, then each frame entry).
// When `options.plugins` maps a plugin id to its packed builder directory (`bun run ui/pack.ts <dir> --out <dir>`),
// the preview server also answers `GET /plugin/<id>/layer/<name>` and `GET /plugin/<id>/ui/<name>.js` under the
// kernel's layer CSP (`engine/crates/taji/src/wire/plugin_ui.rs`), and a pane's `GET /plugin/<id>/frame` with its
// `ui/index.js` and `ui/index.css`.
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import type { ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build, preview, type Connect, type Plugin } from "vite";
import { frameDocument } from "./installed";
import { layerCsp, layerDocument, layerFrameOrigin } from "./layerDoc";

export type ServeOptions = {
  /** Packed layer builder directories by plugin id (`bun run ui/pack.ts <dir> --out <dir>`). */
  plugins?: Record<string, string>;
};

/** Resolves a packed builder `<name>.js` inside `dir` (either `<dir>/<name>.js` from `--out` or `<dir>/ui/<name>.js`). */
function resolveBuilder(dir: string, name: string): string | null {
  if (name === "index" || !/^[\w-]+$/.test(name)) return null;
  const flat = join(dir, `${name}.js`);
  if (existsSync(flat)) return flat;
  const nested = join(dir, "ui", `${name}.js`);
  return existsSync(nested) ? nested : null;
}

const notFound = (res: ServerResponse) => {
  res.statusCode = 404;
  res.setHeader("cache-control", "no-store");
  res.end();
};

/** Middleware serving `/plugin/<id>/layer/<name>` and `/plugin/<id>/ui/<name>.js` from packed builder directories under the layer CSP. */
export function layerRoutes(plugins: Record<string, string>, originOf: () => string): Connect.NextHandleFunction {
  return (req, res, next) => {
    if (req.method !== "GET") return next();
    const [path = "", query = ""] = (req.url ?? "").split("?", 2);
    // A pane's window half (`index.js`, `index.css` from a flat `--out`) in its frame, as `installed.ts` serves a fixture's.
    const half = /^\/plugin\/([^/]+)\/(frame|ui\/index\.(?:js|css))$/.exec(path);
    if (half) {
      const [, id, file] = half;
      if (!id || !Object.hasOwn(plugins, id)) return next();
      const [js, css] = [join(plugins[id]!, "index.js"), join(plugins[id]!, "index.css")];
      const [type, body] =
        file === "frame"
          ? ["text/html; charset=utf-8", frameDocument(id, existsSync(css))]
          : file === "ui/index.js"
            ? ["text/javascript", existsSync(js) ? readFileSync(js) : undefined]
            : ["text/css", existsSync(css) ? readFileSync(css) : undefined];
      if (body === undefined) return notFound(res);
      res.statusCode = 200;
      res.setHeader("content-type", type);
      // The frame's opaque origin reads the sheet, as the kernel serves it.
      if (type === "text/css") res.setHeader("access-control-allow-origin", "*");
      res.setHeader("cache-control", "no-store");
      res.end(body);
      return;
    }
    const layer = /^\/plugin\/([^/]+)\/layer\/(.*)$/.exec(path);
    if (layer) {
      const [, id, name] = layer;
      if (!id || !name || !Object.hasOwn(plugins, id) || !resolveBuilder(plugins[id]!, name)) return notFound(res);
      res.statusCode = 200;
      res.setHeader("content-type", "text/html; charset=utf-8");
      res.setHeader("cache-control", "no-store");
      res.setHeader("x-content-type-options", "nosniff");
      const origin = originOf();
      res.setHeader("content-security-policy", layerCsp(origin, id, name, layerFrameOrigin(origin, id, req.headers.host)));
      res.end(layerDocument(id, name, query));
      return;
    }
    const ui = /^\/plugin\/([^/]+)\/ui\/(.*)$/.exec(path);
    if (ui) {
      const [, id, file] = ui;
      if (!id || !Object.hasOwn(plugins, id)) return next();
      const name = /^([\w-]+)\.js$/.exec(file ?? "")?.[1];
      const resolved = name ? resolveBuilder(plugins[id]!, name) : null;
      if (!name || !resolved) return notFound(res);
      res.statusCode = 200;
      res.setHeader("content-type", "text/javascript");
      res.setHeader("cache-control", "no-store");
      res.setHeader("x-content-type-options", "nosniff");
      const origin = originOf();
      res.setHeader("content-security-policy", layerCsp(origin, id, name, layerFrameOrigin(origin, id, req.headers.host)));
      res.end(readFileSync(resolved));
      return;
    }
    next();
  };
}

export async function serveProd(
  configFile = fileURLToPath(new URL("../../vite.app.config.ts", import.meta.url)),
  modes: string[] = [],
  options?: ServeOptions,
): Promise<{ base: string; close: () => Promise<void> }> {
  const dist = mkdtempSync(join(tmpdir(), "taji-prod-"));
  await build({ configFile, build: { outDir: dist, emptyOutDir: true }, logLevel: "silent" });
  for (const mode of modes) await build({ configFile, mode, build: { outDir: dist }, logLevel: "silent" });
  let origin = "";
  const extra: Plugin[] = options?.plugins
    ? [{ name: "taji-layer-routes", enforce: "pre" as const, configurePreviewServer: (s) => void s.middlewares.use(layerRoutes(options.plugins!, () => origin)) }]
    : [];
  const server = await preview({ configFile, plugins: extra, build: { outDir: dist }, preview: { port: 0 }, logLevel: "silent" });
  const base = server.resolvedUrls!.local[0]!;
  origin = new URL(base).origin;
  return {
    base,
    close: async () => {
      await server.close();
      rmSync(dist, { recursive: true, force: true });
    },
  };
}
