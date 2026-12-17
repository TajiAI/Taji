import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import plugins from "./plugins.vite.ts";

test("the window compiles in its own panes, not a plugin that ships a manifest and so draws in a frame", () => {
  const load = plugins().load as (id: string) => string;
  const source = load("\0virtual:taji-plugins");
  expect(source).toContain("plugins/chart/ui/plugin.tsx");
  expect(source).not.toContain("plugins/taji-sectors/ui/plugin.tsx");
});

test("the_build_reads_no_plugin_list_from_the_environment", () => {
  expect(readFileSync(new URL("./plugins.vite.ts", import.meta.url), "utf8")).not.toMatch(/process\.env|import\.meta\.env/);
});
