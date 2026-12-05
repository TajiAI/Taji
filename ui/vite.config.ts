import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import { build, defineConfig, type InlineConfig, type Plugin } from "vite";
import { mirror, type TokenRule } from "@taji/kit/vivid";
import plugins from "./plugins.vite.ts";

const OUT = process.env.TAJI_UI_OUT ?? "dist";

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
 *  name beside the page's bundle, `sw.js` stamped with `offline.html`'s hash, then the precompressed copies. */
function finish(): Plugin {
  let outDir = OUT;
  return {
    name: "finish",
    apply: "build",
    configResolved: (config) => void (outDir = config.build.outDir),
    async closeBundle() {
      await build(kitBuild(join(outDir, "frame")));
      const read = (file: string) => readFileSync(new URL(`./public/${file}`, import.meta.url), "utf8");
      writeFileSync(join(outDir, "sw.js"), stampWorker(read("sw.js"), read("offline.html")));
      precompress(outDir);
    },
  };
}

// The kernel serves the built bundle under /app/, so every asset URL is
// rooted there. There is no dev-server proxy: one origin, one auth path.
// `TAJI_UI_OUT` writes the bundle elsewhere than `dist` (`plugin_gate.sh`).
export default defineConfig({
  base: "/app/",
  plugins: [react(), tailwindcss(), gamut(), plugins(), finish()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  // A font or a sound is always a file: the kernel's CSP (`font-src 'self'`, `default-src 'self'` for media) refuses an inlined `data:` one.
  build: {
    outDir: OUT,
    emptyOutDir: true,
    // The link sheet is a page of its own, `/app/sheet/` (`src/sheet/main.tsx`).
    rolldownOptions: { input: { main: fileURLToPath(new URL("./index.html", import.meta.url)), sheet: fileURLToPath(new URL("./sheet/index.html", import.meta.url)) } },
    assetsInlineLimit: (file) => (/\.(woff2?|wav)$/.test(file) ? false : undefined),
  },
});
