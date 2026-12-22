import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { SHORTCUTS, type Shortcut } from "@taji/kit/shell/shortcuts";
import { sources } from "./sources";

// The greppable rows of the UI's rules. A hit is `file:line: rule: text`; each exception names a hit by
// its file and a piece of its text, and why it stays.

type Hit = { file: string; line: number; rule: string; text: string };

/** liquikit's source and the Agent's assistant-ui kit are copied or generated, not ours. */
const foreign = (file: string) => file.startsWith("liquikit/") || file.startsWith("components/");

const lineAt = (src: string, at: number) => src.slice(0, at).split("\n").length;

/** The JSX tag whose opening holds the attribute at `at`: the nearest `<Name` before it outside `{…}`. */
function owner(src: string, at: number): string {
  let depth = 0;
  for (let i = at - 1; i >= 0; i--) {
    const c = src[i];
    if (c === "}") depth++;
    else if (c === "{") depth--;
    else if (depth === 0 && c === ">" && src[i - 1] !== "=") return "";
    else if (depth === 0 && c === "<") {
      const name = /^<([A-Za-z][\w.]*)/.exec(src.slice(i))?.[1];
      if (name) return name;
    }
  }
  return "";
}

/** A `title=` that reaches the DOM: on an element (`iframe` excepted: `title` is its accessible name), a Base UI part
 *  (`Menu.Item`) or a liquikit component, which spread it. Our own components' `title` is their prop (a heading), drawn
 *  where they render it, where it is checked in turn. */
export function titles(file: string, src: string): Hit[] {
  const liquikit = new Set([...src.matchAll(/import\s*\{([^}]*)\}\s*from\s*"[^"]*liquikit[^"]*"/g)].flatMap((m) => m[1]!.split(",").map((name) => name.trim().split(/\s+as\s+/).at(-1)!)));
  return [...src.matchAll(/\stitle=/g)].flatMap((m) => {
    const tag = owner(src, m.index!);
    const dom = (/^[a-z]/.test(tag) && tag !== "iframe") || tag.includes(".") || liquikit.has(tag);
    return dom ? [{ file, line: lineAt(src, m.index!), rule: "title", text: src.slice(m.index!).split("\n")[0]!.trim() }] : [];
  });
}

/** A dropdown trigger drawing `ChevronDown` (or a typed caret) where liquikit Select's ⇅ belongs. */
export function chevrons(file: string, src: string): Hit[] {
  return [...src.matchAll(/<(\w+\.)?Trigger\b[\s\S]*?(<\/\1?Trigger>|\/>)/g)].flatMap((m) =>
    /ChevronDown|[▾▼⌄]/.test(m[0]) ? [{ file, line: lineAt(src, m.index!), rule: "chevron", text: m[0].split("\n")[0]!.trim() }] : [],
  );
}

export function panels(file: string, src: string): Hit[] {
  return src.split("\n").flatMap((text, i) => (text.includes("glass-panel") ? [{ file, line: i + 1, rule: "glass-panel", text: text.trim() }] : []));
}

/** Every rule of a stylesheet, comments out, at the line its selector starts, with the at-rules it sits in. */
function rules(src: string) {
  const bare = src.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "));
  const out: { selector: string; full: string; body: string; line: number; within: string[] }[] = [];
  const open: { selector: string; at: number }[] = [];
  let from = 0;
  for (let i = 0; i < bare.length; i++) {
    if (bare[i] === "{") {
      open.push({ selector: bare.slice(from, i).split(/[;}]/).at(-1)!.trim(), at: i + 1 });
      from = i + 1;
    } else if (bare[i] === "}") {
      const was = open.pop();
      if (was) {
        let body = bare.slice(was.at, i);
        // a nested rule (`&:hover`) is read on its own; its parent's declarations are what is left
        for (let had = ""; had !== body; ) {
          had = body;
          body = body.replace(/[^{};]*\{[^{}]*\}/g, "");
        }
        if (!was.selector.startsWith("@"))
          out.push({
            selector: was.selector,
            // the selector with a nested rule's `&` read as its parent's
            full: [...open.map((o) => o.selector).filter((s) => !s.startsWith("@")), was.selector].reduce((outer, s) => s.replace(/&/g, `:is(${outer})`)),
            body: body.replace(/\s+/g, " ").trim(),
            line: lineAt(bare, was.at),
            within: open.map((o) => o.selector).filter((s) => s.startsWith("@")),
          });
      }
      from = i + 1;
    }
  }
  return out;
}

const declarations = (body: string) =>
  body
    .split(";")
    .map((d) => d.trim())
    .filter(Boolean)
    .flatMap((d) => {
      const colon = d.indexOf(":");
      return colon < 0 ? [] : [{ prop: d.slice(0, colon).trim(), value: d.slice(colon + 1).trim() }];
    });

/** A value with its `var(…)` calls out, so a token's fallback or a derived colour's alpha is not a literal. */
const unvarred = (value: string) => {
  let out = value;
  for (let was = ""; was !== out; ) {
    was = out;
    out = out.replace(/var\([^()]*\)/g, "");
  }
  return out.replace(/!important/g, "");
};

/** A drop shadow written out: a layer that is not inset and blurs. A rim or ring (`inset 0 0 0 1px var(--line)`, an
 *  unblurred spread) in a token's colour is a border drawn as a shadow, structural as a border is. */
const drops = (value: string) =>
  value.split(/,(?![^(]*\))/).some((layer) => {
    if (/\binset\b/.test(layer)) return false;
    const lengths = layer.match(/-?\d*\.?\d+(px)?\b/g) ?? [];
    return lengths.length >= 3 && parseFloat(lengths[2]!) !== 0;
  });

const SELECTED = /\[aria-(selected|current|pressed|checked)|\[data-(selected|on|active|checked|picked)|:checked|\.on\b|\.picked\b|\.selected\b/;
const DISABLED = /:disabled|\[aria-disabled|\[data-disabled|\.disabled\b/;
const COLOUR = /#[0-9a-f]{3,8}\b|\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(\s*[\d.]|\b(white|black)\b/i;

/** The CSS rows: `--accent-soft` as a selected fill, a disabled opacity but `.4` (`.5` on the chart's
 *  controls, `chart/`), and a font-size, colour (a data URI's excepted: it cannot read a token), radius (one derived off a token excepted), duration or shadow written as a literal. A custom property is a token's
 *  definition (a scope's override of one), so it is not a rule's literal. */
export function sheet(file: string, src: string): Hit[] {
  const hits: Hit[] = [];
  const hit = (line: number, rule: string, text: string) => hits.push({ file, line, rule, text });
  for (const { selector, body, line } of rules(src)) {
    for (const { prop, value } of declarations(body)) {
      if (prop.startsWith("--")) continue;
      const text = `${selector}{${prop}:${value}}`;
      const bare = unvarred(value);
      if (/^background/.test(prop) && value.includes("--accent-soft") && SELECTED.test(selector)) hit(line, "accent-soft", text);
      if (prop === "opacity" && DISABLED.test(selector.replace(/:not\([^)]*\)/g, "")) && !/^0?\.4$/.test(value) && !(/^0?\.5$/.test(value) && file.startsWith("chart/"))) hit(line, "disabled", text);
      if ((prop === "font-size" || prop === "font") && /\d(px|r?em|pt)\b/.test(bare.replace(/\/\S+/g, ""))) hit(line, "font-size", text);
      if (!/mask/.test(prop) && COLOUR.test(bare.replace(/url\([^)]*\)/g, ""))) hit(line, "colour", text);
      if (/radius$/.test(prop) && !/calc\(\s*var\(/.test(value) && /\d/.test(bare.replace(/\b50%|\b0\b/g, ""))) hit(line, "radius", text);
      if (/^(transition|animation)/.test(prop) && /(^|[\s,(])\d*\.?\d+m?s\b/.test(bare.replace(/(^|[\s,])0m?s\b/g, ""))) hit(line, "duration", text);
      if (/shadow$/.test(prop) && drops(bare)) hit(line, "shadow", text);
    }
  }
  return hits;
}

/** `tokens.css`'s `:root` custom properties, by name. */
export const tokensOf = (src: string) => new Map(declarations(rules(src).find((rule) => rule.selector === ":root")!.body).filter(({ prop }) => prop.startsWith("--")).map(({ prop, value }) => [prop, value]));

/** A value with each `var(--x)` read off `tokens` (its fallback where the token is not one). */
const resolved = (value: string, tokens: Map<string, string>): string => {
  let out = value;
  for (let was = ""; was !== out; ) {
    was = out;
    out = out.replace(/var\((--[\w-]+)\s*(?:,([^()]*))?\)/g, (_, name: string, fallback?: string) => tokens.get(name) ?? fallback ?? "");
  }
  return out;
};

/** A shadow that draws an edge: an unblurred layer offset or spread by a few px (a rim, ring, hairline or side mark). A
 *  drop (blurred), a lift or a fill by a huge spread is not one. */
const edged = (value: string) =>
  value.split(/,(?![^(]*\))/).some((layer) => {
    const lengths = (layer.replace(/\([^()]*(\([^()]*\))*[^()]*\)/g, "").replace(/#[0-9a-f]+/gi, "").match(/-?\d*\.?\d+[a-z%]*/g) ?? []).map((n) => ({ n: Math.abs(parseFloat(n)), px: /^-?\d*\.?\d+(px)?$/.test(n) }));
    if (lengths.length < 2 || !lengths.every((l) => l.px)) return false;
    const [x, y, blur = { n: 0 }, spread = { n: 0 }] = lengths;
    return blur.n === 0 && Math.max(x!.n, y!.n, spread.n) > 0 && Math.max(x!.n, y!.n, spread.n) <= 4;
  });

/** Each selector of a list, split at its top-level commas. */
const each = (selector: string) => {
  const out: string[] = [];
  let depth = 0;
  let from = 0;
  for (let i = 0; i < selector.length; i++) {
    if (selector[i] === "(") depth++;
    else if (selector[i] === ")") depth--;
    else if (selector[i] === "," && depth === 0) {
      out.push(selector.slice(from, i).trim());
      from = i + 1;
    }
  }
  return [...out, selector.slice(from).trim()];
};

/** The classes a selector draws on: its last compound holding one (an `:is()` list's too), `:not()` and `:has()` out. */
const subject = (selector: string) => {
  let bare = selector;
  for (let was = ""; was !== bare; ) {
    was = bare;
    bare = bare.replace(/:(not|has)\([^()]*\)/g, "");
  }
  const compounds = bare.split(/\s*[\s>~+]\s*(?![^(]*\))/).filter(Boolean);
  for (const compound of compounds.reverse()) {
    const classes = [...compound.matchAll(/\.((?:\\.|[\w-])+)/g)].map((m) => m[1]!);
    if (classes.length) return classes;
  }
  return [];
};

/** A state base.css's forced-colours block marks for every sheet (an outline in `Highlight`), or a focus it rings. */
const SHARED_STATE = /\[aria-(selected|pressed|current|checked|invalid)|\[data-(highlighted|checked|selected)|:focus/;

/** Forced colours (Windows High Contrast) drop every box-shadow: a rule drawing an edge or a state with one alone needs
 *  a forced-colours rule naming its class, in its own sheet or base.css's shared block, or a state that block marks. */
export function forced(file: string, src: string, tokens: Map<string, string>, shared: Set<string>): Hit[] {
  const all = rules(src);
  const named = new Set([...shared, ...all.filter((rule) => rule.within.some((at) => at.includes("forced-colors"))).flatMap((rule) => [...rule.full.matchAll(/\.((?:\\.|[\w-])+)/g)].map((m) => m[1]!))]);
  return all.flatMap(({ full, body, line, within }) => {
    if (within.some((at) => at.includes("forced-colors") || at.startsWith("@keyframes"))) return [];
    const decls = declarations(body);
    const shadow = decls.find(({ prop }) => prop === "box-shadow");
    if (!shadow || !edged(resolved(shadow.value, tokens))) return [];
    if (decls.some(({ prop, value }) => /^(border|outline)(-(top|right|bottom|left|width|style|color))*$/.test(prop) && !/^(none|0|0px)\b/.test(value))) return [];
    return each(full)
      .filter((one) => !SHARED_STATE.test(one) && !subject(one).some((name) => named.has(name)))
      .map((one) => ({ file, line, rule: "forced-colors", text: `${one}{box-shadow:${shadow.value}}` }));
  });
}

/** The classes base.css's forced-colours block names: they hold in every sheet. */
export const sharedOf = (base: string) => new Set(rules(base).filter((rule) => rule.within.some((at) => at.includes("forced-colors"))).flatMap((rule) => [...rule.full.matchAll(/\.((?:\\.|[\w-])+)/g)].map((m) => m[1]!)));

/** A rule on `:focus` or `:focus-visible` that sets `outline` to none or 0: the kit's focus outline (base.css) is the one
 *  ring, which a sheet may move (`outline-offset`) or lift, not remove. */
export function unfocused(file: string, src: string): Hit[] {
  return rules(src).flatMap(({ full, body, line }) =>
    /:focus(-visible)?\b/.test(full) && declarations(body).some(({ prop, value }) => /^outline(-style)?$/.test(prop) && /^(none|0|0px)\b/.test(value)) ? [{ file, line, rule: "focus", text: `${full}{outline:none}` }] : [],
  );
}

/** Code with its comments blanked, lines kept; a `'` opens no string, since JSX text spells "don't". */
function code(src: string): string {
  let out = "";
  for (let i = 0; i < src.length; ) {
    const c = src[i]!;
    if (c === '"' || c === "`") {
      let j = i + 1;
      while (j < src.length && src[j] !== c) j += src[j] === "\\" ? 2 : 1;
      out += src.slice(i, j + 1);
      i = j + 1;
    } else if (src.startsWith("//", i) && src[i - 1] !== ":") {
      const end = src.indexOf("\n", i);
      i = end < 0 ? src.length : end;
    } else if (src.startsWith("/*", i)) {
      const end = src.indexOf("*/", i + 2);
      const gone = src.slice(i, end < 0 ? src.length : end + 2);
      out += gone.replace(/[^\n]/g, " ");
      i += gone.length;
    } else out += src[i++];
  }
  return out;
}

/** A chord written outside the shortcut table (`packages/kit/shell/shortcuts.ts`): a modifier's glyph, or a `kbd`, key cell or
 *  hint prop holding literal text, since a hint reads its row. `keys.ts` keeps the glyph table `keyText` prints from,
 *  `keymap.ts` the stored form and the reserved chords. */
export function glyphs(file: string, src: string): Hit[] {
  if (file === "shell/shortcuts.ts" || file === "shell/keys.ts" || file === "shell/keymap.ts") return [];
  return code(src)
    .split("\n")
    .flatMap((text, i) => (/[⌘⌥⇧⌃↵⌫]|<kbd>[^{<]|className="(?:tb-)?kb">[^{<]|\b(?:hint|data-tip-keys)="/.test(text) ? [{ file, line: i + 1, rule: "glyph", text: text.trim() }] : []));
}

/** A motion `duration:` written as a number (`0` excepted: a held-still transition): it reads a `--dur-*` token through
 *  `durOf` (`packages/kit/shell/motion.ts`), as the stylesheets do. Springs have none, and a `delay` is a stagger. */
export function durations(file: string, src: string): Hit[] {
  return code(src)
    .split("\n")
    .flatMap((text, i) => (/\bduration:\s*(?!0(?![.\d]))\.?\d/.test(text) ? [{ file, line: i + 1, rule: "duration", text: text.trim() }] : []));
}

/** Whether the source at `at` starts a function literal: `function`, `async`, `x =>` or a parenthesised list then `=>`. */
function literal(src: string, at: number): boolean {
  const rest = src.slice(at).trimStart();
  if (/^(async\b|function\b|\w+\s*=>)/.test(rest)) return true;
  if (rest[0] !== "(") return false;
  let depth = 0;
  for (let i = 0; i < rest.length; i++) {
    if (rest[i] === "(") depth++;
    else if (rest[i] === ")" && --depth === 0) return /^\s*(:[^=,]*)?=>/.test(rest.slice(i + 1));
  }
  return false;
}

/** A `useSyncExternalStore` whose `subscribe` is a function literal: a new function each render, which React
 *  unsubscribes and subscribes again every time it renders. Hoist it to module scope, or `useCallback` it on its key. */
export function subscribes(file: string, src: string): Hit[] {
  const bare = code(src);
  return [...bare.matchAll(/\buseSyncExternalStore\(/g)].flatMap((m) =>
    literal(bare, m.index! + m[0].length) ? [{ file, line: lineAt(bare, m.index!), rule: "subscribe", text: bare.slice(m.index!).split("\n")[0]!.trim() }] : [],
  );
}

/** React's bare `lazy(`: even over a finished import it suspends, so the first open is blank for 300 ms; a late body is
 *  `late(() => import(…))` (`packages/plugin/late.ts`). */
export function lazies(file: string, src: string): Hit[] {
  const bare = code(src);
  if (!/\bfrom "react"/.test(bare)) return [];
  return [...bare.matchAll(/\blazy\s*(<|\()/g)].map((m) => ({ file, line: lineAt(bare, m.index!), rule: "lazy", text: bare.slice(m.index!).split("\n")[0]!.trim() }));
}

/** A `base.css` family button spelled as a class string (`"act act--danger"`), where `Act` (`packages/kit/ui/Act.tsx`) types its
 *  variant and `actClass` its class on a host that is not a button; or a retired alias of the family (`act-danger`,
 *  `act--sell`, `.primary`, `.secondary`) in a sheet. */
export function acts(file: string, src: string): Hit[] {
  if (file === "ui/Act.tsx") return [];
  if (file.endsWith(".css"))
    return rules(src).flatMap(({ selector, line }) => (/\.(act-danger|act--sell|primary|secondary)(?![\w-])/.test(selector) ? [{ file, line, rule: "act", text: selector }] : []));
  return code(src)
    .split("\n")
    .flatMap((text, i) =>
      /\bclass(Name)?=/.test(text) && [...text.matchAll(/"([^"]*)"|`([^`]*)`/g)].some((m) => /(?<=^|\s|\})act(-[\w-]+)?(?=$|\s|\$)/.test(m[1] ?? m[2]!)) ? [{ file, line: i + 1, rule: "act", text: text.trim() }] : [],
    );
}

/** A row whose hint is wrong: one no control hints though it is not `unhinted`, or one marked `unhinted` that a control
 *  hints. A hint is `SHORTCUTS.<id>`, `tipKeys("<id>"`, `keysOf("<id>"`, `keyLabel("<id>"` or `keys="<id>"` in a file that imports the table or `keymap`. */
export function unhinted(files: { file: string; src: string }[], rows: Record<string, Pick<Shortcut, "keys" | "unhinted">>): string[] {
  const users = files.filter(({ file, src }) => file !== "shell/shortcuts.ts" && /shell\/(?:shortcuts|keymap)"/.test(src)).map(({ src }) => code(src));
  const hinted = (id: string) => users.some((src) => new RegExp(`SHORTCUTS\\.${id}\\b|(?:tipKeys|keysOf|keyLabel)\\("${id}"|keys[=:] ?[^\\n]*?"${id}"`).test(src));
  return Object.entries(rows)
    .filter(([id, row]) => !row.unhinted !== hinted(id))
    .map(([id]) => id);
}

/** The one-word classes a window's sheet and a plugin's share on purpose: the kit's parts, and the frame a plugin places itself in. */
const SHARED_WORDS = ["act", "badge", "float", "grid", "pane", "pv", "rangebar", "select", "settings", "sheet", "trade"];

/** The one-word classes `src` names, a class of two or more words (`dm-cell`) none. */
const words = (selector: string) => [...selector.matchAll(/\.([a-z]+)(?![\w-])/g)].map((m) => m[1]!);

/** A window sheet's selector that starts at a one-word class a plugin's sheet names too, no longer class beside it: it
 *  styles the pane's element as well. */
export function loose(file: string, src: string, plugins: Set<string>): Hit[] {
  return rules(src).flatMap(({ full, line }) =>
    each(full)
      .filter((one) => {
        const first = one.replace(/\([^()]*\)/g, "").match(/^\s*[^\s>+~]+/)![0].replace(/\[[^\]]*\]/g, "");
        return !/\.[a-z]+-/.test(first) && words(first).some((word) => plugins.has(word) && !SHARED_WORDS.includes(word));
      })
      .map((one) => ({ file, line, rule: "loose", text: one })),
  );
}

/** Hits kept on purpose; each must still match a hit, so a cleared one is deleted with its fix. */
const EXCEPTIONS: { file: string; has: string; why: string }[] = [
  { file: "shell/compact.css", has: "font-size:max(16px,1em)", why: "iOS Safari zooms the page into a focused field under 16px" },
  { file: "shell/frame.css", has: ".tb-btn:disabled", why: "the toolbar's undo and redo dim to .5" },
  { file: "chart/ui/chart.css", has: "border-radius", why: "the legend's 3px, its status pill's and chips' 9px, the session spans' 4px radii are not tokens" },
  { file: "chart/ui/chart.css", has: ".pane-btns{transition", why: "the pane buttons' .4s fade" },
  { file: "chart/ui/alerts/alerts.css", has: ".ap-acts{box-shadow", why: "the row acts' fade over the row's words" },
  { file: "art/art.ts", has: "duration: 0.15", why: "the lit count's canvas tween, in no panel's open or close" },
  { file: "options/ui/strategy.css", has: ".ob-price:disabled", why: "the builder's read-only price at full ink" },
  { file: "late.ts", has: "lazy(() => (held ?", why: "`late` itself" },
  { file: "options/ui/Options.tsx", has: "lazy<ComponentType<ModeProps>>(", why: "built anew by each Try again, which one module-level `late` cannot be" },
  { file: "shell/shell.css", has: ".tb-item.pv[data-disabled]", why: "a version that did not compile dims by its ink, so its reason reads at --ink-2" },
];

function scan(): Hit[] {
  const hits: Hit[] = [];
  for (const [root, file] of sources()) {
    if (foreign(file) || /\.test\.tsx?$/.test(file)) continue;
    const src = () => readFileSync(join(root, file), "utf8");
    if (file.endsWith(".tsx")) hits.push(...titles(file, src()), ...chevrons(file, src()));
    if (/\.tsx?$/.test(file)) hits.push(...glyphs(file, src()), ...subscribes(file, src()), ...durations(file, src()), ...lazies(file, src()));
    if (/\.(tsx?|css)$/.test(file)) hits.push(...panels(file, src()), ...acts(file, src()));
    if (file.endsWith(".css") && !["tokens.css", "warm.css", "agent/kit.css"].includes(file)) hits.push(...sheet(file, src()));
  }
  return hits;
}

const matches = (hit: Hit, one: (typeof EXCEPTIONS)[number]) => hit.file === one.file && hit.text.includes(one.has);

test("every greppable row of ui.md § Parts holds, but its listed exceptions", () => {
  const hits = scan();
  const open = hits.filter((hit) => !EXCEPTIONS.some((one) => matches(hit, one))).map((hit) => `${hit.file}:${hit.line}: ${hit.rule}: ${hit.text}`);
  expect(open).toEqual([]);
});

test("no window sheet styles a pane's one-word class from its own root", () => {
  const sheets = sources().filter(([, file]) => file.endsWith(".css") && !foreign(file)).map(([root, file]) => ({ root, file, src: readFileSync(join(root, file), "utf8") }));
  const plugins = new Set(sheets.filter(({ file }) => /^[^/]+\/ui\//.test(file)).flatMap(({ src }) => rules(src).flatMap(({ full }) => words(full))));
  expect(plugins.has("ask")).toBe(true);
  const window = sheets.filter(({ root }) => root.endsWith("/ui/src/") || root.endsWith("\\ui\\src\\"));
  expect(window.length).toBeGreaterThan(0);
  expect(window.flatMap(({ file, src }) => loose(file, src, plugins)).map((hit) => `${hit.file}:${hit.line}: ${hit.text}`)).toEqual([]);
});

test("every exception still names a hit", () => {
  const hits = scan();
  expect(EXCEPTIONS.filter((one) => !hits.some((hit) => matches(hit, one))).map((one) => `${one.file}: ${one.has}`)).toEqual([]);
});

test("every edge or state a sheet draws with a box-shadow alone has a forced-colours rule", () => {
  const files = sources();
  const kit = (name: string) => {
    const [root, file] = files.find(([, file]) => file === name)!;
    return readFileSync(join(root, file), "utf8");
  };
  const tokens = tokensOf(kit("tokens.css"));
  const shared = sharedOf(kit("base.css"));
  const open = files
    .filter(([, file]) => file.endsWith(".css") && !foreign(file) && !["tokens.css", "warm.css", "agent/kit.css"].includes(file))
    .flatMap(([root, file]) => forced(file, readFileSync(join(root, file), "utf8"), tokens, shared))
    .map((hit) => `${hit.file}:${hit.line}: ${hit.text}`);
  expect(open).toEqual([]);
});

test("no sheet under @taji/plugin kills a focus outline", () => {
  const open = sources()
    .filter(([, file]) => file.endsWith(".css"))
    .flatMap(([root, file]) => (root.includes("/packages/plugin") ? unfocused(file, readFileSync(join(root, file), "utf8")) : []))
    .map((hit) => `${hit.file}:${hit.line}: ${hit.text}`);
  expect(open).toEqual([]);
});

// A :has() inside a :has() is invalid, so the browser drops the whole rule without a word.
test("no sheet nests a :has() inside a :has()", () => {
  const nested = sources()
    .filter(([, file]) => file.endsWith(".css"))
    .flatMap(([root, file]) => readFileSync(join(root, file), "utf8").split("\n").map((text, i) => ({ file, line: i + 1, text })))
    .filter(({ text }) => /:has\((?:[^()]|\([^()]*\))*:has\(/.test(text))
    .map((hit) => `${hit.file}:${hit.line}: ${hit.text}`);
  expect(nested).toEqual([]);
});

test("every row of the shortcut table is hinted by a control, or says no control runs it", () => {
  const files = sources()
    .filter(([, file]) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file))
    .map(([root, file]) => ({ file, src: readFileSync(join(root, file), "utf8") }));
  expect(unhinted(files, SHORTCUTS)).toEqual([]);
});

test("each check sees a planted violation", () => {
  expect(glyphs("x.tsx", `<Item hint="⌘ W">Close</Item>`).length).toBe(1);
  expect(glyphs("x.tsx", "const tip = `Zoom ${\"⌥\"}`;").length).toBe(1);
  expect(glyphs("x.tsx", `<kbd>⇧</kbd>`).length).toBe(1);
  expect(glyphs("x.tsx", `<kbd>Shift</kbd>+<kbd>Enter</kbd>\n<span className="kb">Ctrl W</span>\n<Item hint="Esc" />\n<b data-tip-keys="Esc" />\n<i>⌃ C</i>`).length).toBe(5);
  expect(glyphs("x.tsx", `<kbd>{chip}</kbd>\n<span className="kb">{keyText(SHORTCUTS.close.keys)}</span>\n<Item hint={SHORTCUTS.close.keys} />\n<i>→ Paper</i>`).length).toBe(0);
  expect(glyphs("x.tsx", `// ⌘W closes it\n/** ⇧T, the ticket */\n{/* ⌥↵ */}\n<a href="https://x">don't</a>`).length).toBe(0);
  expect(glyphs("shell/shortcuts.ts", `close: { keys: "⌘ W" }`).length).toBe(0);
  const table = { close: { keys: "⌘ W" }, flag: { keys: "⌥ ↵" }, f6: { keys: "F6", unhinted: true as const } };
  const via = (src: string) => unhinted([{ file: "x.tsx", src: `import { SHORTCUTS, type Shortcut } from "@taji/kit/shell/shortcuts";\n${src}` }], table);
  expect(via(`<b {...tipKeys("close")} />`)).toEqual(["flag"]);
  expect(via(`<b hint={SHORTCUTS.flag.keys} />\n// "close"`)).toEqual(["close"]);
  expect(unhinted([{ file: "x.tsx", src: `const close = "close";` }], table)).toEqual(["close", "flag"]);
  expect(via(`<b {...tipKeys("close")} /><b keys="flag" />\nconst id = "close"; SHORTCUTS.flagged;`)).toEqual([]);
  expect(via(`const id = "close"; SHORTCUTS.flagged;`)).toEqual(["close", "flag"]);
  expect(via(`<b {...tipKeys("close")} hint={SHORTCUTS.flag.keys} />{SHORTCUTS.f6.keys}`)).toEqual(["f6"]);
  expect(via(`{keyLabel("close")}<b keys={on ? "flag" : undefined} />`)).toEqual([]);
  expect(unhinted([{ file: "x.tsx", src: `import { keysOf } from "@taji/kit/shell/keymap";\n{keysOf("close")}` }], table)).toEqual(["flag"]);
  expect(subscribes("x.ts", `useSyncExternalStore((wake) => (on.add(wake), () => on.delete(wake)), now)`).length).toBe(1);
  expect(subscribes("x.ts", `useSyncExternalStore(\n    (wake: () => void) => {\n      on.add(wake);\n    },\n    now,\n  )`).length).toBe(1);
  expect(subscribes("x.ts", `useSyncExternalStore(wake => on.add(wake), now)`).length).toBe(1);
  expect(subscribes("x.ts", `useSyncExternalStore(function (wake) { return on(wake); }, now)`).length).toBe(1);
  expect(subscribes("x.ts", `useSyncExternalStore(listen, () => now, () => now)`).length).toBe(0);
  expect(subscribes("x.ts", `useSyncExternalStore(useCallback((wake) => on(wake), [key]), now)\n// useSyncExternalStore((wake) => 1, now)`).length).toBe(0);
  expect(durations("x.tsx", `<motion.i transition={{ duration: 1.2, delay: n * 0.2, repeat: Infinity }} />`).length).toBe(1);
  expect(durations("x.ts", `animate(0, 1, { duration: .15 })`).length).toBe(1);
  expect(durations("x.ts", `animate(0, 1, { duration: 0.15 })`).length).toBe(1);
  expect(durations("x.tsx", `transition={{ duration: still ? 0 : durOf("--dur-2") }}\n{ duration: 0, ease: "easeOut" }\n// duration: 1.4\n{ type: "spring", bounce: 0, visualDuration: 0.3 }`).length).toBe(0);
  const react = `import { lazy, Suspense } from "react";\n`;
  expect(lazies("x.tsx", `${react}const Page = lazy(page);\nconst Mode = lazy<Props>(() => mode());`).length).toBe(2);
  expect(lazies("x.tsx", `import * as React from "react";\nconst Page = React.lazy(page);`).length).toBe(1);
  expect(lazies("x.tsx", `import { late } from "@taji/plugin";\nconst Page = late(page); // not lazy(\n<img loading="lazy" />`).length).toBe(0);
  expect(titles("x.tsx", `<button aria-label="Close" title="Close" />`).length).toBe(1);
  expect(titles("x.tsx", `<Menu.Item disabled title={WHY}>x</Menu.Item>`).length).toBe(1);
  expect(titles("x.tsx", `import { Button } from "../liquikit/button";\n<Button title="Go" />`).length).toBe(1);
  expect(titles("x.tsx", `<Section title="Key stats" eid="x">{rows.map((r) => <i key={r} />)}</Section>`).length).toBe(0);
  expect(titles("x.tsx", `<iframe title="Echo" />`).length).toBe(0);
  expect(chevrons("x.tsx", `<Menu.Trigger className="select">Day <ChevronDown size={16} /></Menu.Trigger>`).length).toBe(1);
  expect(chevrons("x.tsx", `<button aria-expanded={open}><ChevronDown size={16} /></button>`).length).toBe(0);
  expect(panels("x.tsx", `<div className="glass-panel menu">`).length).toBe(1);
  expect(acts("x.tsx", `<button type="button" className="act act--danger" onClick={go}>`).length).toBe(1);
  expect(acts("x.tsx", `<button className={danger ? "vr-act act-danger" : "vr-act"} />\n<a className={\`act \${side}\`} />`).length).toBe(2);
  expect(acts("x.tsx", `<Act variant="danger" className="vr-act" onClick={act}>\n<a className={actClass("safe", "fl-sec")} data-act="go" />\nconst act = "act";\n<li className="sd-mcp-act" data-eid={\`side.mcp.act.\${seq}\`}>`).length).toBe(0);
  expect(acts("x.css", `.tb-alert__actions :is(.act--danger,.act--sell){--lit:var(--down-ink)}\n:is(.act,.primary){height:28px}`).length).toBe(2);
  expect(acts("x.css", `.act--danger{--lit:var(--down)}\n.primary-row{color:var(--ink)}`).length).toBe(0);
  const css = (rule: string) => sheet("x.css", rule).map((hit) => hit.rule);
  expect(css(`.row[aria-selected="true"]{background:var(--accent-soft)}`)).toEqual(["accent-soft"]);
  expect(css(`.act:disabled{opacity:.3}`)).toEqual(["disabled"]);
  expect(css(`.act:disabled{opacity:.4}`)).toEqual([]);
  expect(sheet("chart/x.css", `.ctx[aria-disabled="true"]{opacity:.5}`)).toEqual([]);
  expect(css(`.t{font-size:13px}`)).toEqual(["font-size"]);
  expect(css(`.t{font:italic 400 22px/1 var(--serif)}`)).toEqual(["font-size"]);
  expect(css(`.t{font:var(--fs-micro)/16px var(--mono)}`)).toEqual([]);
  expect(css(`.t{color:#fff}`)).toEqual(["colour"]);
  expect(css(`.t{background:rgb(0 0 0 / 30%)}`)).toEqual(["colour"]);
  expect(css(`.t{background:rgb(from var(--side) r g b/7%)}`)).toEqual([]);
  expect(css(`.t{border-radius:8px}`)).toEqual(["radius"]);
  expect(css(`.t{border-radius:50%}`)).toEqual([]);
  expect(css(`.t{border-radius:calc(var(--r-card) - 1px)}`)).toEqual([]);
  expect(css(`.t{transition:opacity 120ms}`)).toEqual(["duration"]);
  expect(css(`.t{transition:opacity var(--dur-1)}`)).toEqual([]);
  expect(css(`.t{box-shadow:0 4px 10px var(--line)}`)).toEqual(["shadow"]);
  expect(css(`.t{box-shadow:inset 2px 0 0 var(--ink-3),0 0 0 2px var(--surface-1)}`)).toEqual([]);
  expect(css(`.t:not(:disabled){opacity:1}`)).toEqual([]);
  expect(css(`.t{box-shadow:var(--rim-well)}`)).toEqual([]);
  expect(css(`.t{--x:#fff;mask:linear-gradient(#000 0 0)}`)).toEqual([]);
  expect(css(`.t{cursor:url("data:image/svg+xml,%3Csvg stroke='white'/%3E") 3 3,default}`)).toEqual([]);
  expect(unfocused("x.css", `.tile:focus,\n.tile:focus-visible{outline:none;box-shadow:inset 0 0 0 1px var(--focus)}`).length).toBe(1);
  expect(unfocused("x.css", `.in:focus-visible{outline:0}`).length).toBe(1);
  expect(unfocused("x.css", `.tile:focus-visible{z-index:1;outline-offset:-1px}\n.in{outline:none}\n@media (forced-colors:active){.tile:focus{outline:1px solid Highlight}}`).length).toBe(0);
  const tokens = new Map([["--rim", "inset 0 1px 0 rgb(255 255 255 / 10%), inset 0 0 0 1px #2a2b2e"], ["--drop", "0 2px 4px rgb(0 0 0 / 40%)"]]);
  const fc = (src: string, shared: string[] = []) => forced("x.css", src, tokens, new Set(shared)).length;
  expect(fc(`.well{box-shadow:var(--rim)}`)).toBe(1);
  expect(fc(`.tabs{box-shadow:inset 0 -2px 0 var(--x)}`)).toBe(1);
  expect(fc(`.a{.b{&:hover{box-shadow:var(--rim)}}}@media (forced-colors:active){.b{outline:1px solid CanvasText}}`)).toBe(0);
  expect(fc(`.well{box-shadow:var(--rim)}@media (forced-colors:active){.well{outline:1px solid CanvasText}}`)).toBe(0);
  expect(fc(`.well,.other{box-shadow:var(--rim)}@media (forced-colors:active){.well{outline:1px solid CanvasText}}`)).toBe(1);
  expect(fc(`.pane .well:not(.x){box-shadow:var(--rim)}`, ["well"])).toBe(0);
  expect(fc(`.tab[aria-selected="true"]{box-shadow:inset 0 -2px 0 var(--x)}`)).toBe(0);
  expect(fc(`.in:focus-visible{box-shadow:var(--rim)}`)).toBe(0);
  expect(fc(`.well{border:1px solid var(--line);box-shadow:var(--rim)}`)).toBe(0);
  expect(fc(`.menu{box-shadow:var(--drop)}`)).toBe(0);
  expect(fc(`.foot{box-shadow:0 100vmax 0 100vmax var(--x)}`)).toBe(0);
});
