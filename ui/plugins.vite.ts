// `virtual:taji-plugins`: every plugin's `plugin.tsx` the build finds, default-exported as one `Plugin[]` that `app.tsx`
// registers: `plugins/*/ui` with no `taji-plugin.toml` beside `ui/`. One with a manifest is a package, which the kernel
// serves in a frame from its packed `ui/index.js`. A pane folder's sheets load where `src/app.tsx` imports them, after
// the kit's, not ahead of them.
import { existsSync, globSync } from "node:fs";
import { posix } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { toPosix } from "./src/sources.ts";

// Every path here is forward-slashed: the build names a module so on every OS, and `globSync` names a match natively.
const ROOT = toPosix(fileURLToPath(new URL("..", import.meta.url)));
const ID = "virtual:taji-plugins";

export default function plugins(): Plugin {
  return {
    name: "taji-plugins",
    // Ahead of the resolver, which would answer the window entry first.
    enforce: "pre",
    resolveId(id) {
      return id === ID ? `\0${id}` : undefined;
    },
    load(id) {
      if (id !== `\0${ID}`) return undefined;
      const files = globSync("plugins/*/ui/plugin.tsx", { cwd: ROOT })
        .map(toPosix)
        .sort()
        .filter((file) => !existsSync(`${ROOT}${posix.dirname(posix.dirname(file))}/taji-plugin.toml`))
        .map((file) => `${ROOT}${file}`);
      return [...files.map((file, i) => `import p${i} from ${JSON.stringify(file)};`), `export default [${files.map((_, i) => `p${i}`).join(", ")}];`].join("\n");
    },
  };
}
