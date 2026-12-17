/**
 * How Taji starts a `[process.bun]` plugin: `[bun, <this, or bin/taji-process.js built from it>, <script>]`, the Python
 * SDK's `boot.py`'s twin. It points the console at stderr (the plugin's log), serves this boot's own SDK as the module
 * `@taji/process`, then imports the script with `process.argv[1]` its path, as `bun <script>` would give it.
 */
import { Console } from "node:console";
import { resolve } from "node:path";
import * as sdk from "./index.ts";

// A whole console, not `log`, `info` and `debug` rebound: Bun's `dir`, `table`, `count`, `trace` and `group` write
// stdout natively, past a rebound `log`. The type is Bun's console less what it adds, `write` (stdout raw) and line
// reads of stdin among them, which a plugin must not reach.
globalThis.console = new Console(process.stderr) as typeof console;
Bun.plugin({
  name: "@taji/process",
  setup(build) {
    build.module("@taji/process", () => ({ exports: sdk, loader: "object" }));
  },
});
const script = resolve(process.argv[2] ?? "");
process.argv.splice(1, 1);
await import(script);
