import { expect, test } from "bun:test";
import { differences, judge, report, type Accept, type Props, type Row, type Side } from "./eidreport";

const side = (props: Props, over: Partial<Side> = {}): Side => ({ props, aria: "a", error: null, ...over });
const run = (base: Record<string, Side>, head: Record<string, Side>) =>
  report([...Object.keys(base), ...Object.keys(head)], (id) => ({ base: base[id], head: head[id] }));
const names = (rows: { path: string; property: string }[]) => rows.map((one) => `${one.path} ${one.property}`);

test("a path on one side only is @removed or @added, and nothing else", () => {
  const base: Props = { a: { color: "red" }, b: { color: "red" } };
  const head: Props = { a: { color: "red" }, c: { color: "blue" } };
  expect(differences(base, head)).toEqual([
    { path: "b", property: "@removed", base: "", head: "" },
    { path: "c", property: "@added", base: "", head: "" },
  ]);
});

test("an absent property reads as empty", () => {
  expect(differences({ a: { color: "red" } }, { a: { color: "red", gap: "4px" } })).toEqual([{ path: "a", property: "gap", base: "", head: "4px" }]);
});

test("block-size and inline-size are dropped; origins follow a size change; @w and @h follow width and height", () => {
  const base: Props = { a: { width: "10px", height: "5px", "inline-size": "10px", "block-size": "5px", "transform-origin": "5px 2px", "perspective-origin": "5px 2px", "@w": "10", "@h": "5", color: "red" } };
  const head: Props = { a: { width: "20px", height: "5px", "inline-size": "20px", "block-size": "5px", "transform-origin": "10px 2px", "perspective-origin": "10px 2px", "@w": "20", "@h": "5", color: "blue" } };
  expect(names(differences(base, head))).toEqual(["a width", "a color"]);
  const same = { a: { width: "10px", "transform-origin": "5px 2px", "@w": "10" } };
  expect(names(differences(same, { a: { width: "10px", "transform-origin": "6px 2px", "@w": "11" } }))).toEqual(["a transform-origin", "a @w"]);
});

test("an inherited --token on three nested elements is reported once, at the top", () => {
  const nest = (token: string): Props => ({ a: { "--token": token }, "a/b": { "--token": token }, "a/b/c": { "--token": token } });
  expect(differences(nest("1"), nest("2"))).toEqual([{ path: "a", property: "--token", base: "1", head: "2" }]);
});

test("a child that changed differently from its parent is kept", () => {
  const base: Props = { a: { "--token": "1" }, "a/b": { "--token": "1" } };
  const head: Props = { a: { "--token": "2" }, "a/b": { "--token": "3" } };
  expect(names(differences(base, head))).toEqual(["a --token", "a/b --token"]);
});

test("a moved parent's @x is reported once; a child that moved by another amount is kept", () => {
  const base: Props = { a: { "@x": "10.00", "@y": "0.00" }, "a/b": { "@x": "12.00", "@y": "0.00" }, "a/c": { "@x": "14.00", "@y": "0.00" } };
  const head: Props = { a: { "@x": "15.00", "@y": "0.00" }, "a/b": { "@x": "17.00", "@y": "0.00" }, "a/c": { "@x": "20.00", "@y": "0.00" } };
  expect(differences(base, head)).toEqual([
    { path: "a", property: "@x", base: "10.00", head: "15.00" },
    { path: "a/c", property: "@x", base: "14.00", head: "20.00" },
  ]);
});

test("the parent of p/e is p/e^ when that row exists, and of p/e^ is p", () => {
  const props = (token: string, third: string): Props => ({ p: { "--t": token }, "p/e^": { "--t": token }, "p/e": { "--t": token }, "p/e/f": { "--t": third } });
  expect(names(differences(props("1", "1"), props("2", "2")))).toEqual(["p --t"]);
  const noWrap = (token: string): Props => ({ p: { "--t": token }, "p/e": { "--t": token } });
  expect(names(differences(noWrap("1"), noWrap("2")))).toEqual(["p --t"]);
  const wrapOnly = (up: string, own: string): Props => ({ p: { "--t": "1" }, "p/e^": { "--t": up }, "p/e": { "--t": own } });
  expect(names(differences(wrapOnly("1", "1"), wrapOnly("2", "2")))).toEqual(["p/e^ --t"]);
});

test("a unique @removed/@added pair with the same eid is one @moved element, its changed properties under the head path", () => {
  const base: Props = { "old/box": { color: "red", gap: "4px" }, keep: { color: "red" } };
  const head: Props = { "new/box": { color: "blue", gap: "4px" }, keep: { color: "red" } };
  expect(differences(base, head)).toEqual([
    { path: "new/box", property: "@moved", base: "old/box", head: "new/box" },
    { path: "new/box", property: "color", base: "red", head: "blue" },
  ]);
});

test("a moved element's @x follows the cascade rule against its head parent", () => {
  const base: Props = { p: { "@x": "1.00" }, "old/box": { "@x": "3.00" } };
  const head: Props = { p: { "@x": "2.00" }, "p/box": { "@x": "4.00" } };
  expect(names(differences(base, head))).toEqual(["p/box @moved", "p @x"]);
});

test("a leaf that is not unique on both sides stays @removed and @added", () => {
  const base: Props = { "a/box": {}, "b/box": {}, "c/row#1": {} };
  const head: Props = { "x/box": {}, "c/row#2": {} };
  expect(names(differences(base, head))).toEqual(["a/box @removed", "b/box @removed", "c/row#1 @removed", "x/box @added", "c/row#2 @added"]);
});

test("rows group across #k: two elements over two scenes", () => {
  const one = (token: string, n: number): Props => ({ [`list/row#${n}`]: { color: token } });
  const rows = run({ s1: side(one("red", 1)), s2: side(one("red", 2)) }, { s1: side(one("blue", 1)), s2: side(one("green", 2)) });
  expect(rows).toEqual([{ path: "list/row", property: "color", elements: 2, scenes: 2, scene: "s1", base: "red", head: "blue" }]);
});

test("a scene on one side, an !error and differing aria are scene rows", () => {
  const rows = run(
    { gone: side({}), bad: side({ a: { color: "red" } }, { error: "boom" }), same: side({ a: { color: "red" } }), shifted: side({ a: { color: "red" } }) },
    { fresh: side({}), bad: side({}), same: side({ a: { color: "red" } }), shifted: side({ a: { color: "red" } }, { aria: "b" }) },
  );
  expect(rows).toEqual([
    { path: "scene:bad", property: "@error", elements: 0, scenes: 1, scene: "bad", base: "boom", head: "" },
    { path: "scene:fresh", property: "@scene-added", elements: 0, scenes: 1, scene: "fresh", base: "", head: "" },
    { path: "scene:gone", property: "@scene-removed", elements: 0, scenes: 1, scene: "gone", base: "", head: "" },
    { path: "scene:shifted", property: "@aria", elements: 0, scenes: 1, scene: "shifted", base: "", head: "" },
  ]);
});

test("judge matches whole path and property by glob, keeps the open row, names the stale line", () => {
  const row = (path: string, property: string): Row => ({ path, property, elements: 1, scenes: 1, scene: "s", base: "", head: "" });
  const rows = [row("link.sheet/field", "color"), row("link.sheet", "color"), row("pane/title", "color"), row("scene:chart-all-cache", "@error")];
  const accepts: Accept[] = [
    { path: "link.sheet/*", property: "col*", reason: "lane" },
    { path: "scene:chart-all-cache", property: "@error", reason: "undumpable" },
    { path: "gone/*", property: "*", reason: "nothing" },
  ];
  const { open, accepted, stale } = judge(rows, accepts);
  expect(names(accepted)).toEqual(["link.sheet/field color", "scene:chart-all-cache @error"]);
  expect(names(open)).toEqual(["link.sheet color", "pane/title color"]);
  expect(stale).toEqual([accepts[2]!]);
});
