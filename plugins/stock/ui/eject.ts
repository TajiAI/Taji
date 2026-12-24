// A view as the TSX of a pane of its own, `ui/plugin.tsx` of a provisional plugin: its tree as JSX over the kit's parts, those the
// window draws it with, each param a `usePaneState`. The same props give the same text.
import { moves, pinnable } from "@taji/kit/state/rows";
import type * as Kit from "@taji/plugin/kit";
import { named, namedIn, nodesOf, setWords, stepOf, type ViewAction, type ViewBinding, type ViewLevel, type ViewNode, type ViewParam, type ViewProps, type ViewSource, type ViewSymbol } from "./spec";

const RESERVED = "break case catch class const continue debugger default delete do else enum export extends false finally for function if implements import in instanceof interface let new null package private protected public return static super switch this throw true try typeof var void while with yield await row undefined arguments eval definePlugin usePaneState textOf one".split(" ");

const json = (value: unknown) => JSON.stringify(value);
/** A name as code: `gap_pct` as `gapPct`, `taji-gex` as `tajiGex`; never a capital first, as every part's name has. */
const camel = (name: string) => name.replace(/[^A-Za-z0-9]+(\w?)/g, (_, next: string) => next.toUpperCase()).replace(/^[A-Z]/, (first) => first.toLowerCase()).replace(/^(?=\d|$)/, "read");
/** `value` as a literal, its fields' names bare where they can be and an absent one left out. */
const literal = (value: unknown): string =>
  Array.isArray(value)
    ? `[${value.map(literal).join(", ")}]`
    : value !== null && typeof value === "object"
      ? object(Object.entries(value).flatMap(([key, one]) => (one == null ? [] : [[key, literal(one)] as const])))
      : json(value);
// `__proto__: …` in a literal sets the prototype and no field.
const key = (name: string) => (name === "__proto__" ? '["__proto__"]' : /^[A-Za-z_]\w*$/.test(name) ? name : json(name));
const object = (fields: (readonly [string, string])[]) => (fields.length ? `{ ${fields.map(([name, code]) => (name === code && key(name) === name ? name : `${key(name)}: ${code}`)).join(", ")} }` : "{}");
/** A select's options, each with what its control calls it. */
const optionsOf = ({ options }: Extract<ViewParam, { type: "select" }>) => options.map(({ value, label }) => ({ value, label: label ?? value }));
/** An attribute: `true` by its name alone, a plain string quoted, else in braces. */
const attribute = (name: string, code: string) => (code === "true" ? name : /^"[^"\\&]*"$/.test(code) ? `${name}=${code}` : `${name}={${code}}`);
/** Words between tags. */
const text = (words: string) => (/^[^\s{}<>&](?:[^{}<>&\n]*[^\s{}<>&])?$/.test(words) ? words : `{${json(words)}}`);

const indent = (code: string, by = 2) => code.replace(/^(?=.)/gm, " ".repeat(by));

/** The pane's code as its tree is written: which params it reads and sets, and each distinct read as a constant. */
class Writer {
  readonly reads = new Map<string, { name: string; code: string }>();
  readonly read = new Set<string>();
  readonly set = new Set<string>();
  private readonly taken = new Set(RESERVED);
  private readonly names: Record<string, string>;
  private readonly params: Record<string, ViewParam>;
  private readonly view: ViewProps;
  /** The provider the pane is pinned to, null on Auto. */
  private readonly pin: string | null;
  /** What it imports of `@taji/plugin`. */
  readonly plugin = new Set(["definePlugin"]);
  /** The parts written. */
  readonly tags = new Set<keyof typeof Kit>();
  /** Whether what is being written stands on a row of an `Each`, and whether it used it. */
  private row = { in: false, used: false };

  constructor(view: ViewProps, pin: string | null) {
    this.view = view;
    this.pin = pin;
    const { params = {} } = view;
    this.params = params;
    this.names = Object.fromEntries(Object.keys(params).map((name) => [name, this.free(camel(name), (one) => [one, setter(one)])]));
  }

  /** `name`, numbered until each of its `also` is no other name's. */
  private free(name: string, also = (one: string) => [one]): string {
    for (let n = 1; ; n++) {
      const one = n === 1 ? name : `${name}${n}`;
      if (also(one).some((each) => this.taken.has(each))) continue;
      for (const each of also(one)) this.taken.add(each);
      return one;
    }
  }

  /** `<name attributes>children</name>`, a line a child, its own lines indented under it. */
  private tag(name: keyof typeof Kit, attributes: (readonly [string, string | null])[], children: string[] = []): string {
    this.tags.add(name);
    const open = [name, ...attributes.flatMap(([key, code]) => (code === null ? [] : [attribute(key, code)]))].join(" ");
    return children.length ? `<${open}>\n${indent(children.join("\n"))}\n</${name}>` : `<${open} />`;
  }

  private param(name: string): string {
    this.read.add(name);
    return this.names[name]!;
  }

  private setting(name: string): string {
    this.set.add(name);
    return setter(this.names[name]!);
  }

  /** The params as state, in the order named; one nothing draws or sets is left out. */
  states(): string[] {
    return Object.entries(this.params).flatMap(([name, param]) => {
      const [read, set] = [this.read.has(name), this.set.has(name)];
      if (!read && !set) return [];
      this.plugin.add("usePaneState");
      const kind = { number: "number", select: "string", toggle: "boolean", symbol: "string" }[param.type];
      return [`const [${read ? this.names[name] : ""}${set ? `, ${setter(this.names[name]!)}` : ""}] = usePaneState<${kind}>(${json(name)}, ${json(param.default)});`];
    });
  }

  /** A param in a sentence, as its control shows it. */
  private shown(name: string): string {
    const [param, code] = [this.params[name]!, this.param(name)];
    if (param.type === "toggle") return `${code} ? "on" : "off"`;
    if (param.type === "select" && param.options.some((option) => option.label)) return `${literal(optionsOf(param))}.find((one) => one.value === ${code})?.label ?? ${code}`;
    if (param.type !== "symbol") return code;
    this.plugin.add("textOf");
    return `textOf(${code})`;
  }

  /** A word with its params in it: `` `${days}:${iv}` ``. */
  private word(word: string, declared = named(word, this.params), say = (name: string) => this.param(name)): string {
    if (declared.length === 0) return json(word);
    let [out, at] = ["", 0];
    const plain = (piece: string) => piece.replace(/[\\`]|\$(?=\{)/g, "\\$&");
    for (const found of declared) {
      out += `${plain(word.slice(at, found.at))}\${${say(found.name)}}`;
      at = found.end;
    }
    return `\`${out}${plain(word.slice(at))}\``;
  }

  private words(words: Record<string, string>): string {
    return object(Object.entries(words).map(([key, word]) => [key, this.word(word)]));
  }

  source({ product, words: own = {} }: ViewSource): string {
    const words = this.pin !== null && pinnable(product) && !Object.hasOwn(own, "provider") ? { ...own, provider: this.pin } : own;
    const code = object([["product", json(product)], ...(Object.keys(words).length ? [["words", this.words(words)] as const] : [])]);
    const held = this.reads.get(code);
    if (held) return held.name;
    const name = this.free(camel(product.split(/[./]/).at(-1)!));
    this.reads.set(code, { name, code });
    return name;
  }

  private onRow(): string {
    this.row.used = true;
    return "row";
  }

  private binding({ product, words, column }: ViewBinding): string {
    return product ? `{ ...${this.source({ product, words })}, column: ${json(column)} }` : `{ ${this.onRow()}, column: ${json(column)} }`;
  }

  private cell(column: string): string {
    return `${this.onRow()}${/^[A-Za-z_]\w*$/.test(column) ? `.${column}` : `[${json(column)}]`}`;
  }

  private symbol(symbol: ViewSymbol): string {
    if (typeof symbol !== "string") return `String(${this.cell(symbol.column)})`;
    const name = symbol.slice(1);
    return symbol.startsWith("$") && Object.hasOwn(this.params, name) ? this.param(name) : json(symbol);
  }

  private action(action: ViewAction | null | undefined): string[] {
    if (!action) return [];
    if (action.type === "set_param") return [this.tag("Do", [["eid", json("view.set_param")], ["onClick", `() => ${this.setting(action.param)}(${json(action.value)})`]], [text(setWords(this.view, action.param, action.value))])];
    if (action.type === "ask_draft") return [this.tag("AskAgent", [["text", json(action.text)], ["row", this.row.in ? this.onRow() : null]])];
    const amount = (said: string | null | undefined) => (said == null ? null : this.word(said));
    const symbol = this.symbol(action.symbol);
    const act = action.type === "set_symbol" ? this.tag("Show", [["symbol", symbol]]) : this.tag("DraftOrder", [["symbol", symbol], ["side", json(action.side)], ["qty", amount(action.qty)], ["price", amount(action.price)]]);
    return [typeof action.symbol === "string" ? act : `{${this.cell(action.symbol.column)} != null && ${act}}`];
  }

  /** `code` with the act a press of it does beside it. */
  private acting(code: string, action: ViewAction | null | undefined): string {
    return action ? this.tag("Stack", [["gap", json("s")]], [code, ...this.action(action)]) : code;
  }

  node(node: ViewNode): string {
    const each = (children: ViewNode[]) => children.map((child) => this.node(child));
    const format = (one: string | null | undefined) => (one ? json(one) : null);
    switch (node.type) {
      case "stack":
        return this.tag("Stack", [["row", node.dir === "row" ? "true" : null]], each(node.children));
      case "grid":
        return this.tag("Grid", [["columns", node.columns == null ? null : json(node.columns)]], each(node.children));
      case "card":
        return this.tag("Card", [["title", format(node.title)]], [...each(node.children), ...this.action(node.action)]);
      case "section":
        return this.tag("Section", [["title", json(node.title)]], each(node.children));
      case "slider":
      case "number_input":
      case "segmented":
      case "switch":
      case "symbol_input":
        return this.control(node.type, node.param, node.label ?? node.param);
      case "text": {
        const figures = Object.entries(node.figures ?? {}).map(([name, { value, format: as }]) => `${key(name)}: ${object([["value", this.binding(value)], ...(as ? [["format", json(as)] as const] : [])])},`);
        return this.tag("Words", [["text", this.word(node.text, namedIn(node.text, this.params), (name) => this.shown(name))], ["figures", figures.length ? `{\n${indent(figures.join("\n"), 4)}\n  }` : null]]);
      }
      case "stat":
        return this.acting(this.tag("Figure", [["label", json(node.label)], ["value", this.binding(node.value)], ["format", format(node.format)], ["delta", node.delta ? this.binding(node.delta) : null], ["deltaFormat", format(node.delta_format)]]), node.action);
      case "tick":
        return this.acting(this.tag("Live", [["value", this.binding(node.value)], ["format", format(node.format)]]), node.action);
      case "table":
        return this.tag("Listing", [["of", this.source(node.source)], ["columns", literal(node.columns ?? [])], ["sort", node.sort ? literal({ id: node.sort.column, dir: node.sort.dir === "asc" ? 1 : -1 }) : null]]);
      case "payoff":
        return this.tag("Payoff", [["of", this.source(node.source)]]);
      case "smile":
        return this.tag("Smile", [["of", this.source(node.source)]]);
      case "surface":
        return this.tag("Smile", [["of", this.source(node.source)], ["tenors", "true"]]);
      case "paths":
        return this.tag("Lines", [["of", this.source(node.source)], ["columns", literal(node.columns)]]);
      case "histogram":
        return this.tag("Histogram", [["of", this.source(node.source)], ["column", json(node.column)]]);
      case "profile": {
        const over = (one: (ViewSource & object) | null | undefined) => {
          if (!one) return null;
          const { product, words, ...rest } = one;
          return `{ ...${this.source({ product, words })}, ${literal(rest).slice(2)}`;
        };
        return this.tag("Profile", [["of", this.source(node.source)], ["columns", literal(node.columns)], ["marks", over(node.marks)], ["line", over(node.line)]]);
      }
      case "levels":
        return this.tag("Levels", [["price", this.binding(node.price)], ["levels", this.levels(node.levels)]]);
      case "candles":
        return this.tag("Candles", [["of", this.source(node.source)], ["levels", node.levels?.length ? this.levels(node.levels) : null]]);
      case "repeat": {
        const [source, outer] = [this.source(node.source), this.row];
        this.row = { in: true, used: false };
        const inner = this.node(node.template);
        const head = this.row.used ? "(row)" : "()";
        this.row = outer;
        return this.tag("Each", [["of", source]], [`{${head} => (\n${indent(inner)}\n)}`]);
      }
    }
  }

  private levels(levels: ViewLevel[]): string {
    const each = levels.map(({ label, tone, value }) => object([["label", json(label)], ...(tone ? [["tone", json(tone)] as const] : []), ["value", this.binding(value)]]));
    return `[\n${indent(each.map((one) => `${one},`).join("\n"), 4)}\n  ]`;
  }

  private control(type: Extract<ViewNode, { param: string }>["type"], param: string, label: string): string {
    const [spec, value, set] = [this.params[param]!, this.param(param), this.setting(param)];
    const eid = json(`view.param.${param}`);
    if (spec.type === "select") return this.tag("Choice", [["label", json(label)], ["options", literal(optionsOf(spec))], ["value", value], ["onChange", set]]);
    if (spec.type === "symbol") return this.tag("SymbolInput", [["label", json(label)], ["value", value], ["eid", eid], ["onValueChange", set]]);
    if (spec.type === "toggle") return this.tag("Switch", [["eid", eid], ["label", json(label)], ["caption", "true"], ["on", value], ["onValueChange", set]]);
    const bound = (n: number | null | undefined) => (n == null ? null : json(n));
    return this.tag(type === "slider" ? "Slider" : "NumberInput", [["label", json(label)], ["value", value], ["min", bound(spec.min)], ["max", bound(spec.max)], ["step", type === "slider" ? json(stepOf(spec)) : bound(spec.step)], ["eid", eid], ["onCommit", set]]);
  }
}

const setter = (name: string) => `set${name[0]!.toUpperCase()}${name.slice(1)}`;

/** An id for the pane a view ejects as: its title's words, `view-spx-gamma`. */
export const viewId = ({ title }: ViewProps): string => ["view", ...(title ?? "").toLowerCase().match(/[a-z0-9]+/g) ?? []].join("-").slice(0, 32).replace(/-$/, "");

/** The label a manifest takes: 40 characters at most. */
export const labelOf = ({ title }: ViewProps): string => [...(title?.trim() || "View")].slice(0, 40).join("");

const drafts = (node: ViewNode) => "action" in node && node.action?.type === "stage_draft";

/** Whether the ejected pane needs `[ui] trades`: an act of it drafts an order. */
export const tradesOf = ({ root }: ViewProps): boolean => nodesOf(root).some(drafts);

/** The products a read's sums (`calc`) read, those of a sum in a bracket too: `quotes.last`, `bars[symbols=equity:SPY&calc=…].r`. */
function summed(calc = ""): string[] {
  const out: string[] = [];
  // A number, else a column or a product's column; a plugin's id may hold a `-` where a name and a column follow it.
  const word = /\d[\w.]*|([a-z_](?:[\w-]*(?=\.\w+[.[])|\w*)(?:\.\w+)*)(\[)?/gi;
  for (let found = word.exec(calc); found; found = word.exec(calc)) {
    const [, path = "", bracket] = found;
    if (!bracket) {
      if (path.includes(".")) out.push(path.slice(0, path.lastIndexOf(".")));
      continue;
    }
    let [at, from, deep] = [word.lastIndex, word.lastIndex, 1];
    out.push(path);
    for (; at < calc.length && deep > 0; at++) {
      if (calc[at] === "[") deep++;
      if (calc[at] === "]") deep--;
      if (deep > 1 || (deep === 1 && calc[at] !== "&")) continue;
      if (calc.startsWith("calc=", from)) out.push(...summed(calc.slice(from + 5, at)));
      from = at + 1;
    }
    // Past `].column`, whose name a minus may follow.
    word.lastIndex = at + calc.slice(at).match(/^\.?\w*/)![0].length;
  }
  return out;
}

/** The products the ejected pane asks for, `[grants] reads`; a `/read/` route (`options/payoff`) needs none. A part that follows a symbol's price
 *  streams its quote. */
export function readsOf({ root }: ViewProps): string[] {
  const products = nodesOf(root).flatMap((node) => {
    const reads = [
      ...("source" in node ? [node.source] : []),
      ...("value" in node ? [node.value] : []),
      ...(node.type === "stat" ? [node.delta] : []),
      ...(node.type === "profile" ? [node.marks, node.line] : []),
      ...(node.type === "text" ? Object.values(node.figures ?? {}).map((figure) => figure.value) : []),
      ...(node.type === "levels" ? [node.price] : []),
      ...("levels" in node ? (node.levels ?? []).map((level) => level.value) : []),
    ];
    const follows = reads.some((read) => read?.words?.symbols && (read.product?.includes("/") || moves(read)));
    return [...reads.flatMap((read) => [read?.product, ...summed(read?.words?.calc)]), ...(follows || drafts(node) ? ["quotes"] : [])];
  });
  return [...new Set(products)].filter((product) => product != null && !product.includes("/")).sort() as string[];
}

/** `pin`: the provider the view's pane is pinned to, null on Auto. */
export function ejectViewToTsx(props: ViewProps, id = viewId(props), pin: string | null = null): string {
  const writer = new Writer(props, pin);
  const tree = writer.node(props.root);
  const lines = [...writer.states(), ...[...writer.reads.values()].map(({ name, code }) => `const ${name} = ${code};`)];
  const view = `function View() {\n${lines.map((line) => `  ${line}\n`).join("")}  return (\n${indent(tree, 4)}\n  );\n}`;
  const pane = `export default definePlugin({\n  id: ${json(id)},\n  panes: [{ kind: ${json(`${id}.pane`)}, label: ${json(labelOf(props))}, Body: View }],\n});`;
  const from = (names: string[], module: string) => `import { ${names.sort().join(", ")} } from "${module}";`;
  const imports = [from([...writer.plugin], "@taji/plugin"), from([...writer.tags], "@taji/plugin/kit")];
  return `${[imports.join("\n"), view, pane].join("\n\n")}\n`;
}
