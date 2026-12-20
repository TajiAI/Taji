// The tests' ProviderPage props over the wire fixtures: `key`'s row as the page folds it from `link`.
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import { caps, providers, type CoverageNode, type PanelsNode, type PluginKind } from "./model";
import type { LinkForm } from "../link/forms";

/** `node` stands in for the coverage fixture (a provider linked there that the fixture has unlinked). */
export function pageProps(key: string, link: unknown, node = coverage as unknown as CoverageNode) {
  const plugins = root.plugins as unknown as PluginKind[];
  const rows = providers(node, link as LinkNode, (forms as unknown as { forms: LinkForm[] }).forms, plugins);
  return { row: rows.find((one) => one.key === key)!, link: link as LinkNode, node, panels: panels as unknown as PanelsNode, rows, all: caps(node), fresh: [], plugins, cls: "equity" };
}

/** Massive linked with a plan measured per class, and the coverage that reads it as linked. */
export const massiveTiers = { ...linked, data: { ...linked.data, massive: { tier: { equity: "realtime", option: "refused", index: null }, live: true } } };
export const massiveLinked = { ...coverage, data: coverage.data.map((row) => (row.provider === "massive" ? { ...row, linked: true } : row)) } as unknown as CoverageNode;
