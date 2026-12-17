// A pack built inside a process whose NODE_ENV is `development` (the mock app's dev server, `mock/app/installed.ts`) is
// still a production pack: its JSX calls React's production runtime, which has no `jsxDEV`.
import { expect, test } from "bun:test";
import { join } from "node:path";
import { build, mergeConfig, type Rollup } from "vite";
import { packBuild } from "./vite.config";

test("a pack built under NODE_ENV=development compiles production JSX", async () => {
  const was = process.env.NODE_ENV;
  process.env.NODE_ENV = "development";
  try {
    const out = (await build(mergeConfig(packBuild(join(import.meta.dir, "../../walk/frame/solo")), { logLevel: "silent", build: { write: false } }))) as Rollup.RollupOutput | Rollup.RollupOutput[];
    const js = (Array.isArray(out) ? out : [out]).flatMap((one) => one.output).find((file) => file.fileName === "index.js");
    expect(js?.type === "chunk" && js.code.includes("Hello from solo")).toBe(true);
    expect(js?.type === "chunk" && js.code.includes("jsxDEV")).toBe(false);
  } finally {
    process.env.NODE_ENV = was;
  }
}, 60_000);
