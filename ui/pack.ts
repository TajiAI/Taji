// An installed plugin's window half, packed: `<dir>/ui/plugin.tsx` (default export `definePlugin(...)`, as a compiled-in
// plugin's) run through `frame(plugin)` on the frame build (`mock/frame/vite.config.ts`) into `<dir>/ui/index.js`, one
// IIFE holding React and `@taji/plugin`, and `<dir>/ui/index.css` where it imports a sheet; and each custom layer
// builder its `taji-plugin.toml` names (`[[ui.layers]] renderer = "ui/<name>.js"`), `<dir>/ui/<name>.ts` (default export
// `defineLayer(...)`) run through `serveLayer` into `<dir>/ui/<name>.js`, one IIFE without React. The files the kernel
// serves at `/plugin/<id>/ui/`. `--out` writes them to `<out dir>` instead. `--watch` repacks on each change: with
// `TAJI_PLUGINS=<dir>/..` and `taji ui`, reopening the pane loads the new bundle. Exit 1 on a failed build, or with
// neither a `plugin.tsx` nor a builder to pack.
//
//   bun run ui/pack.ts <plugin dir> [--out <out dir>] [--watch]
import { existsSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { build, mergeConfig, type Plugin, type UserConfig } from "vite";
import { frameBuild, packBuild } from "./mock/frame/vite.config";

const args = process.argv.slice(2);
const watch = args.includes("--watch");
const outAt = args.indexOf("--out");
const [dir] = args.filter((arg, i) => arg !== "--watch" && (outAt < 0 || (i !== outAt && i !== outAt + 1)));
if (!dir || (outAt >= 0 && !args[outAt + 1])) {
  console.error("usage: bun run ui/pack.ts <plugin dir> [--out <out dir>] [--watch]");
  process.exit(1);
}
const ui = join(resolve(dir), "ui");
const out = outAt >= 0 ? resolve(args[outAt + 1]!) : ui;
const manifest = join(resolve(dir), "taji-plugin.toml");
const layers = existsSync(manifest) ? ((Bun.TOML.parse(readFileSync(manifest, "utf8")) as { ui?: { layers?: { renderer?: string }[] } }).ui?.layers ?? []) : [];
const builders = layers.flatMap(({ renderer }) => /^ui\/([\w-]+)\.js$/.exec(renderer ?? "")?.[1] ?? []);
const plugin = existsSync(join(ui, "plugin.tsx"));
if (!plugin && builders.length === 0) {
  console.error(`${join(ui, "plugin.tsx")}: no such file, and ${manifest} names no layer builder`);
  process.exit(1);
}

/** `<ui>/<name>.ts` through a generated entry, `serveLayer(builder)`, as `frameBuild`'s `<name>.js`. */
function layerBuild(name: string): UserConfig {
  const source = join(ui, `${name}.ts`);
  const ENTRY = join(ui, `\0${name}.entry.ts`);
  const entry: Plugin = {
    name: "taji-layer-entry",
    enforce: "pre",
    resolveId: (id) => (id === ENTRY ? ENTRY : undefined),
    load: (id) => (id === ENTRY ? `import l from ${JSON.stringify(source)};\nimport { serveLayer } from "@taji/plugin/layer/serve";\nserveLayer(l);\n` : undefined),
  };
  return mergeConfig(frameBuild(ENTRY, name), { configFile: false, plugins: [entry] });
}

const packs = [...(plugin ? [packBuild(resolve(dir))] : []), ...builders.map(layerBuild)];
// A failed or sheetless pack leaves no file of an earlier one.
for (const file of [...(plugin ? ["index.js", "index.css"] : []), ...builders.map((name) => `${name}.js`)]) rmSync(join(out, file), { force: true });
try {
  for (const config of packs) await build(mergeConfig(config, { logLevel: "warn", build: { outDir: out, watch: watch ? {} : null } }));
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
  process.exit(1);
}
