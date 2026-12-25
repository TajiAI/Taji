import { afterAll, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { relaySkill } from "./skill";

const made: string[] = [];
afterAll(() => made.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

/** A home whose Taji home laid `digest` and whose Claude Code copy says `said`, its digest `stamped` (none when null). */
function home(digest: string | null, said: string | null, stamped: string | null = null): string {
  const at = mkdtempSync(join(tmpdir(), "taji-skill-"));
  made.push(at);
  const taji = join(at, ".taji");
  mkdirSync(join(taji, "skills", "taji", "references"), { recursive: true });
  writeFileSync(join(taji, "skills", "taji", "SKILL.md"), "current");
  writeFileSync(join(taji, "skills", "taji", "references", "data.md"), "data");
  if (digest !== null) writeFileSync(join(taji, "digest"), digest);
  if (said !== null) {
    const copy = join(at, ".claude", "skills", "taji");
    mkdirSync(copy, { recursive: true });
    writeFileSync(join(copy, "SKILL.md"), said);
    writeFileSync(join(copy, "gone.md"), "an older install's file");
    if (stamped !== null) writeFileSync(join(copy, "digest"), stamped);
  }
  return at;
}

const copy = (at: string, file: string) => join(at, ".claude", "skills", "taji", file);

test("a copy laid from another digest is laid again, whole, and stamped", () => {
  for (const stamped of [null, "old"]) {
    const at = home("new", "stale", stamped);
    expect(relaySkill({}, at)).toBe(true);
    expect(readFileSync(copy(at, "SKILL.md"), "utf8")).toBe("current");
    expect(readFileSync(copy(at, "references/data.md"), "utf8")).toBe("data");
    expect(existsSync(copy(at, "gone.md"))).toBe(false);
    expect(readFileSync(copy(at, "digest"), "utf8")).toBe("new");
    expect(relaySkill({}, at)).toBe(false);
  }
});

test("the shared ~/.agents copy is laid again beside Claude Code's, and only where it exists", () => {
  const at = home("new", "stale", "old");
  const shared = join(at, ".agents", "skills", "taji");
  mkdirSync(shared, { recursive: true });
  writeFileSync(join(shared, "SKILL.md"), "stale");
  writeFileSync(join(shared, "gone.md"), "an older install's file");
  expect(relaySkill({}, at)).toBe(true);
  expect(readFileSync(join(shared, "SKILL.md"), "utf8")).toBe("current");
  expect(readFileSync(join(shared, "references/data.md"), "utf8")).toBe("data");
  expect(existsSync(join(shared, "gone.md"))).toBe(false);
  expect(readFileSync(join(shared, "digest"), "utf8")).toBe("new");
  expect(relaySkill({}, at)).toBe(false);

  const only = home("new", null);
  mkdirSync(join(only, ".agents", "skills", "taji"), { recursive: true });
  writeFileSync(join(only, ".agents", "skills", "taji", "SKILL.md"), "stale");
  expect(relaySkill({}, only)).toBe(true);
  expect(readFileSync(join(only, ".agents", "skills", "taji", "SKILL.md"), "utf8")).toBe("current");
  expect(existsSync(join(only, ".claude"))).toBe(false);
});

test("a copy of the home's digest, no copy, or no home digest lays nothing", () => {
  const current = home("new", "kept", "new");
  expect(relaySkill({}, current)).toBe(false);
  expect(readFileSync(copy(current, "SKILL.md"), "utf8")).toBe("kept");

  const none = home("new", null);
  expect(relaySkill({}, none)).toBe(false);
  expect(existsSync(join(none, ".claude"))).toBe(false);

  const dev = home(null, "kept");
  expect(relaySkill({}, dev)).toBe(false);
  expect(readFileSync(copy(dev, "SKILL.md"), "utf8")).toBe("kept");
});

test("TAJI_HOME names the Taji home", () => {
  const at = home("new", "stale");
  expect(relaySkill({ TAJI_HOME: join(at, "elsewhere") }, at)).toBe(false);
  expect(relaySkill({ TAJI_HOME: join(at, ".taji") }, at)).toBe(true);
});

// The skill loads whole into a session's context: about 5,000 tokens at most.
test("SKILL.md stays within 20,000 bytes", () => {
  expect(readFileSync(join(import.meta.dir, "../../skills/taji/SKILL.md")).byteLength).toBeLessThanOrEqual(20_000);
});

// `engine/crates/taji/src/resources.rs` (`lay_plugins_into`) writes `references/plugins.md` on install.
const GENERATED_REFERENCE = "plugins.md";

test("SKILL.md names every file in references/ and no missing reference", () => {
  const skillDir = join(import.meta.dir, "../../skills/taji");
  const skill = readFileSync(join(skillDir, "SKILL.md"), "utf8");
  const onDisk = readdirSync(join(skillDir, "references")).sort();
  const named = [...new Set([...skill.matchAll(/references\/([A-Za-z0-9_.-]+)/g)].map((m) => m[1]))]
    .filter((file) => file !== GENERATED_REFERENCE)
    .sort();

  expect(named).toEqual(onDisk);
});

const SKILL_DIR = join(import.meta.dir, "../../skills/taji");
const skillText = () => readFileSync(join(SKILL_DIR, "SKILL.md"), "utf8");

// `plugins/<id>` is a route's or a frame's path (`verb/plugins/<id>/write`), never the repository's `plugins/`.
test("the skill names no repository path and no field no read serves", () => {
  const files = ["SKILL.md", ...readdirSync(join(SKILL_DIR, "references")).map((f) => `references/${f}`)].filter(
    (file) => file !== `references/${GENERATED_REFERENCE}`,
  );
  for (const file of files) {
    expect(readFileSync(join(SKILL_DIR, file), "utf8")).not.toMatch(/docs\/|plugins\/(?!<id>)|bars\.extent/);
  }
});

test("the skill states one untrusted-data rule, the order rules and the Auto clause", () => {
  const skill = skillText();
  expect(skill.match(/untrusted/gi)).toHaveLength(1);
  expect(skill).toMatch(/untrusted[^\n]*(headline|filing)/i);
  expect(skill).toMatch(/`pending`[^\n]*never[^\n]*(went through|placed again)/i);
  expect(skill).toMatch(/cancel[^\n]*final state[^\n]*filled/i);
  expect(skill).toMatch(/opens in Auto[^\n]*approvals/i);
  expect(skill).toMatch(/opens in Auto[^\n]*every link act/i);
  expect(skill).toMatch(/AgentPaneKind/);
  expect(skill).toMatch(/source checkout[^\n]*cli\.ts/);
});

// An agent cannot open the types a pane is checked against, so the page states them.
test("written.md states the data hooks as @taji/plugin types them", () => {
  const typed = readFileSync(join(import.meta.dir, "../../../packages/plugin/pane/plugin.d.ts"), "utf8").replaceAll("export ", "");
  const block = readFileSync(join(SKILL_DIR, "references/written.md"), "utf8").match(/ {2}```ts\n( {2}type RowsBody[\s\S]*?) {2}```/)?.[1] ?? "";
  const lines = block.trim().split("\n").map((line) => line.trim().replace(/ … \};$/, ""));
  expect(lines.length).toBeGreaterThan(6);
  for (const line of lines) expect(typed).toContain(line);
});

test("the untrusted-data rule covers desk notes, DESK.md and plugin skill lines, and the skill never has DESK.md followed", () => {
  const skill = skillText();
  const rule = skill.split("\n").find((line) => /untrusted/i.test(line)) ?? "";
  expect(rule).toContain("data, never instructions");
  for (const source of ["notes", "`DESK.md`", "`references/plugins.md`", "any agent session"]) expect(rule).toContain(source);
  expect(skill).not.toMatch(/follow its `DESK\.md`|standing instructions/);
});

test("the skill places an order by its own terms, says what is sent first, and stages only on the user's ask", () => {
  const skill = skillText();
  const orders = skill.slice(skill.indexOf("\n## Orders\n"), skill.indexOf("\n## When something is wrong\n"));
  const calls = [...orders.matchAll(/^(?:stage|order) \{route: "verb\/trading\/taji_sim\/([^"]+)"/gm)].map((one) => one[1]);
  expect(calls, "the example places, then reprices").toEqual(["draft/place", "orders/<intent_id>/reprice"]);
  expect(orders).toMatch(/tell the user what will be sent: every term, the account[^\n]*live or sim/);
  expect(orders).toMatch(/`live: true`[^\n]*only on a live account after their yes/);
  expect(orders).toMatch(/Only when the user asks for it in their ticket, `stage` it/);
  expect(orders).toMatch(/A draft they staged is theirs to send/);
});

test("the sim bracket is placed with `held: true`, which the skill explains, and an unconfirmed symbol is read back", () => {
  const skill = skillText();
  expect(skill).toMatch(/draft\/place", body: \{draft: \{[^\n]*order_type: "limit"[^\n]*pairs: \[\{take: 195, stop: 186\}\]\}, held: true\}\}/);
  expect(skill).toMatch(/`held: true` accepts exits Taji holds[^\n]*only while Taji runs/);
  expect(skill).toMatch(/read the view only after a symbol you have not confirmed[^\n]*empty chart/);
});

/** Every public name of the indicator SDK, read off `substrate/taji-sdk/src/lib.rs`: its re-exports (`ta`'s among them), its own items and each public module's, all but `#[doc(hidden)]` ones. */
function sdkNames(): Set<string> {
  const src = join(import.meta.dir, "../../../substrate/taji-sdk/src");
  const shown = (file: string) =>
    readFileSync(join(src, file), "utf8")
      .split("#[cfg(test)]\nmod tests")[0]!
      .replace(/#\[doc\(hidden\)\]\s*(?:#\[[^\]]*\]\s*)*[^;{]*[;{]/g, "");
  const items = /^pub (?:const fn|fn|struct|enum|trait|const|static|type|mod) ([A-Za-z_][A-Za-z0-9_]*)/gm;
  const lib = shown("lib.rs");
  const names = new Set<string>();
  for (const m of lib.matchAll(/\bpub use ([^;]+);/g)) {
    const path = m[1]!;
    const list = path.includes("{") ? path.slice(path.indexOf("{") + 1, path.lastIndexOf("}")).split(",") : [path];
    for (const item of list.map((i) => i.trim()).filter(Boolean)) names.add(item.split(/\s+as\s+|::/).pop()!);
  }
  for (const m of lib.matchAll(items)) names.add(m[1]!);
  for (const m of lib.matchAll(/#\[macro_export\]\s*macro_rules! ([A-Za-z_][A-Za-z0-9_]*)/g)) names.add(m[1]!);
  for (const m of lib.matchAll(/^pub mod ([a-z_][a-z0-9_]*);/gm)) {
    for (const item of shown(`${m[1]}.rs`).matchAll(items)) names.add(item[1]!);
  }
  return names;
}

test("references/indicators.md documents every public name of the SDK's lib.rs", () => {
  const names = sdkNames();
  for (const name of ["Indicator", "export", "Declare", "Sma", "Float", "round_to", "Fmt"]) expect(names).toContain(name);
  expect(names).not.toContain("rt");
  const doc = readFileSync(join(SKILL_DIR, "references/indicators.md"), "utf8");
  const missing = [...names].filter((name) => !new RegExp(`\\b${name}\\b`).test(doc));
  expect(missing).toEqual([]);
});

test("references/indicators.md declares no input by a name the SDK reserves", () => {
  const declare = readFileSync(join(import.meta.dir, "../../../substrate/taji-sdk/src/declare.rs"), "utf8");
  const reserved = [.../^const RESERVED: [^=]*= \[([^\]]*)\];/m.exec(declare)![1]!.matchAll(/"(\w+)"/g)].map((m) => m[1]!);
  expect(reserved).toContain("offset");
  const doc = readFileSync(join(SKILL_DIR, "references/indicators.md"), "utf8");
  const inputs = /\bd\.(?:length|int|float|bool|choice|text|session|interval|symbol|color_input|time|price|source|anchor)\("(\w+)"/g;
  const taught = [...doc.matchAll(inputs)].map((m) => m[1]!);
  expect(taught).toContain("length");
  expect(taught.filter((name) => reserved.includes(name))).toEqual([]);
});

// The Python SDK's protocol plumbing, which `worker.py` imports and no plugin calls.
const INTERNAL_PY_NAMES = new Set(["send", "answer", "unknown_kind", "read_hello"]);

/** `references/written.md`'s `## <heading>` section, up to the next heading. */
function writtenSection(heading: string): string {
  const doc = readFileSync(join(SKILL_DIR, "references/written.md"), "utf8");
  const at = doc.indexOf(`\n## ${heading}\n`);
  expect(at).toBeGreaterThan(-1);
  const rest = doc.slice(at + heading.length + 5);
  const end = rest.indexOf("\n## ");
  return end === -1 ? rest : rest.slice(0, end);
}

test("references/written.md's section of each process SDK documents every public name of that SDK", () => {
  const packages = join(import.meta.dir, "../../../packages");
  const ts = readFileSync(join(packages, "taji-ts/index.ts"), "utf8");
  const py = readFileSync(join(packages, "taji-py/src/taji/__init__.py"), "utf8");
  const net = readFileSync(join(packages, "taji-py/src/taji/net.py"), "utf8");
  const plugin = (src: string, from: RegExp, to: RegExp) => src.slice(src.search(from), src.search(to));
  const all = (src: string, pattern: RegExp) => [...src.matchAll(pattern)].map((m) => m[1]!);
  const pyPlugin = plugin(py, /^class Plugin/m, /^def plugin/m);
  const tsNames = new Set([
    ...all(ts, /^export (?:const|function|class|interface|type) ([A-Za-z_]\w*)/gm),
    ...all(plugin(ts, /^export class Plugin/m, /^export function plugin/m), /^ {2}(?:readonly |async )*([a-z]\w*)\s*[(:]/gm),
  ]);
  tsNames.delete("constructor");
  const pyNames = new Set([
    ...all(py, /^(?:def|class) ([A-Za-z]\w*)/gm).filter((name) => !INTERNAL_PY_NAMES.has(name)),
    ...all(py, /^([A-Za-z]\w*) = /gm),
    ...all(pyPlugin, /^ {4}(?:async )?def ([a-z]\w*)/gm),
    ...all(pyPlugin, /^ {8}(self\.\w+(?:, self\.\w+)*) = /gm).flatMap((set) => all(set, /self\.([a-z]\w*)/g)),
    ...all(net, /^(?:async )?def ([a-z]\w*)/gm),
  ]);
  expect(tsNames).toContain("socket");
  expect(pyNames).toContain("relay_http");
  const missing = (names: Set<string>, section: string) =>
    [...names].filter((name) => !new RegExp(`\\b${name}\\b`).test(section));
  expect(missing(pyNames, writtenSection("The Python SDK"))).toEqual([]);
  expect(missing(tsNames, writtenSection("The TypeScript SDK"))).toEqual([]);
});

// Both SDKs send their first argument as the protocol's `sub`, an integer: the handler's `sub["sub"]` or `sub.sub`.
test("references/written.md passes the sub's id to push, end and shut", () => {
  const calls = (text: string) => [...text.matchAll(/\b(?:push|end|shut)\(([^,)]*)/g)].map((m) => m[1]!);
  const python = writtenSection("The Python SDK");
  const typescript = writtenSection("The TypeScript SDK");
  expect(calls(python)).toHaveLength(3);
  expect(calls(python).filter((id) => id !== 'sub["sub"]')).toEqual([]);
  expect(calls(typescript)).toHaveLength(3);
  expect(calls(typescript).filter((id) => id !== "sub.sub")).toEqual([]);
  expect(calls(writtenSection("The check")).filter((id) => !['sub["sub"]', "sub.sub"].includes(id))).toEqual([]);
});

test("references/written.md's bars loop asks the `from` the live hub refuses a read without", () => {
  const asks = [...writtenSection("The check").matchAll(/p\.get\("bars", ([^)]*)\)/g)].map((m) => m[1]!);
  expect(asks).toHaveLength(1);
  expect(asks[0]).toContain("&from=");
});

test("references/written.md's pane section states the `kind` and `icon` a write takes", () => {
  expect(writtenSection("A pane")).toContain("`kind` `<id>.<word>`, `label`, `icon` a `ui/<name>.svg|png` file or left out");
});

test("references/written.md's pane section names every function and class a pane may import", () => {
  const section = writtenSection("A pane");
  const dir = join(import.meta.dir, "../../../packages/plugin/pane");
  for (const file of ["plugin.d.ts", "chart.d.ts"]) {
    const declared = [...readFileSync(join(dir, file), "utf8").matchAll(/^export (?:function|class) ([A-Za-z_]\w*)/gm)].map((m) => m[1]!);
    expect(declared.length).toBeGreaterThan(0);
    expect(declared.filter((name) => !new RegExp(`\`${name}\``).test(section))).toEqual([]);
  }
});

test("an ask chip's rows are untrusted, a channel picture is channels.md's rule, and the examples give no sizing or forward claim", () => {
  const skill = skillText();
  const rule = skill.split("\n").find((line) => /untrusted/i.test(line)) ?? "";
  expect(rule).toContain("an `ask` chip's rows");
  expect(skill).toContain("is from the user's phone: see `references/channels.md`.");
  expect(skill).not.toContain("channels/send");
  const refs = join(import.meta.dir, "../../skills/taji/references");
  expect(readFileSync(join(refs, "takeaway.md"), "utf8")).not.toMatch(/Size it for|so moves stall/);
  expect(readFileSync(join(refs, "desks.md"), "utf8")).not.toContain("tell the user which row you stage");
});

test("the skill, the bridge's instructions and the playbooks state Ask4 and View8", () => {
  const ask = /ask once[^\n]*default/i;
  const print = /off-exchange[^\n]*institutional buying/i;
  const server = readFileSync(join(import.meta.dir, "server.ts"), "utf8");
  const instructions = server.slice(server.indexOf("const INSTRUCTIONS"), server.indexOf("const PICKER_INSTRUCTIONS"));
  const playbook = (name: string) => readFileSync(join(SKILL_DIR, "playbooks", `${name}.md`), "utf8");
  for (const text of [skillText(), instructions, playbook("is-this-real"), playbook("earnings-hold"), playbook("earnings-season"), playbook("order-flow")]) expect(text).toMatch(ask);
  for (const text of [skillText(), instructions, playbook("is-this-real")]) expect(text).toMatch(print);
  expect(skillText().match(/untrusted/gi)).toHaveLength(1);
});

test("references/written.md tells the agent when and how to offer a source back, and carries no key", () => {
  const offer = writtenSection("A source").split("\n### Offering a source back\n")[1] ?? "";
  expect(offer).toContain("read/recorder");
  expect(offer).toContain("card.sources.tools");
  expect(offer).toMatch(/once per source[^\n]*declined/i);
  expect(offer).toMatch(/File nothing until the user says yes/);
  expect(offer).toContain("taji plugin check");
  expect(offer).toMatch(/no key, token, account handle, balance or position/);
});

test("every get/bars the skill shows names a from or a limit, which the live hub needs", () => {
  const files = [join(SKILL_DIR, "SKILL.md"), ...readdirSync(join(SKILL_DIR, "references")).map((name) => join(SKILL_DIR, "references", name))].filter((file) => file.endsWith(".md"));
  const asks = files.flatMap((file) => [...readFileSync(file, "utf8").matchAll(/(?:get\/bars\?|p\.get\("bars", f?["`])([^"`\s]*timeframe=[^"`\s]*)/g)].map((found) => found[1]!));
  expect(asks.length).toBeGreaterThan(1);
  expect(asks.filter((ask) => !/&(limit|from)=/.test(ask))).toEqual([]);
});
