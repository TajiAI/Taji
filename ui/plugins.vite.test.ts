import { afterEach, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import plugins from "./plugins.vite.ts";

const at = (file: string) => fileURLToPath(new URL(`../${file}`, import.meta.url));

/** `file`, named in `TAJI_UI_PLUGINS`, built alone; `@taji/plugin` and the libraries stay out of the bundle. */
function built(file: string) {
  process.env.TAJI_UI_PLUGINS = file;
  return build({
    configFile: false,
    logLevel: "silent",
    plugins: [plugins()],
    build: {
      write: false,
      rolldownOptions: { input: at(file), external: (id) => id === "@taji/plugin" || /^(react|lucide-react)(\/|$)/.test(id) },
    },
  });
}

afterEach(() => delete process.env.TAJI_UI_PLUGINS);

test("an outside plugin importing @taji/plugin/window fails the build", async () => {
  await expect(built("ui/walk/frame/greedy/ui/plugin.tsx")).rejects.toThrow("imports @taji/plugin/window: a plugin outside plugins/ imports only @taji/plugin");
});

test("an outside plugin on the frame-safe entry builds", async () => {
  expect(await built("ui/walk/hello.tsx")).toBeDefined();
});

test("an importer named with backslashes, as Windows names it, is held to the same rule", () => {
  process.env.TAJI_UI_PLUGINS = "ui/walk/frame/greedy/ui/plugin.tsx";
  const resolveId = plugins().resolveId as (this: { error: (message: string) => never }, id: string, importer: string) => unknown;
  const error = (message: string): never => {
    throw new Error(message);
  };
  const importer = at("ui/walk/frame/greedy/ui/plugin.tsx").replaceAll("/", "\\");
  expect(() => resolveId.call({ error }, "@taji/plugin/window", importer)).toThrow("imports @taji/plugin/window");
});

test("the window compiles in its own panes, not a plugin that ships a manifest and so draws in a frame", () => {
  const load = plugins().load as (id: string) => string;
  const source = load("\0virtual:taji-plugins");
  expect(source).toContain("plugins/chart/ui/plugin.tsx");
  expect(source).not.toContain("plugins/taji-sectors/ui/plugin.tsx");
});
