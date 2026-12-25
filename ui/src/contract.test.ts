import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { toPosix } from "./sources";

const SRC = import.meta.dir;
const PLUGIN = join(import.meta.dir, "../../packages/plugin");
/** Each plugin's UI is a source of the window. */
const PLUGINS = readdirSync(join(import.meta.dir, "../../plugins"))
  .map((id) => join(import.meta.dir, "../../plugins", id, "ui"))
  .filter(existsSync);
/** The fake kernel and its scenes are the visual contract: they speak the wire's words too. */
const MOCK = join(import.meta.dir, "../mock/app");
/** The package's test entry holds the fake kernel's builders. */
const FAKE = "../../packages/plugin/test/";

const PRODUCTS = ["bars", "quotes", "chains", "trades", "depth", "corporate_actions", "news", "screener", "fundamentals", "earnings", "search", "statistics", "imbalance", "status", "instrument", "details"];

const CHART_BARS = /\$\{[^}]*\}\/bars\b|chart(\/\d+)?\/bars\b/;
// Words of surfaces the wire no longer has, split so `legacy_words.rs` does not read this file as using them.
const CHAINS_ID = new RegExp(["option", "chains"].join("_"));
const SSE = new RegExp(["Event", "Source"].join(""));
const QUOTE_DECODER = new RegExp(["quote", "FromJson"].join(""));
const SINGULAR_SYMBOL = /get\/[^\s"'`]*[?&]symbol=/;

/**
 * Each read path and the one module that may build it (the routes table atop
 * `engine/crates/taji/src/wire/mod.rs`); the last flag is whether the fake
 * kernel is bound too (it answers every product's read, so not for those).
 */
const OWNED: [RegExp, string, boolean][] = [
  // The chart's bars node is gone: no module may build it.
  [CHART_BARS, "", true],
  [new RegExp(`get/(${PRODUCTS.join("|")})\\b`), "../../packages/plugin/state/data.ts", false],
  [CHAINS_ID, "", true],
  [SSE, "", true],
  [QUOTE_DECODER, "", true],
  [SINGULAR_SYMBOL, "", true],
];
/** Paths that name a node without reading it, each with why. */
const NAMED: [string, string][] = [
  // The frame path Refresh invalidates.
  ["../../plugins/screener/ui/query.ts", "export const readOf = (query: string) => `get/screener?${query}`;"],
  // A watchlist mention's URI: `mentionText` reads it as the agent gets the node, raw.
  ["agent/composer.tsx", "`get/details?${symbolsWord(one.symbol)}`"],
];

const sources = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return sources(path);
    return /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [path] : [];
  });

/** `line` without its comment: a line comment, a doc comment's line, a trailing `// …`. */
const code = (line: string) => (/^\s*(\/\/|\/?\*)/.test(line) ? "" : line.replace(/\s\/\/\s.*$/, ""));

test("no module builds a chart bars read or a deleted word, and data product reads are built only in state/data.ts", () => {
  const offenders: string[] = [];
  for (const dir of [SRC, PLUGIN, MOCK, ...PLUGINS]) {
    for (const path of sources(dir)) {
      const file = toPosix(relative(SRC, path));
      readFileSync(path, "utf8")
        .split("\n")
        .forEach((line, i) => {
          for (const [pattern, owner, mock] of OWNED) {
            if ((dir === MOCK || file.startsWith(FAKE)) && !mock) continue;
            if (file === owner || NAMED.some(([at, words]) => at === file && line.includes(words)) || !pattern.test(code(line))) continue;
            offenders.push(`${file}:${i + 1}: ${line.trim()}`);
          }
        });
    }
  }
  expect(offenders).toEqual([]);
});

const ROOT = join(import.meta.dir, "../..");

/** `a[/b]/{c,d}` as `a/c`, `a/d`, `a/b/c` and `a/b/d`: `routes.rs`'s `expanded`. */
const expanded = (span: string): string[] => {
  const opt = span.match(/^([^[]*)\[([^\]]*)\](.*)$/);
  if (opt) return [...expanded(opt[1] + opt[3]), ...expanded(opt[1] + opt[2] + opt[3])];
  const alt = span.match(/^([^{]*)\{([^}]*)\}(.*)$/);
  if (alt) return alt[2].split(",").flatMap((word) => expanded(alt[1] + word + alt[3]));
  return [span];
};

/**
 * `METHOD /path` per catalog row: the route cells of the `//!` header table of `wire/mod.rs` (`routes.rs`'s `documented`), then
 * each plugin's verbs and products. A `<…>` segment binds any one segment. A catch-all (`<path>`, a trailing `…`)
 * binds nothing: it would bind every read.
 */
const CATALOG: string[] = [
  ...readFileSync(join(ROOT, "engine/crates/taji/src/wire/mod.rs"), "utf8")
    .split("\n")
    .filter((line) => line.startsWith("//! | `"))
    .map((line) => line.slice("//! ".length))
    .flatMap((line) => line.slice(2).split(" | ")[0].split("`").filter((_, i) => i % 2 === 1))
    .flatMap((span) => {
      const at = span.indexOf(" ");
      const method = span.slice(0, at);
      if ((method !== "GET" && method !== "POST") || span[at + 1] !== "/") return [];
      const path = method === "GET" ? span.slice(at + 1).split("?")[0].replace(/\[$/, "") : span.slice(at + 1);
      return expanded(path).map((route) => `${method} ${route}`);
    }),
  ...readdirSync(join(ROOT, "plugins"))
    .map((id) => join(ROOT, "plugins", id, "taji-plugin.toml"))
    .filter(existsSync)
    .flatMap((path) => {
      const m = Bun.TOML.parse(readFileSync(path, "utf8")) as { id: string; kernel?: { verbs?: { route: string }[] }; products?: { name: string }[] };
      return [
        ...(m.kernel?.verbs ?? []).map((v) => `POST /verb/${v.route.replace(/\{[^}]*\}/g, "<x>")}`),
        ...(m.products ?? []).map((p) => `GET /get/${m.id}.${p.name}`),
      ];
    }),
].filter((row) => !/\/(<path>|…)$/.test(row));

/**
 * The calls that hand a literal path to `read` (also `useNode`'s) or `verb` (also `verbOnLeave`'s, `act`'s where the
 * file imports it, and a `{path, body}` post's).
 */
const CALLS = /(?<![\w.$])(read|useNode|verb|verbOnLeave|act)(?:<[^>()]*>)?\(\s*(["'`])|(?<![\w.$])(path): (["'`])/g;
const IMPORTS_ACT = /import \{[^}]*\bact\b(?! as)[^}]*\} from/;

/** A route `wire.ts` sends `path` to, query cut. */
const routeOf = (call: string, path: string): string => {
  const bare = path.split("?")[0];
  if (call !== "read" && call !== "useNode") return `POST /verb/${bare}`;
  return bare === "" || bare === "held" ? `GET /${bare}` : `GET /read/${bare}`;
};

/** Whether `row` binds the segments `asked`: a `*` (an erased `${…}`) is one or more segments, a `<…>` any one. */
const binds = (asked: string[], row: string[]): boolean => {
  if (asked.length === 0 || row.length === 0) return asked.length === row.length;
  const [seg, ...rest] = asked;
  if (seg === "*") return row.some((_, i) => binds(rest, row.slice(i + 1)));
  const glob = new RegExp(`^${seg.replace(/[.+?^$()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
  return (glob.test(row[0]) || /^<.*>$/.test(row[0])) && binds(rest, row.slice(1));
};

/** The literal at `from` (just past its quote), each `${…}` written `*`, and the index past its closing quote. */
const literal = (text: string, from: number, quote: string): [string, number] => {
  let out = "";
  for (let i = from, depth = 0; i < text.length; i++) {
    const c = text[i];
    if (depth > 0) {
      if (c === "{") depth++;
      if (c === "}") depth--;
      continue;
    }
    if (c === "\\") {
      out += text[++i];
      continue;
    }
    if (c === quote) return [out, i + 1];
    if (quote === "`" && c === "$" && text[i + 1] === "{") {
      out += "*";
      depth = 1;
      i++;
      continue;
    }
    out += c;
  }
  return [out, text.length];
};

/** Paths the window sends that no catalog row binds, each with why. */
const UNBOUND: [string, string][] = [["GET /read/update", "the node is served (`Tree::read` \"update\", the root's `update`) but `wire/mod.rs`'s header has no row for it yet"]];

test("every path the window reads or posts binds a catalog row", () => {
  const offenders: string[] = [];
  const seen = new Set<string>();
  let count = 0;
  for (const dir of [SRC, PLUGIN, ...PLUGINS]) {
    for (const path of sources(dir)) {
      const text = readFileSync(path, "utf8").split("\n").map(code).join("\n");
      for (const match of text.matchAll(CALLS)) {
        const call = match[1] ?? match[3];
        const [said, end] = literal(text, match.index + match[0].length, match[2] ?? match[4]);
        if (call === "act" && !IMPORTS_ACT.test(text)) continue;
        if (call === "path" && !/^,\s*body\b/.test(text.slice(end))) continue;
        const asked = routeOf(call, said);
        const where = `${relative(ROOT, path)}:${text.slice(0, match.index).split("\n").length}`;
        count++;
        if (CATALOG.some((row) => binds(asked.split("/"), row.split("/")))) continue;
        seen.add(asked);
        if (!UNBOUND.some(([route]) => route === asked)) offenders.push(`${where}: ${asked}`);
      }
    }
  }
  expect(count).toBeGreaterThan(150);
  expect(offenders).toEqual([]);
  expect(UNBOUND.filter(([route]) => !seen.has(route)).map(([route]) => `${route} binds now: drop it from UNBOUND`)).toEqual([]);
});

/** Where the page reaches the kernel other than `packages/plugin/state/`, each with why. */
const RAW: [string, string][] = [
  ["ui/src/enter.ts", "the window's nonce buys its token beside the app's code, which holds `packages/plugin/state/` (`boot`, the link sheet's); `/app/token` is tokenless"],
  ["ui/src/remote/passkey.ts", "the phone's pair and unlock ask before it holds a token, so they send none (`remote/pair*`, `remote/challenge` and `/app/token` are tokenless)"],
  ["ui/src/agent/voice.ts", "`/ws/voice` is a billed provider session that ends with its socket, so it never reconnects, and its client `audio` is binary: `openSocket` does neither"],
];

test("only packages/plugin/state/ fetches or opens a socket", () => {
  const STATE = join(PLUGIN, "state");
  const offenders = [SRC, PLUGIN, ...PLUGINS].flatMap((dir) =>
    sources(dir)
      .filter((path) => !path.startsWith(STATE))
      .flatMap((path) =>
        readFileSync(path, "utf8")
          .split("\n")
          .flatMap((line, i) => (/\bfetch\(|new WebSocket\(/.test(code(line)) ? [`${toPosix(relative(ROOT, path))}:${i + 1}`] : [])),
      ),
  );
  expect(offenders.filter((at) => !RAW.some(([path]) => at.startsWith(`${path}:`)))).toEqual([]);
});

/** The IPC channels `window/src` answers: what only the window does, never the kernel's to serve. */
const WINDOW_ONLY: [string, string][] = [
  ["cue.refused", "a sound on the user's machine"],
  ["haptic", "the trackpad's tap, macOS only"],
  ["agent.open", "a native window, the Agent's"],
  ["agent.close", "that window closed, or docked back"],
  ["agent.docks", "the main page says where it can take the Agent"],
  ["agent.canDock", "the Agent's window asks where it can dock"],
  ["agent.ask", "the main page hands a left-bar ask to the Agent's window"],
  ["agent.asked", "the Agent's window takes the ask held for it"],
  ["monitor.open", "a native window, a pane's mini-monitor"],
  ["monitor.setOnTop", "that window kept above the others, or let under them"],
  ["sheet.open", "the native sheet over the page, where secrets are typed"],
  ["sheet.place", "the sheet's rectangle over the page"],
  ["sheet.ready", "the sheet says it has drawn"],
  ["sheet.close", "the sheet closed"],
  ["sheet.agent", "the sheet asks the Agent out into its own window"],
  ["front", "the sheet brings the native window forward from the browser"],
  ["quit", "stop the kernel and close the window"],
  ["recover", "reopen the page on a fresh nonce after it threw while drawing"],
  ["frames.stop", "kill a hung plugin's frames process, which only the window's main can"],
  ["snapshot.png", "pixels of the drawn page; the agent's are `GET /read/ui/capture`"],
  ["snapshot.awake", "the window's page paints while hidden, for that read"],
];

test("window/src answers only the WINDOW_ONLY channels", () => {
  const WINDOW = join(ROOT, "window/src");
  const channels = sources(WINDOW).flatMap((path) => [...readFileSync(path, "utf8").matchAll(/ipcMain\.(?:handle|on|once|handleOnce)\(\s*["'`]([^"'`]+)/g)].map((m) => m[1]));
  expect(channels.sort()).toEqual(WINDOW_ONLY.map(([channel]) => channel).sort());
});
