// The kernel's route table held to the read floor: every `/read/` route in `schema/wire.json`, each `{word}` filled, is
// admitted iff its root is not in `DENIED_ROOTS`, save `KEPT`. A new private root must be added to `DENIED_ROOTS`; a new
// data route needs no edit here.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DENIED_ROOTS, floor, floorLive, floorRead, type At } from "./floor";

const ROUTES = Object.keys(JSON.parse(readFileSync(join(import.meta.dir, "../../../schema/wire.json"), "utf8")).paths as object)
  .filter((key) => key.startsWith("/read/"))
  .map((key) => key.slice("/read/".length).replaceAll(/\{[^}]+\}/g, "w"));

/** Routes answered against their root's rule. `ui/settings` keeps the rule: the host answers it before the floor. */
const KEPT: Record<string, boolean> = { ui: true };

/** What `[ui] trades` admits: the book and each account's reads, one segment below it. */
const TRADES = [
  "trading/book",
  ...["trades", "orders", "fills"].map((read) => `trading/book/${read}`),
  ...["draft", "ticket", "account", "capability", "orders", "fills", "trades", "groups", "analytics", "awaiting"].map((read) => `trading/w/${read}`),
];

const at = (trades: boolean): At => ({
  plugin: "p",
  chart: null,
  grant: { name: "P", verbs: [], claims: [], reads: [], offer: { id: "p", panes: [], items: [] }, trades },
});

const admitted = (path: string, trades: boolean) => floorRead(path, at(trades)) === null;

test("every /read/ route is admitted iff its root is not denied, save the kept admits", () => {
  for (const path of ROUTES) {
    const open = !DENIED_ROOTS.includes(path.split("/")[0]!);
    expect([path, admitted(path, false)]).toEqual([path, KEPT[path] ?? open]);
  }
});

test("under trades, the book and each account's reads are admitted and every other trading/ route refused; the rest read alike", () => {
  for (const path of new Set([...ROUTES, ...TRADES])) {
    const expected = path.split("/")[0] === "trading" ? TRADES.includes(path) : admitted(path, false);
    expect([path, admitted(path, true)]).toEqual([path, expected]);
  }
});

test("an account's awaiting orders read under trades alone, and their change crosses to a pane that holds them", () => {
  expect(admitted("trading/w/awaiting", true)).toBe(true);
  expect(admitted("trading/w/awaiting", false)).toBe(false);
  const changed = { type: "changed", seq: 4, paths: [{ path: "trading/w/awaiting" }] };
  expect(floorLive(changed, new Set(["trading/w/awaiting"]), at(true))).toEqual({ type: "changed", seq: 4, paths: [{ path: "trading/w/awaiting" }] });
  expect(floorLive(changed, new Set(), at(false))).toEqual({ type: "changed", seq: 4, paths: [] });
});

test("each denied root is the root of a /read/ route", () => {
  const roots = new Set(ROUTES.map((path) => path.split("/")[0]));
  for (const root of DENIED_ROOTS) expect([root, roots.has(root)]).toEqual([root, true]);
});

test("a settings key outside plugin.<id>. is refused with a reason that names the prefix", () => {
  const refused = floor("ui/settings/set", { key: "sort", value: 1 }, at(false));
  expect(refused?.status).toBe(403);
  expect(JSON.stringify(refused?.body)).toContain("plugin.p.");
  expect(floor("ui/settings/set", { key: "plugin.p.sort", value: 1 }, at(false))).toBeNull();
  expect(floor("ui/settings/set", { key: "plugin.pq.sort", value: 1 }, at(false))?.status).toBe(403);
});
