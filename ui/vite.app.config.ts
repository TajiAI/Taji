import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Connect, type Plugin } from "vite";
import installed from "./mock/app/installed";
import plugins from "./plugins.vite.ts";
import { declaredMark } from "./src/art/providers";
import { gamut } from "./vite.config.ts";

/**
 * The kernel's `GET /plugin/<id>/mark` and `GET /plugin/<id>/shot/<n>`: the file an in-tree plugin's manifest declares
 * in `[mark]`, or as its `n`th `[details]` shot, else a 404.
 */
function marks(): Plugin {
  const serve: Connect.NextHandleFunction = (req, res, next) => {
    const [, id, asked] = /^\/plugin\/([a-z0-9_-]+)\/(mark|shot\/\d+)$/.exec((req.url ?? "").split("?")[0]!) ?? [];
    if (!id || !asked) return next();
    const dir = fileURLToPath(new URL(`../plugins/${id}/`, import.meta.url));
    const toml = existsSync(`${dir}taji-plugin.toml`) ? readFileSync(`${dir}taji-plugin.toml`, "utf8") : "";
    const shots = /^shots = \[(.*)\]$/m.exec(toml)?.[1] ?? "";
    const file =
      asked === "mark"
        ? declaredMark(toml)?.file
        : [...shots.matchAll(/\bfile = "(ui\/[a-z0-9_-]+\.png)"/g)][Number(asked.slice("shot/".length))]?.[1];
    if (!file) return void ((res.statusCode = 404), res.end());
    res.setHeader("Content-Type", file.endsWith(".svg") ? "image/svg+xml" : "image/png");
    res.end(readFileSync(`${dir}${file}`));
  };
  return { name: "marks", configureServer: (server) => void server.middlewares.use(serve), configurePreviewServer: (server) => void server.middlewares.use(serve) };
}

/** The kernel's `GET /app/logo/<category>/<symbol>`, asked of the logo service it fetches from (`TAJI_LOGO_URL`, empty for none). */
function logos(): Plugin {
  const base = process.env.TAJI_LOGO_URL ?? "https://logos.taji.is";
  const missed = new Set<string>();
  return {
    name: "logos",
    configureServer(server) {
      server.middlewares.use("/app/logo/", async (req, res) => {
        const key = (req.url ?? "").slice(1).split("?")[0]!;
        const answer = base && !missed.has(key) ? await fetch(`${base}/${key}.png`, { redirect: "manual" }).catch(() => null) : null;
        if (answer?.status === 404) missed.add(key);
        if (answer?.status !== 200) return void ((res.statusCode = 404), res.end());
        res.setHeader("Content-Type", "image/png");
        res.end(new Uint8Array(await answer.arrayBuffer()));
      });
    },
  };
}

// The app over a fake kernel (mock/app/): served under /app/ as the kernel serves the bundle.
export default defineConfig({
  root: "mock/app",
  base: "/app/",
  // The app's own static files (`offline.html`), as the page's build serves them.
  publicDir: fileURLToPath(new URL("./public", import.meta.url)),
  plugins: [react(), tailwindcss(), gamut(), logos(), marks(), plugins(), installed()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  server: { port: 7793 },
  // The sheet's page beside the app's, as the kernel serves `/app/sheet/`.
  build: { rolldownOptions: { input: { main: fileURLToPath(new URL("./mock/app/index.html", import.meta.url)), sheet: fileURLToPath(new URL("./mock/app/sheet/index.html", import.meta.url)) } } },
});
