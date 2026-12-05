// The difference between two `eiddump.ts --props` runs (a base and a head): one row per
// (element path, property) that differs, with the distinct elements and scenes showing it, cascades removed, each row
// `open` or `accepted` against an acceptances file (`path<TAB>property<TAB>reason`, `*` any run of characters).
// Exit 1 while a row is open or an acceptance matches no row.
//
//   bun run mock/app/eidreport.ts <base.tsv> <head.tsv> <report.tsv> [--accepted <accepted.tsv>]
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";

export type Props = Record<string, Record<string, string>>; // path -> property -> value
export type Side = { props: Props; aria: string | null; error: string | null }; // one scene on one side
export type Load = (id: string) => { base: Side | undefined; head: Side | undefined }; // one scene's two sides, dropped once folded
export type Row = { path: string; property: string; elements: number; scenes: number; scene: string; base: string; head: string };
export type Accept = { path: string; property: string; reason: string };
type Diff = { path: string; property: string; base: string; head: string };

const ALIASES = ["block-size", "inline-size"];
const ORIGINS = ["perspective-origin", "transform-origin"];
const MOVES = ["@x", "@y"];
const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

export function differences(base: Props, head: Props): Diff[] {
  const out: Diff[] = [];
  const raw = new Map<string, Map<string, Diff>>();
  const compare = (path: string, was: Record<string, string>, now: Record<string, string>) => {
    const found = new Map<string, Diff>();
    for (const property of new Set([...Object.keys(was), ...Object.keys(now)])) {
      const [a, b] = [was[property] ?? "", now[property] ?? ""];
      if (a !== b) found.set(property, { path, property, base: a, head: b });
    }
    raw.set(path, found);
  };
  const removed = Object.keys(base).filter((path) => !(path in head));
  const added = Object.keys(head).filter((path) => !(path in base));
  const last = (path: string) => path.slice(path.lastIndexOf("/") + 1);
  const tally = (paths: string[]) => paths.reduce((all, path) => all.set(last(path), (all.get(last(path)) ?? 0) + 1), new Map<string, number>());
  const [removedBy, addedBy] = [tally(removed), tally(added)];
  const arrived = new Map(added.map((path) => [last(path), path]));
  const moved = new Set<string>();
  for (const path of removed) {
    const to = arrived.get(last(path));
    if (to === undefined || removedBy.get(last(path)) !== 1 || addedBy.get(last(path)) !== 1) continue;
    out.push({ path: to, property: "@moved", base: path, head: to });
    moved.add(path).add(to);
    compare(to, base[path]!, head[to]!);
  }
  for (const path of removed) if (!moved.has(path)) out.push({ path, property: "@removed", base: "", head: "" });
  for (const path of added) if (!moved.has(path)) out.push({ path, property: "@added", base: "", head: "" });
  for (const path of Object.keys(base)) if (path in head) compare(path, base[path]!, head[path]!);
  const exists = (path: string) => path in base || path in head;
  const parentOf = (path: string) => {
    const cut = (of: string) => (of.includes("/") ? of.slice(0, of.lastIndexOf("/")) : null);
    if (path.endsWith("^")) return cut(path.slice(0, -1));
    return exists(`${path}^`) ? `${path}^` : cut(path);
  };
  const delta = (one: Diff) => (Number(one.head) - Number(one.base)).toFixed(2);
  for (const [path, found] of raw) {
    const up = (parentOf(path) !== null ? raw.get(parentOf(path)!) : undefined) ?? new Map<string, Diff>();
    const sized = (property: string) => found.has(property);
    for (const one of found.values()) {
      const { property } = one;
      const above = up.get(property);
      if (ALIASES.includes(property)) continue;
      if (ORIGINS.includes(property) && (sized("width") || sized("height"))) continue;
      if ((property === "@w" && sized("width")) || (property === "@h" && sized("height"))) continue;
      if (above && (MOVES.includes(property) ? delta(above) === delta(one) : above.base === one.base && above.head === one.head)) continue;
      out.push(one);
    }
  }
  return out;
}

const ungroup = (path: string) => path.replace(/#\d+(?=\/|\^|$)/g, "");

export function report(ids: Iterable<string>, load: Load): Row[] {
  const rows: Row[] = [];
  const scene = (id: string, property: string, a = "", b = "") => rows.push({ path: `scene:${id}`, property, elements: 0, scenes: 1, scene: id, base: a, head: b });
  const groups = new Map<string, Row & { paths: Set<string>; ids: Set<string> }>();
  for (const id of [...new Set(ids)].sort(byText)) {
    const { base: was, head: now } = load(id);
    if (!was && !now) continue;
    if (!now) scene(id, "@scene-removed");
    else if (!was) scene(id, "@scene-added");
    else if (was.error !== null || now.error !== null) scene(id, "@error", was.error ?? "", now.error ?? "");
    else {
      if (was.aria !== now.aria) scene(id, "@aria");
      for (const one of differences(was.props, now.props)) {
        const key = `${ungroup(one.path)}\0${one.property}`;
        const group = groups.get(key) ?? { path: ungroup(one.path), property: one.property, elements: 0, scenes: 0, scene: id, base: one.base, head: one.head, paths: new Set(), ids: new Set() };
        groups.set(key, group);
        group.paths.add(one.path);
        group.ids.add(id);
      }
    }
  }
  for (const { paths, ids, ...row } of groups.values()) {
    rows.push({ ...row, elements: paths.size, scenes: ids.size });
  }
  return rows.sort((a, b) => byText(a.path, b.path) || byText(a.property, b.property));
}

const globOf = (glob: string) => new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*")}$`);

export function judge(rows: Row[], accepted: Accept[]): { open: Row[]; accepted: Row[]; stale: Accept[] } {
  const rules = accepted.map((one) => ({ one, path: globOf(one.path), property: globOf(one.property), used: false }));
  const result = { open: [] as Row[], accepted: [] as Row[], stale: [] as Accept[] };
  for (const row of rows) {
    const hits = rules.filter((rule) => rule.path.test(row.path) && rule.property.test(row.property));
    for (const rule of hits) rule.used = true;
    (hits.length ? result.accepted : result.open).push(row);
  }
  result.stale = rules.filter((rule) => !rule.used).map((rule) => rule.one);
  return result;
}

const clean = (text: string) => text.replaceAll("\\", "\\\\").replaceAll("\t", "\\t").replaceAll("\n", "\\n");
const unclean = (text: string) => text.replace(/\\([\\tn])/g, (_, c: string) => (c === "t" ? "\t" : c === "n" ? "\n" : "\\"));

function readSides(tsv: string): Map<string, Side> {
  const sides = new Map<string, Side>();
  for (const line of readFileSync(tsv, "utf8").split("\n").slice(1)) {
    if (!line) continue;
    const [id, path, , , , sha] = line.split("\t") as [string, string, string, string, string, string];
    const side = sides.get(id) ?? { props: {}, aria: null, error: null };
    sides.set(id, side);
    if (path === "!error") side.error = unclean(sha);
    else if (path === "!aria") side.aria = sha;
  }
  for (const [id, side] of sides) {
    const file = propsFile(tsv, id);
    if (!existsSync(file) && side.error === null) throw new Error(`usage: ${file} is missing: run eiddump.ts with --props`);
  }
  return sides;
}

const propsFile = (tsv: string, id: string) => `${tsv}.props/${id}.json.gz`;

// The props of a scene without an !error, read when the scene is reached and not kept.
function withProps(tsv: string, id: string, side: Side | undefined): Side | undefined {
  if (!side || side.error !== null) return side;
  return { ...side, props: JSON.parse(gunzipSync(readFileSync(propsFile(tsv, id))).toString("utf8")) as Props };
}

function readAccepted(file: string | undefined): Accept[] {
  if (!file || !existsSync(file)) return [];
  return readFileSync(file, "utf8")
    .split("\n")
    .slice(1)
    .filter(Boolean)
    .map((line) => {
      const [path = "", property = "", ...reason] = line.split("\t");
      return { path, property, reason: reason.join("\t") };
    });
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  const at = args.indexOf("--accepted");
  const accepted = at < 0 ? undefined : args[at + 1];
  const [baseTsv, headTsv, out] = at < 0 ? args : args.filter((_, i) => i !== at && i !== at + 1);
  if (!baseTsv || !headTsv || !out) throw new Error("usage: eidreport.ts <base.tsv> <head.tsv> <report.tsv> [--accepted <accepted.tsv>]");
  const [bases, heads] = [readSides(baseTsv), readSides(headTsv)];
  const rows = report([...bases.keys(), ...heads.keys()], (id) => {
    Bun.gc(true); // each scene's parsed props are garbage by the next; the collector otherwise lets them pile up
    return { base: withProps(baseTsv, id, bases.get(id)), head: withProps(headTsv, id, heads.get(id)) };
  });
  const { open, accepted: kept, stale } = judge(rows, readAccepted(accepted));
  const line = (state: string, row: Row) => [state, row.path, row.property, row.elements, row.scenes, row.scene, row.base, row.head].map((one) => clean(String(one))).join("\t");
  const lines = ["state\tpath\tproperty\telements\tscenes\tscene\tbase\thead"];
  for (const row of rows) lines.push(line(open.includes(row) ? "open" : "accepted", row));
  writeFileSync(out, `${lines.join("\n")}\n`);
  console.log(`${rows.length} differences: ${open.length} open, ${kept.length} accepted, ${stale.length} stale acceptances`);
  for (const one of stale) console.error(`stale\t${one.path}\t${one.property}\t${one.reason}`);
  process.exit(open.length || stale.length ? 1 : 0);
}
