// The tests' ProviderPage props over the wire fixtures: `key`'s row as the page folds it from `link`.
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import { caps, providers, type CoverageNode, type PanelsNode, type PluginKind } from "./model";
import type { LinkForm } from "../link/forms";

export function pageProps(key: string, link: unknown) {
  const node = coverage as unknown as CoverageNode;
  const plugins = root.plugins as unknown as PluginKind[];
  const rows = providers(node, link as LinkNode, (forms as unknown as { forms: LinkForm[] }).forms, plugins);
  return { row: rows.find((one) => one.key === key)!, link: link as LinkNode, node, panels: panels as unknown as PanelsNode, rows, all: caps(node), fresh: [], plugins, cls: "equity" };
}
