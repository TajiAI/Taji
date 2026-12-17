import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { builtinModules } from "node:module";
import { dirname, isAbsolute, join, resolve } from "node:path";

const builtins = new Set(builtinModules);

// Bun also provides some npm names itself (`ws`, `utf-8-validate`): it resolves those to the bare name, not a file.
function isBuiltin(spec: string): boolean {
  if (spec.startsWith("node:") || spec.startsWith("bun:") || builtins.has(spec)) return true;
  try {
    return !isAbsolute(Bun.resolveSync(spec, import.meta.dir));
  } catch {
    return false;
  }
}

type MetaImport = { path: string; external?: boolean };
type MetaSection = Record<string, { imports?: MetaImport[] }>;
export type Metafile = { inputs?: MetaSection; outputs?: MetaSection };

export function refused(metafile: Metafile | undefined): string[] {
  const bad = new Set<string>();
  for (const section of [metafile?.inputs, metafile?.outputs]) {
    for (const entry of Object.values(section ?? {})) {
      for (const imp of entry.imports ?? []) {
        if (imp.external && !isBuiltin(imp.path)) bad.add(imp.path);
      }
    }
  }
  return [...bad];
}

const missingPkgPlugin: Bun.BunPlugin = {
  name: "missing-pkg-stub",
  setup(build) {
    build.onResolve({ filter: /.*/ }, (args) => {
      if (!args.importer || args.path.startsWith(".") || isAbsolute(args.path) || isBuiltin(args.path)) {
        return;
      }
      try {
        Bun.resolveSync(args.path, dirname(args.importer));
        return;
      } catch {
        return { path: args.path, namespace: "missing-pkg" };
      }
    });
    build.onLoad({ filter: /.*/, namespace: "missing-pkg" }, (args) => {
      const msg = JSON.stringify(`${args.path} is not shipped with Taji`);
      return {
        contents: `module.exports = new Proxy(function () {}, { get(_, k) { if (k === "__esModule") return false; throw new Error(${msg}); }, apply() { throw new Error(${msg}); }, construct() { throw new Error(${msg}); } });`,
        loader: "js",
      };
    });
  },
};

/** `entry`'s package directory when it declares dependencies none of which is installed: a checkout before `make setup`.
 * The stub above would otherwise stand in for each, as for an optional import Taji does not ship. */
export function uninstalled(entry: string): string | undefined {
  for (let dir = dirname(resolve(entry)); dir !== dirname(dir); dir = dirname(dir)) {
    const manifest = join(dir, "package.json");
    if (!existsSync(manifest)) continue;
    const { dependencies = {} } = JSON.parse(readFileSync(manifest, "utf8"));
    return Object.keys(dependencies).length > 0 && !existsSync(join(dir, "node_modules")) ? dir : undefined;
  }
}

async function main() {
  const [, , entry, out, ...pairs] = process.argv;
  if (!entry || !out) {
    console.error("usage: bun bundle.ts <entry.ts> <out.js> [NAME=VALUE...]");
    process.exit(1);
  }
  const pkg = uninstalled(entry);
  if (pkg) {
    console.error(`${pkg}'s JS dependencies are not installed: run \`pnpm install --frozen-lockfile\` at the repo root (\`make setup\` runs it)`);
    process.exit(1);
  }
  const define: Record<string, string> = {};
  for (const pair of pairs) {
    const eq = pair.indexOf("=");
    if (eq <= 0) {
      console.error(`invalid define (expected NAME=VALUE): ${pair}`);
      process.exit(1);
    }
    define[pair.slice(0, eq)] = JSON.stringify(pair.slice(eq + 1));
  }

  let res: Bun.BuildOutput;
  try {
    res = await Bun.build({
      entrypoints: [entry],
      target: "bun",
      minify: true,
      define,
      metafile: true,
      plugins: [missingPkgPlugin],
    });
  } catch (err) {
    console.error(err);
    process.exit(1);
  }
  if (!res.success) {
    for (const log of res.logs) console.error(log);
    process.exit(1);
  }

  const bad = refused(res.metafile as Metafile | undefined);
  if (bad.length > 0) {
    for (const pkg of bad) console.error(`refused external import: ${pkg}`);
    process.exit(1);
  }

  const js = (await res.outputs[0].text()).replace(/^#![^\n]*\n/, "");
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, js, { mode: 0o644 });
  chmodSync(out, 0o644);
  writeFileSync(`${out}.meta.json`, JSON.stringify(res.metafile, null, 2), { mode: 0o644 });
}

if (import.meta.main) {
  await main();
}
