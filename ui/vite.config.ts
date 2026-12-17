import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import { build, defineConfig, type InlineConfig, type Plugin } from "vite";
import { mirror, type TokenRule } from "@taji/kit/vivid";
import plugins from "./plugins.vite.ts";

const TOKENS = fileURLToPath(new URL("../packages/kit/tokens.css", import.meta.url));

/** `tokens.css`'s Display-P3 mirror (`@taji/kit/vivid`) after its last rule, in every sheet a build writes that holds it,
 *  imported or `@import`ed (an `@import`ed file reaches no plugin's `transform`, so this runs in the sheet's PostCSS
 *  pass): on a wide-gamut screen the page's colours and a framed plugin's kit go vivid with no scan at boot. */
export function gamut(): Plugin {
  return {
    name: "gamut",
    config: () => ({
      css: {
        postcss: {
          plugins: [
            {
              postcssPlugin: "gamut",
              OnceExit(root, { parse }) {
                const held = (node: (typeof root.nodes)[number]) => node.source?.input.file?.split("?")[0] === TOKENS;
                const rules: TokenRule[] = [];
                const visit = (nodes: typeof root.nodes, media: string[]): void => {
                  for (const node of nodes) {
                    if (node.type === "atrule" && node.name === "media") visit(node.nodes ?? [], [...media, node.params]);
                    else if (node.type === "rule" && held(node)) {
                      const declarations = node.nodes.flatMap((decl) => (decl.type === "decl" && decl.prop.startsWith("--") ? [[decl.prop, decl.value]] : []));
                      rules.push({ selector: node.selector, media, declarations: Object.fromEntries(declarations) });
                    }
                  }
                };
                visit(root.nodes, []);
                root.nodes.findLast(held)?.after(parse(mirror(rules), { from: TOKENS }));
              },
            },
          ],
        },
      },
    }),
  };
}

/** `kit.css` into `outDir`, for a framed plugin's document (`GET /app/frame/kit.css`): its own build, whose fonts are
 *  inlined where the page's are files, since a sandboxed frame's opaque origin loads no font from the kernel. */
export const kitBuild = (outDir: string): InlineConfig => ({
  configFile: false,
  publicDir: false,
  logLevel: "warn",
  plugins: [gamut()],
  build: {
    outDir,
    emptyOutDir: false,
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    rolldownOptions: { input: fileURLToPath(new URL("./src/frame/kit.css", import.meta.url)), output: { assetFileNames: "[name][extname]" } },
  },
});

/** `@taji/plugin/frame/channel`'s `API`, which Node cannot import into a config; `mock/frame/runtime.test.ts` reads the
 *  runtime under that number. */
const API = 0;
const PLUGIN = fileURLToPath(new URL("../packages/plugin/", import.meta.url));
const MODULES = fileURLToPath(new URL("./node_modules/", import.meta.url));
const require = createRequire(MODULES);

/** A module that re-exports `id`'s names one by one: an entry over a CommonJS package (`react`) needs its names spelled
 *  for its ES output to export them. */
const reexport = (id: string) => `export { default, ${Object.keys(require(id)).join(", ")} } from "${id}";\n`;

/** The runtime a written pane's module document loads (`GET /app/frame/runtime/<API>/`), into `outDir`'s
 *  `frame/runtime/<API>/`: ES modules whose names the kernel writes into the import map and the page without reading
 *  them, `boot.js` (`frame/runtime.ts`), `react.js`, `jsx-runtime.js`, `react-dom.js`, `plugin.js` (`@taji/plugin` whole),
 *  `chart.js` and `kit.js`, and one sheet, `runtime.css`, written empty if no entry has styles. The entries' shared code is
 *  two chunks they import by relative path, so the frame holds one React, one React DOM and one Base UI: `shared.js`,
 *  what boot's own bundle keeps (`bootKeeps`), and `parts.js`, the rest. The IIFE frame's rules hold
 *  (`mock/frame/vite.config.ts`): production React and JSX, `@taji/plugin/window` and `/host` unresolvable. */
export async function runtimeBuild(outDir: string): Promise<void> {
  const dir = join(outDir, "frame", "runtime", String(API));
  // Lib mode resolves an entry as a path: these three sit at paths no file holds, as `packBuild`'s entry does.
  const at = (name: string) => join(MODULES, `\0${name}.js`);
  const entries = new Map([
    [at("react"), reexport("react")],
    [at("jsx-runtime"), reexport("react/jsx-runtime")],
    [at("react-dom"), reexport("react-dom")],
  ]);
  const own = (name: string) => ({ find: new RegExp(`^${name}(?=/|$)`), replacement: join(MODULES, name) });
  const boot = join(PLUGIN, "frame/runtime.ts");
  const config = (entry: Record<string, string>, write: boolean, groups: CodeSplittingGroup[]): InlineConfig => ({
    configFile: false,
    publicDir: false,
    logLevel: "warn",
    plugins: [react(), gamut(), { name: "runtime-entries", enforce: "pre", resolveId: (id) => (entries.has(id) ? id : undefined), load: (id) => entries.get(id) }],
    resolve: {
      alias: [{ find: /^@taji\/plugin\/(window|host)$/, replacement: fileURLToPath(new URL("./mock/frame/unresolvable", import.meta.url)) }, own("react"), own("react-dom")],
    },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    oxc: { jsx: { development: false } },
    build: {
      outDir: dir,
      write,
      emptyOutDir: false,
      assetsInlineLimit: Number.MAX_SAFE_INTEGER,
      lib: { entry, formats: ["es"], fileName: (_, name) => `${name}.js`, cssFileName: "runtime" },
      rolldownOptions: { output: { chunkFileNames: "[name].js", codeSplitting: { groups } } },
    },
  });
  const keeps = bootKeeps(await build(config({ boot }, false, [])));
  const all = { boot, react: at("react"), "jsx-runtime": at("jsx-runtime"), "react-dom": at("react-dom"), plugin: join(PLUGIN, "index.ts"), chart: join(PLUGIN, "chart/index.tsx"), kit: join(PLUGIN, "kit/index.ts") };
  // Every module two entries share is in `shared.js` or `parts.js`, names the kernel can preload with the entries;
  // `shared` first, so a part's dependencies boot also keeps (React) stay where boot finds them.
  await build(
    config(all, true, [
      { name: "shared", test: (id) => keeps.has(id), minShareCount: 2, priority: 2 },
      { name: "parts", test: /./, minShareCount: 2, priority: 1 },
    ]),
  );
  if (!existsSync(join(dir, "runtime.css"))) writeFileSync(join(dir, "runtime.css"), "");
}

type CodeSplittingGroup = { name: string; test: RegExp | ((id: string) => boolean); minShareCount: number; priority: number };
type Rendered = { output: readonly ({ type: "asset" } | { type: "chunk"; modules: Record<string, { renderedLength: number }> })[] };

/** The modules a build of `boot` alone keeps in its bundle, what every pane mount parses before boot connects and
 *  imports the pane, with no code cache in a frame's opaque origin: the runtime's `shared.js`. A module boot merely
 *  imports through a barrel (`motion/react`) and never uses, and what only `plugin` and `kit` share (Base UI, the rest
 *  of motion), go to `parts.js`, which parses beside boot instead of ahead of it. */
export function bootKeeps(built: unknown): Set<string> {
  const kept = new Set<string>();
  for (const out of [built].flat() as Rendered[])
    for (const item of out.output) if (item.type === "chunk") for (const [id, module] of Object.entries(item.modules)) if (module.renderedLength > 0) kept.add(id);
  return kept;
}

const STAMP = "__OFFLINE_HASH__";

/** `sw.js` with its cache name stamped by `offline` 's content: a release that changes the page changes the worker's
 *  bytes, so a paired phone reinstalls it and `activate` drops the old page's cache. */
export function stampWorker(worker: string, offline: string): string {
  if (!worker.includes(STAMP)) throw new Error(`sw.js has no ${STAMP} to stamp`);
  return worker.replaceAll(STAMP, createHash("sha256").update(offline).digest("hex").slice(0, 12));
}

const PACKED = /\.(html|js|css|json|svg|wasm|wav|webmanifest)$/;

/** `<file>.br` and `<file>.gz` beside each text file under `dir` that they shrink, for the kernel to answer a request that
 *  accepts the coding (`GET /app/<path>`, `wire/app.rs`). A png or a woff2 is compressed already. */
export function precompress(dir: string): void {
  for (const name of readdirSync(dir, { recursive: true, encoding: "utf8" }).filter((name) => PACKED.test(name))) {
    const file = join(dir, name);
    const raw = readFileSync(file);
    const brotli = brotliCompressSync(raw, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: raw.length } });
    for (const [ext, packed] of [["br", brotli], ["gz", gzipSync(raw, { level: 9 })]] as const) if (packed.length < raw.length) writeFileSync(`${file}.${ext}`, packed);
  }
}

/** What follows the written bundle, in this order because each reads what the one before wrote: `frame/kit.css` at that
 *  name beside the page's bundle, the frame runtime, `sw.js` stamped with `offline.html`'s hash, then the precompressed copies. */
function finish(): Plugin {
  let outDir = "dist";
  return {
    name: "finish",
    apply: "build",
    configResolved: (config) => void (outDir = config.build.outDir),
    async closeBundle() {
      await build(kitBuild(join(outDir, "frame")));
      await runtimeBuild(outDir);
      const read = (file: string) => readFileSync(new URL(`./public/${file}`, import.meta.url), "utf8");
      writeFileSync(join(outDir, "sw.js"), stampWorker(read("sw.js"), read("offline.html")));
      precompress(outDir);
    },
  };
}

// The kernel serves the built bundle under /app/, so every asset URL is
// rooted there. There is no dev-server proxy: one origin, one auth path.
export default defineConfig({
  base: "/app/",
  plugins: [react(), tailwindcss(), gamut(), plugins(), finish()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  // A font or a sound is always a file: the kernel's CSP (`font-src 'self'`, `default-src 'self'` for media) refuses an inlined `data:` one.
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // The link sheet is a page of its own, `/app/sheet/` (`src/sheet/main.tsx`).
    rolldownOptions: { input: { main: fileURLToPath(new URL("./index.html", import.meta.url)), sheet: fileURLToPath(new URL("./sheet/index.html", import.meta.url)) } },
    assetsInlineLimit: (file) => (/\.(woff2?|wav)$/.test(file) ? false : undefined),
  },
});
