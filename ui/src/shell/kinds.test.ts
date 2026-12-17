// Every first-party pane kind is one the kernel's schema names, in both its agent's words and its layout's records.
import { expect, test } from "bun:test";
import { globSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const REPO = resolve(import.meta.dir, "../../..");
type Schema = { components: { schemas: Record<string, { anyOf?: unknown[] }> } };
const schema: Schema = JSON.parse(readFileSync(join(REPO, "schema/wire.json"), "utf8"));
type Arm = { enum?: string[]; const?: string };
const words = (name: string) => (schema.components.schemas[name]!.anyOf as Arm[]).flatMap((one) => one.enum ?? (one.const ? [one.const] : []));

test("each plugin's panes are kinds the kernel names", () => {
  const kinds = [...globSync("plugins/*/ui/plugin.tsx", { cwd: REPO }), "ui/src/shell/builtin.tsx"].flatMap((file) => {
    const panes = /panes: \[([^\]]*)\]/.exec(readFileSync(join(REPO, file), "utf8"))?.[1] ?? "";
    return [...panes.matchAll(/kind: "([a-z_]+)"/g)].map((m) => m[1]!);
  });
  expect(kinds).toEqual(expect.arrayContaining(["chart", "alerts", "table", "ladder", "book", "chain", "ticket", "watchlist", "details", "notes", "news", "financials", "filings", "calendar", "screener"]));
  for (const name of ["AgentPaneKind", "PaneKindRecord"]) expect(words(name)).toEqual(expect.arrayContaining(kinds));
});
