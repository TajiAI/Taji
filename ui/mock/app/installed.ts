// The kernel's routes for an installed plugin's window half, in the mock app (the `installed-*` scenes): `GET
// /plugin/<id>/frame`, the document `wire/plugin_ui.rs` writes; `GET /plugin/<id>/ui/index.js` and `index.css`, the pack
// of the frame gate's fixture `ui/walk/frame/<id>` (`packBuild`), and `ui/<name>.svg`, an icon of that fixture's `ui/`;
// `GET /app/frame/kit.css` (`kitBuild`). Each build runs once, on its first ask, in memory.
import { existsSync, readFileSync } from "node:fs";
import type { ServerResponse } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build, mergeConfig, type Connect, type InlineConfig, type Plugin, type Rollup } from "vite";
import { kitBuild } from "../../vite.config";
import { packBuild } from "../frame/vite.config";

const FIXTURES = fileURLToPath(new URL("../../walk/frame/", import.meta.url));

/** A build's files by name. */
async function files(config: InlineConfig): Promise<Map<string, string | Uint8Array>> {
  const out = (await build(mergeConfig(config, { logLevel: "silent", build: { write: false } }))) as Rollup.RollupOutput | Rollup.RollupOutput[];
  return new Map((Array.isArray(out) ? out : [out]).flatMap((one) => one.output).map((file) => [file.fileName, file.type === "chunk" ? file.code : file.source]));
}

const send = (res: ServerResponse, type: string, body: string | Uint8Array | undefined) => {
  if (body === undefined) return void ((res.statusCode = 404), res.end());
  res.setHeader("content-type", type);
  // A sheet is CORS, as the kernel serves it: the frame's opaque origin reads its rules.
  if (type === "text/css") res.setHeader("access-control-allow-origin", "*");
  res.setHeader("cache-control", "no-store");
  res.end(body);
};

/** The document `GET /plugin/<id>/frame` answers (`wire/plugin_ui.rs`): the frame sheet, the pack's where it has one, and its script. */
export function frameDocument(id: string, sheet: boolean): string {
  const own = sheet ? `<link rel="stylesheet" href="/plugin/${id}/ui/index.css" crossorigin>` : "";
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><link rel="stylesheet" href="/app/frame/kit.css" crossorigin>${own}</head><body><div id="root"></div><script src="/plugin/${id}/ui/index.js"></script></body></html>`;
}

function routes(): Connect.NextHandleFunction {
  const built = new Map<string, Promise<Map<string, string | Uint8Array>>>();
  const once = (key: string, config: () => InlineConfig) => {
    if (!built.has(key)) built.set(key, files(config()));
    return built.get(key)!;
  };
  return (req, res, next) => {
    const path = (req.url ?? "").split("?")[0]!;
    if (path === "/app/frame/kit.css") return void once("kit", () => kitBuild("frame")).then((kit) => send(res, "text/css", kit.get("kit.css")), next);
    const [, id, file] = /^\/plugin\/([a-z0-9_-]+)\/(frame|ui\/index\.js|ui\/index\.css|ui\/[a-z0-9_-]+\.svg)$/.exec(path) ?? [];
    if (!id || !existsSync(join(FIXTURES, id, "ui", "plugin.tsx"))) return next();
    if (file?.endsWith(".svg")) return void send(res, "image/svg+xml", existsSync(join(FIXTURES, id, file)) ? readFileSync(join(FIXTURES, id, file)) : undefined);
    once(id, () => packBuild(join(FIXTURES, id))).then((pack) => {
      if (file === "ui/index.js") return send(res, "text/javascript", pack.get("index.js"));
      if (file === "ui/index.css") return send(res, "text/css", pack.get("index.css"));
      send(res, "text/html; charset=utf-8", frameDocument(id, pack.has("index.css")));
    }, next);
  };
}

export default function installed(): Plugin {
  return {
    name: "installed-plugins",
    configureServer: (server) => void server.middlewares.use(routes()),
    configurePreviewServer: (server) => void server.middlewares.use(routes()),
  };
}
