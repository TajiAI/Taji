// The frame runtime (`runtimeBuild`) as the kernel names it: its fixed entries under the frame protocol's number, every
// import relative (the import map resolves only a pane's bare names), and one React for the pane and the runtime.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { API } from "@taji/plugin/frame/channel";
import { runtimeBuild } from "../../vite.config";

const out = mkdtempSync(join(tmpdir(), "runtime-"));
const dir = join(out, "frame", "runtime", String(API));
const modules = () => readdirSync(dir).filter((name) => name.endsWith(".js"));

beforeAll(() => runtimeBuild(out), 120_000);
afterAll(() => rmSync(out, { recursive: true, force: true }));

test("the eight names the kernel serves are written", () => {
  expect(readdirSync(dir)).toEqual(expect.arrayContaining(["boot.js", "react.js", "jsx-runtime.js", "react-dom.js", "plugin.js", "chart.js", "kit.js", "runtime.css"]));
});

test("no module imports a bare specifier", () => {
  const scan = new Bun.Transpiler({ loader: "js" });
  const bare = modules().flatMap((name) => scan.scanImports(readFileSync(join(dir, name), "utf8")).flatMap(({ path }) => (path.startsWith("./") ? [] : [`${name}: ${path}`])));
  expect(bare).toEqual([]);
});

test("React's internals object is defined in exactly one file", () => {
  const defines = /\.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE\s*=(?!=)/;
  expect(modules().filter((name) => defines.test(readFileSync(join(dir, name), "utf8")))).toHaveLength(1);
});
