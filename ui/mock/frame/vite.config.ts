// The framed proof's builds (`proof.ts`, through `mock/app/prod.ts`): the host page under /app/, and, in mode `screener`
// or `quotes`, that frame entry as one IIFE with its assets inlined into `frame/<entry>.js` and `.css`: a sandboxed
// frame's opaque origin loads a classic script and a sheet, while a module script or a cross-origin font would need
// CORS. A frame build resolves neither `@taji/plugin/window` nor `@taji/plugin/host`, so reaching either fails it.
// `frameBuild` is that build; `packBuild` runs it on an installed plugin's directory (`ui/pack.ts`, the mock app's frames).
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, mergeConfig, type Plugin, type UserConfig } from "vite";
import plugins from "../../plugins.vite.ts";
import { gamut } from "../../vite.config.ts";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const UI = join(HERE, "../..");
export const ENTRIES = ["screener", "quotes"];

/** `entry` as one IIFE, `<name>.js`, and its sheets, if it imports any, `<name>.css`. The four packages a frame
 *  bundles resolve to the repo's, so an entry outside the repo builds. */
export function frameBuild(entry: string, name: string): UserConfig {
  const repo = (find: string, dir: string) => ({ find: new RegExp(`^${find}(?=/|$)`), replacement: dir });
  return {
    root: HERE,
    plugins: [react(), gamut()],
    resolve: {
      alias: [
        { find: /^@taji\/plugin\/(window|host)$/, replacement: join(HERE, "unresolvable") },
        repo("@taji/plugin", join(UI, "../packages/plugin")),
        repo("@taji/kit", join(UI, "../packages/kit")),
        repo("react", join(UI, "node_modules/react")),
        repo("react-dom", join(UI, "node_modules/react-dom")),
      ],
    },
    // React's production runtime and production JSX whatever NODE_ENV the caller runs under: a build started inside a dev
    // server (the mock app's frames) inherits its `development`, which would compile `jsxDEV` against a runtime without it.
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    oxc: { jsx: { development: false } },
    build: { emptyOutDir: false, lib: { entry, formats: ["iife"], name: "frame", fileName: () => `${name}.js`, cssFileName: name } },
  };
}

/** `<dir>/ui/plugin.tsx` (default export `definePlugin(...)`) through a generated entry, `frame(plugin)`, as `frameBuild`'s
 *  `index.js` and `index.css`. The entry sits at a path in `ui/` that no file holds: the build resolves a library entry
 *  as a path. */
export function packBuild(dir: string): UserConfig {
  const source = join(dir, "ui", "plugin.tsx");
  const ENTRY = join(dir, "ui", "\0entry.ts");
  const entry: Plugin = {
    name: "taji-frame-entry",
    enforce: "pre",
    resolveId: (id) => (id === ENTRY ? ENTRY : undefined),
    load: (id) => (id === ENTRY ? `import plugin from ${JSON.stringify(source)};\nimport { frame } from "@taji/plugin/frame/boot";\nframe(plugin);\n` : undefined),
  };
  return mergeConfig(frameBuild(ENTRY, "index"), { configFile: false, plugins: [entry] });
}

/** A frame entry's page, its CSP naming the origin it was asked on; its sheet CORS, as the kernel serves a frame's. */
function pages(): Plugin {
  return {
    name: "frame-pages",
    configurePreviewServer(server) {
      server.middlewares.use((req, res, next) => {
        const path = (req.url ?? "").split("?")[0]!;
        if (/^\/app\/frame\/\w+\.css$/.test(path)) res.setHeader("access-control-allow-origin", "*");
        const entry = /^\/app\/(\w+)\.html$/.exec(path)?.[1];
        if (!entry || !ENTRIES.includes(entry)) return next();
        res.setHeader("content-type", "text/html; charset=utf-8");
        res.end(readFileSync(join(HERE, `${entry}.html`), "utf8").replaceAll("%ORIGIN%", `http://${req.headers.host}`));
      });
    },
  };
}

export default defineConfig(({ mode }) =>
  ENTRIES.includes(mode)
    ? frameBuild(join(HERE, `${mode}.tsx`), `frame/${mode}`)
    : {
        root: HERE,
        base: "/app/",
        plugins: [react(), tailwindcss(), gamut(), plugins(), pages()],
      },
);
