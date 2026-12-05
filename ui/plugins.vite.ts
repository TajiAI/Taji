// `virtual:taji-plugins`: every plugin's `plugin.tsx` the build finds, default-exported as one `Plugin[]` that `app.tsx`
// registers. The tree's are `plugins/*/ui` with no `taji-plugin.toml` beside `ui/`: one with a manifest is a package, which
// the kernel serves in a frame from its packed `ui/index.js`; `TAJI_UI_PLUGINS` adds files or globs, colon-separated, from the repo root
// (`plugin_gate.sh`: `ui/walk/hello.tsx`). A pane folder's sheets load where `src/app.tsx` imports them, after the kit's,
// not ahead of them. A `TAJI_UI_PLUGINS` file outside `plugins/` and `ui/src/` is an outsider's, held to the frame-safe
// entry: a module under its directory that imports `@taji/plugin/window` or `@taji/plugin/host` fails the build.
import { existsSync, globSync } from "node:fs";
import { posix } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { toPosix } from "./src/sources.ts";

// Every path here is forward-slashed: the build names a module so on every OS, and `globSync` names a match natively.
const ROOT = toPosix(fileURLToPath(new URL("..", import.meta.url)));
const GLOB = "plugins/*/ui/plugin.tsx";
const FIRST_PARTY = ["plugins/", "ui/src/"];
const ID = "virtual:taji-plugins";

/** The files `globs` match, from the repo root, each once. */
const found = (globs: string[]) => [...new Set(globs.flatMap((glob) => globSync(glob, { cwd: ROOT }).map(toPosix).sort()))];
const entries = () => process.env.TAJI_UI_PLUGINS?.split(":").filter(Boolean) ?? [];

export default function plugins(): Plugin {
  const outside = found(entries())
    .filter((file) => !FIRST_PARTY.some((dir) => file.startsWith(dir)))
    .map((file) => `${ROOT}${posix.dirname(file)}/`);
  return {
    name: "taji-plugins",
    // Ahead of the resolver, which would answer the window entry first.
    enforce: "pre",
    resolveId(id, importer) {
      if (id === ID) return `\0${id}`;
      if (/^@taji\/plugin\/(window|host)$/.test(id) && importer && outside.some((dir) => toPosix(importer).startsWith(dir)))
        this.error(`${importer} imports ${id}: a plugin outside plugins/ imports only @taji/plugin, which a frame can run`);
      return undefined;
    },
    load(id) {
      if (id !== `\0${ID}`) return undefined;
      const own = found([GLOB]).filter((file) => !existsSync(`${ROOT}${posix.dirname(posix.dirname(file))}/taji-plugin.toml`));
      const files = [...new Set([...own, ...found(entries())])].map((file) => `${ROOT}${file}`);
      return [...files.map((file, i) => `import p${i} from ${JSON.stringify(file)};`), `export default [${files.map((_, i) => `p${i}`).join(", ")}];`].join("\n");
    },
  };
}
