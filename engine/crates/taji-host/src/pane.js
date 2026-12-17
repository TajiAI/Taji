// A pane's transform, run as `bun -e`: {"files": {"ui/<name>.tsx": "<text>"}, "env": "<dir>" | null, "runtime": [<name>]}
// on stdin; one bundle of ui/plugin.tsx, {"bundle": {"code", "map", "css"} | null, "errors"} on stdout.
const { files, env, runtime } = await Bun.stdin.json();
// Inside the environment, so Bun's own resolution, with the browser's conditions, finds its packages from an own file.
const ROOT = env === null ? "/__pane__/" : `${env}/__pane__/`;
const virtual = Object.fromEntries(Object.entries(files).map(([file, text]) => [ROOT + file, text]));
const served = new Set(runtime);
const bare = (spec) => !/^(\.|\/|[a-z]+:)/i.test(spec);
const undeclared = (spec) => `${spec} is no package of this pane: declare it in package.json`;
// The refusals thrown at resolve, each by its message: Bun places them at no line.
const refused = new Map();

function refuse(spec, message) {
  refused.set(message, spec);
  throw new Error(message);
}

// `./x`, `./x.ts` or `./x.tsx` naming a source in `ui/`, as its virtual path.
function own(spec) {
  const name = `ui/${spec.slice(2)}`;
  const named = /\.tsx?$/.test(name) ? [name] : [`${name}.ts`, `${name}.tsx`];
  const file = named.find((n) => Object.hasOwn(files, n));
  return file === undefined ? undefined : { path: ROOT + file };
}

const pane = {
  name: "pane",
  setup(build) {
    build.onResolve({ filter: /.*/ }, (to) => {
      const spec = to.path;
      if (spec.startsWith(ROOT)) return { path: spec };
      if (served.has(spec)) return { path: spec, external: true };
      if (/^react(-dom)?\//.test(spec)) refuse(spec, `${spec} is not served to a pane`);
      if (!to.importer.startsWith(ROOT)) return undefined;
      if (spec.startsWith("./") && !spec.includes("/", 2)) {
        return spec.endsWith(".css") ? { path: spec, namespace: "sheet" } : own(spec);
      }
      if (bare(spec) && env === null) refuse(spec, undeclared(spec));
      return undefined;
    });
    // An own sheet is linked by the frame, not bundled.
    build.onLoad({ filter: /.*/, namespace: "sheet" }, () => ({ contents: "", loader: "js" }));
  },
};

// A path as the version names it: an own source as `ui/<name>`, a package's from its `node_modules/`.
function named(path) {
  const at = path.lastIndexOf("__pane__/ui/");
  if (at >= 0) return path.slice(at + "__pane__/".length);
  const modules = path.indexOf("node_modules/");
  return modules >= 0 ? path.slice(modules) : path;
}

// Bun's line and column, each from 1; a refusal at the first quoting of its specifier; else at 0:0.
async function placed(log) {
  const at = log.position;
  const file = at?.file ? named(at.file) : "ui/plugin.tsx";
  let [line, column] = at && at.line > 0 ? [at.line, at.column] : [0, 0];
  let message = String(log.message ?? log);
  const spec = refused.get(message);
  if (spec !== undefined && at?.file) {
    const text = at.file.startsWith(ROOT) ? virtual[at.file] : await Bun.file(at.file).text().catch(() => "");
    const found = Math.max(text.indexOf(`"${spec}"`), text.indexOf(`'${spec}'`));
    if (found >= 0) {
      const before = text.slice(0, found).split("\n");
      [line, column] = [before.length, before[before.length - 1].length + 1];
    }
  } else if (log.name === "ResolveMessage" && at?.file?.startsWith(ROOT) && bare(log.specifier ?? "")) {
    message = undeclared(log.specifier);
  }
  return { file, line, column, rule: "transform", message };
}

let built;
try {
  built = await Bun.build({
    entrypoints: [`${ROOT}ui/plugin.tsx`],
    files: virtual,
    target: "browser",
    format: "esm",
    splitting: false,
    sourcemap: "external",
    minify: { whitespace: true, syntax: true, identifiers: false },
    jsx: { runtime: "automatic", importSource: "react", development: false },
    plugins: [pane],
    throw: false,
  });
} catch (e) {
  built = { success: false, logs: e?.errors ?? [e] };
}
const failed = built.logs.filter((log) => log.level === undefined || log.level === "error");
const errors = await Promise.all(failed.map(placed));
let bundle = null;
if (built.success && errors.length === 0) {
  const text = async (kind, ext) => (await built.outputs.find((o) => o.kind === kind && o.path.endsWith(ext))?.text()) ?? "";
  const map = JSON.parse(await text("sourcemap", ".js.map"));
  map.sources = map.sources.map(named);
  bundle = { code: await text("entry-point", ".js"), map: JSON.stringify(map), css: await text("asset", ".css") };
}
process.stdout.write(JSON.stringify({ bundle, errors }));
