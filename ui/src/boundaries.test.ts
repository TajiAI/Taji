// The UI's boundaries: a plugin's UI imports only its own folder, `@taji/plugin` and its `layer` modules (its
// tests also `@taji/plugin/test`, a `WINDOW_BOUND` plugin also `@taji/plugin/window`), the kit and the shared deps of
// `plugins/package.json`, never another plugin or the window's own; `@taji/plugin` imports no window or plugin path, the
// kit neither; React roots are `main.tsx`'s, the sheet's and a frame's boot; the sheet's entry runs no plugin; the window's
// page posts no vault verb that makes, types or voids the backup password: the sheet's forms reach a page only through
// `link/Sheet.tsx`'s `import()`, which a phone alone runs.
import { expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { toPosix } from "./sources";

const REPO = resolve(import.meta.dir, "../..");
const IMPORT = /^\s*(?:import|export)\s[^;]*?\sfrom\s*"([^"]+)"|^\s*import\s*"([^"]+)"|\bimport\(\s*"([^"]+)"\s*\)/gm;

function files(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { recursive: true, encoding: "utf8" })
    .filter((file) => /\.tsx?$/.test(file) && !toPosix(file).split("/").includes("node_modules"))
    .map((file) => join(dir, file));
}

/** What `file` imports; `dynamic` false leaves out its `import()`s. */
function imports(file: string, dynamic = true): string[] {
  return [...readFileSync(file, "utf8").matchAll(IMPORT)].map((m) => m[1] ?? m[2] ?? (dynamic ? m[3] : undefined)).filter((spec) => spec !== undefined);
}

const isTest = (file: string) => /\.test\.tsx?$/.test(file);
const at = (file: string) => toPosix(relative(REPO, file));

const WINDOW_BOUND = ["book", "calendar", "chart", "ladder", "options", "reference", "watchlist"];

function pluginDirs(): [string, string[]][] {
  return readdirSync(join(REPO, "plugins")).map((id): [string, string[]] => [id, [join(REPO, "plugins", id, "ui")]]).filter(([, dirs]) => dirs.every(existsSync));
}

test("a plugin's UI imports its own folders, @taji/plugin, the kit and the plugins' shared deps alone", () => {
  const deps = Object.keys(JSON.parse(readFileSync(join(REPO, "plugins/package.json"), "utf8")).dependencies);
  const plugins = pluginDirs();
  expect(plugins.length).toBeGreaterThan(0);
  const wrong: string[] = [];
  for (const [id, dirs] of plugins) {
    for (const file of dirs.flatMap(files)) {
      for (const spec of imports(file)) {
        const ok = spec.startsWith(".")
          ? dirs.some((dir) => resolve(dirname(file), spec).startsWith(dir + sep))
          : spec === "@taji/plugin" ||
            spec === "@taji/plugin/layer" ||
            spec === "@taji/plugin/layer/stock" ||
            spec === "@taji/plugin/chart" ||
            spec === "@taji/plugin/kit" ||
            (spec === "@taji/plugin/test" && isTest(file)) ||
            (spec === "@taji/plugin/window" && WINDOW_BOUND.includes(id)) ||
            spec.startsWith("@taji/kit/") ||
            (isTest(file) && /^(bun|node):/.test(spec)) ||
            deps.some((dep) => !dep.startsWith("@taji/") && (spec === dep || spec.startsWith(`${dep}/`)));
        if (!ok) wrong.push(`${at(file)} imports ${spec}`);
      }
    }
  }
  expect(wrong.sort()).toEqual([]);
});

test("@taji/plugin imports no window or plugin path, and the kit neither", () => {
  const wrong: string[] = [];
  for (const [pkg, banned] of [
    ["packages/plugin", ["ui", "plugins", "window", "agent"]],
    ["packages/kit", ["ui", "plugins", "window", "agent", "packages/plugin"]],
  ] as const) {
    // A test may hold the package to the window's fake kernel or one of its modules: the shipped modules may not.
    for (const file of files(join(REPO, pkg)).filter((file) => !isTest(file))) {
      for (const spec of imports(file)) {
        const into = spec.startsWith(".") ? at(resolve(dirname(file), spec)) : spec === "@taji/plugin" || spec.startsWith("@taji/plugin/") ? "packages/plugin" : null;
        if (into !== null && banned.some((root) => into === root || into.startsWith(`${root}/`))) wrong.push(`${at(file)} imports ${spec}`);
      }
    }
  }
  expect(wrong).toEqual([]);
});

test("the plugins that import @taji/plugin/window are exactly WINDOW_BOUND", () => {
  const bound = pluginDirs().filter(([, dirs]) => dirs.some((dir) => files(dir).some((file) => imports(file).includes("@taji/plugin/window")))).map(([id]) => id);
  expect(bound.sort()).toEqual(WINDOW_BOUND);
});

test("React roots: app.tsx's and a frame's boot", () => {
  const roots = ["ui/src", "plugins", "packages"]
    .flatMap((dir) => files(join(REPO, dir)))
    .filter((file) => !isTest(file) && /\bcreateRoot\b/.test(readFileSync(file, "utf8")))
    .map(at);
  expect(roots).toContain("ui/src/app.tsx");
  expect(roots.filter((file) => file !== "ui/src/app.tsx" && file !== "ui/src/sheet/main.tsx" && file !== "packages/plugin/frame/boot.tsx" && file !== "packages/kit/test/dom.ts")).toEqual([]);
});

const resolveSpec = (file: string, spec: string) => Bun.resolveSync(spec, dirname(file));

/** The source files `entries` import, transitively, outside `node_modules`; `unresolved` what no file resolves to.
 *  `dynamic` false follows static imports alone; a file in `skip` is not walked into. */
function closure(entries: string[], dynamic = true, skip: string[] = []): { seen: Set<string>; unresolved: string[] } {
  const seen = new Set<string>();
  const unresolved: string[] = [];
  const walk = (file: string) => {
    if (seen.has(file) || skip.includes(file)) return;
    seen.add(file);
    for (const spec of imports(file, dynamic)) {
      let to: string;
      try {
        to = resolveSpec(file, spec);
      } catch {
        unresolved.push(`${at(file)} imports ${spec}`);
        continue;
      }
      if (!toPosix(to).includes("/node_modules/") && /\.tsx?$/.test(to)) walk(to);
    }
  };
  for (const entry of entries) walk(entry);
  return { seen, unresolved };
}

test("the sheet's entry runs no plugin: its import closure holds no plugin path, no `virtual:taji-plugins`, no `register` call", () => {
  const { seen, unresolved } = closure([join(REPO, "ui/src/sheet/main.tsx")]);
  const wrong = [...unresolved];
  for (const file of seen) {
    if (!file.startsWith(join(REPO, "packages/plugin/")) && /\bregister\(/.test(readFileSync(file, "utf8"))) wrong.push(`${at(file)} calls register`);
  }
  const plugin = [...seen].map(at).filter((file) => file.startsWith("plugins/"));
  expect(seen.size).toBeGreaterThan(1);
  expect([...wrong, ...plugin]).toEqual([]);
});

test("the sound page (`?gate=sound`) loads only sounds: the entry's static import closure holds no shell, no plugin, no React root", () => {
  const { seen } = closure([join(REPO, "ui/src/main.tsx")], false);
  const loaded = [...seen].map(at);
  expect(loaded).toContain("packages/kit/trade/sounds.ts");
  expect(loaded.filter((file) => /^ui\/src\/(shell|app)|^plugins\/|^packages\/plugin\//.test(file))).toEqual([]);
});

test("each page entry links the kit's sheets before anything else", () => {
  expect(imports(join(REPO, "ui/src/sheets.ts"))).toEqual([
    "@taji/kit/liquikit/glass/glass.css",
    "@taji/kit/liquikit/glass/glass-pane.css",
    "@taji/kit/liquikit/glass/glass-segmented.css",
    "@taji/kit/liquikit/glass/glass-switch.css",
    "@taji/kit/liquikit/liquikit.css",
    "@taji/kit/fonts.css",
    "@taji/kit/tokens.css",
    "@taji/kit/base.css",
    "@taji/kit/warm.css",
  ]);
  expect(imports(join(REPO, "ui/src/main.tsx"))[0]).toBe("./sheets");
  expect(imports(join(REPO, "ui/mock/app/main.ts"))[0]).toBe("../../src/sheets");
});

const ORDER = "@layer properties, reset, vendor, tw;";
const uncommented = (file: string) => readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").trim();

test("the cascade's order is declared, not loaded: every sheet that opens a layer names the order first; liquikit in vendor, Tailwind in tw, the element resets in reset", () => {
  const sheets = execFileSync("git", ["ls-files", "*.css"], { cwd: REPO, encoding: "utf8" }).split("\n").filter(Boolean).map((file) => join(REPO, file));
  const opens = sheets.filter((file) => /@layer\b|\blayer\(/.test(uncommented(file)));
  expect(opens.map(at).filter((file) => !uncommented(join(REPO, file)).startsWith(ORDER))).toEqual([]);
  for (const name of ["glass/glass.css", "glass/glass-pane.css", "glass/glass-segmented.css", "glass/glass-switch.css", "liquikit.css"]) {
    const src = uncommented(join(REPO, "packages/kit/liquikit", name));
    const body = src.startsWith(ORDER) ? src.slice(ORDER.length).trim() : "";
    // One `@layer vendor{…}` holding the whole sheet: the brace it opens closes last.
    let depth = 0;
    const closes = [...body].flatMap((c, i) => (c === "{" ? (depth++, []) : c === "}" && --depth === 0 ? [i] : []));
    expect([name, /^@layer vendor\s*\{/.test(body) && closes.length === 1 && closes[0] === body.length - 1]).toEqual([name, true]);
  }
  expect(uncommented(join(REPO, "ui/src/agent/kit.css"))).toMatch(/@import "tailwindcss\/utilities\.css" layer\(tw\)/);
  const reset = uncommented(join(REPO, "packages/kit/base.css")).match(/@layer reset\s*\{([^{}]*\{[^{}]*\})*\s*\}/)?.[0] ?? "";
  expect([reset.includes("*{box-sizing:border-box;margin:0;padding:0}"), reset.includes("button{font:inherit;")]).toEqual([true, true]);
});

const FORMS = join(REPO, "ui/src/sheet/Forms.tsx");

test("the window's page posts no vault verb that makes, types, proves or voids the backup password, or spends or writes the device's slot: they are the sheet's (`wire/routes.rs`); the sheet's forms reach a page only through `link/Sheet.tsx`'s `import()`, which a phone alone runs", () => {
  // The page's entry and every plugin UI it loads (through `virtual:taji-plugins`, which no file resolves to).
  const plugins = readdirSync(join(REPO, "plugins")).flatMap((id) => files(join(REPO, "plugins", id, "ui")));
  const { seen } = closure([join(REPO, "ui/src/main.tsx"), ...plugins.filter((file) => !isTest(file))], true, [FORMS]);
  const VERB = /["'`](?:\/verb\/)?link\/vault\/(?:mint|unlock|unlock_device|prove|forget|rekey|enroll_device)["'`]/;
  expect(seen.size).toBeGreaterThan(100);
  // `packages/wire/wire.ts` names every route as a type and runs nothing.
  const typed = join(REPO, "packages/wire/wire.ts");
  expect([...seen].filter((file) => file !== typed && VERB.test(readFileSync(file, "utf8"))).map(at)).toEqual([]);
});

// While a sheet loads, WebKit's rendering lays out with styles a script's layout read then resolves anew: a ResizeObserver
// callback's read changed sizes just delivered, and the phone scenes' loop ended undelivered.
test("the phone's `import()` of the sheet's forms links no stylesheet the page's own import closure has not", () => {
  const sheets = (entry: string, skip: string[] = []) =>
    new Set([...closure([entry], false, skip).seen].flatMap((file) => imports(file, false).filter((spec) => spec.endsWith(".css")).map((spec) => at(resolveSpec(file, spec)))));
  const linked = sheets(join(REPO, "ui/src/app.tsx"), [FORMS]);
  expect([...sheets(FORMS)].filter((sheet) => !linked.has(sheet))).toEqual([]);
});

test("the sheet's forms are imported outside `ui/src/sheet/` by `link/Sheet.tsx` alone, and by `import()` alone", () => {
  const importers = ["ui/src", "plugins", "packages"]
    .flatMap((dir) => files(join(REPO, dir)))
    .filter((file) => !file.startsWith(join(REPO, "ui/src/sheet/")) && imports(file).some((spec) => spec.startsWith(".") && resolveSpec(file, spec) === FORMS));
  expect(importers.map(at)).toEqual(["ui/src/link/Sheet.tsx"]);
  expect(imports(importers[0]!, false).some((spec) => resolveSpec(importers[0]!, spec) === FORMS)).toBe(false);
});

test("every bun suite starts on the test clock, never the real one", () => {
  const suites = ["", "agent", "packages/kit", "packages/plugin", "packages/taji-ts", "plugins", "ui", "window"];
  const manifests = execFileSync("git", ["ls-files", "package.json", "*/package.json"], { cwd: REPO, encoding: "utf8" }).trim().split("\n");
  const scripted = manifests.filter((file) => /"test": "[^"]*bun test/.test(readFileSync(join(REPO, file), "utf8"))).map((file) => toPosix(dirname(file)));
  // The root's own suite is `make test`'s `bun test engine/crates/taji/scripts/`.
  expect(["", ...scripted].sort()).toEqual(suites);
  for (const dir of suites) expect(readFileSync(join(REPO, dir, "bunfig.toml"), "utf8")).toContain("kit/test/clock.ts".replace(dir === "packages/kit" ? "kit/" : "", ""));
});

test("every `cargo test` CI or a gate runs is on the test clock, which only nextest's setup script sets by itself", () => {
  const CARGO_TEST = /\bcargo test\b(?!.*--no-run)/;
  const lines = (text: string) => text.split("\n").filter((line) => !line.trimStart().startsWith("#"));
  for (const file of ["ci", "platforms", "release"]) {
    const { jobs } = Bun.YAML.parse(readFileSync(join(REPO, `.github/workflows/${file}.yml`), "utf8")) as { jobs: Record<string, { steps?: { run?: string }[] }> };
    for (const [name, { steps = [] }] of Object.entries(jobs)) {
      const runs = steps.map((step) => step.run ?? "");
      const [clock, test] = [runs.findIndex((run) => run.includes(".config/test_clock.sh")), runs.findIndex((run) => CARGO_TEST.test(run))];
      if (test >= 0) expect({ job: `${file}.${name}`, pinned: clock >= 0 && clock < test }).toEqual({ job: `${file}.${name}`, pinned: true });
    }
  }
  const scripts = execFileSync("git", ["ls-files", "*.sh"], { cwd: REPO, encoding: "utf8" }).trim().split("\n");
  const unpinned = scripts.filter((file) => {
    const text = lines(readFileSync(join(REPO, file), "utf8"));
    return text.some((line) => CARGO_TEST.test(line)) && !text.some((line) => /scripts\/boot\.sh|\.config\/test_clock\.sh/.test(line));
  });
  // The live legs read a vendor's own now; a plugin's python_gate.sh is sourced by the kernel's, which pins it.
  expect(unpinned).toEqual(["engine/crates/taji-open/scripts/vendor_live.sh", "plugins/edgar/scripts/python_gate.sh", "plugins/yahoo/scripts/python_gate.sh"]);
});

test("a job that restores a cache clears its tests' scratch before the heavy tests, which take a folder there as laid", () => {
  const cached = ["ci", "platforms"].flatMap((file) => {
    const { jobs } = Bun.YAML.parse(readFileSync(join(REPO, `.github/workflows/${file}.yml`), "utf8")) as { jobs: Record<string, { steps?: { run?: string; uses?: string }[] }> };
    return Object.entries(jobs).flatMap(([name, { steps = [] }]) => {
      const [restored, cleared, heavy] = [/rust-cache@/, /^rm -rf target\/tmp$/, /nextest run\b.*--profile heavy/].map((step) => steps.findIndex(({ run = "", uses = "" }) => step.test(uses) || step.test(run)));
      return restored >= 0 && heavy >= 0 ? [{ job: `${file}.${name}`, cleared: restored < cleared! && cleared! < heavy! }] : [];
    });
  });
  expect(cached).toEqual([
    { job: "ci.test-linux", cleared: true },
    { job: "platforms.test-macos", cleared: true },
  ]);
});

test("an exported state, store or home reaches no test nextest runs", () => {
  const dir = mkdtempSync(join(tmpdir(), "taji-nextest-"));
  try {
    const set = join(dir, "env");
    const mine = { TAJI_STATE_DIR: "/mine", TAJI_STORE_DIR: "/mine", TAJI_HOME: "/mine" };
    execFileSync("bash", [".config/test_clock.sh"], { cwd: REPO, env: { ...process.env, ...mine, NEXTEST_ENV: set } });
    expect(readFileSync(set, "utf8").split("\n")).toEqual(expect.arrayContaining(Object.keys(mine).map((name) => `${name}=`)));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a plugin's Python reads the kernel's clock, `taji.now()`, so a test's pin reaches it", () => {
  const sources = execFileSync("git", ["ls-files", "plugins/*.py", "docs/*.py", "ui/walk/frame/*.py"], { cwd: REPO, encoding: "utf8" }).trim().split("\n");
  // A plugin's `scripts/` are its gates and live walks, run beside a kernel and never by one.
  const programs = sources.filter((file) => !file.includes("/scripts/"));
  expect(programs).toContain("plugins/yahoo/src/yahoo.py");
  expect(programs.filter((file) => /\btime\.time(_ns)?\(|\bdatetime\.(now|utcnow|today)\(|\bdate\.today\(/.test(readFileSync(join(REPO, file), "utf8")))).toEqual([]);
});
