// The in-tree plugins' `GET /read/plugins` rows from the kernel's own parse of each `plugins/*/taji-plugin.toml`
// (`plugin-rows.json`, written by the wire fixture), so the mock copies no layer or product by hand.
import type { Readiness } from "@taji/kit/connections/readiness";
import type { components } from "@taji/wire";
import rows from "../../../engine/crates/taji/tests/fixtures/wire/plugin-rows.json";

type Schemas = components["schemas"];
/** A layer as its manifest declares it: the kernel's `readiness` is a scene's to stage, absent where it stages none. */
export type LayerDecl = Omit<Schemas["PluginLayer"], "readiness"> & { readiness?: Readiness };
type Parsed = Pick<Schemas["Plugin"], "id" | "name" | "version" | "products" | "card"> & { layers: LayerDecl[] };
const PARSED = rows as unknown as Record<string, Parsed>;

/** `all`'s entries named by `ids`, in that order; every one where `ids` is absent. */
function picked<T>(plugin: string, all: T[], ids: string[] | undefined, key: (one: T) => string): T[] {
  if (!ids) return all;
  return ids.map((id) => {
    const one = all.find((each) => key(each) === id);
    if (!one) throw new Error(`${plugin}'s manifest declares no ${id}`);
    return one;
  });
}

/** Plugin `id`'s row, its runtime fields a dev plugin's, on: its `layers` and `products` those named (all where unnamed), a layer's `readiness` the one named for it. */
export function pluginRow(id: string, pick: { layers?: string[]; products?: string[]; readiness?: Record<string, Readiness> } = {}) {
  const row = PARSED[id];
  if (!row) throw new Error(`no in-tree plugin ${id}`);
  const readiness = pick.readiness ?? {};
  return {
    id,
    version: row.version,
    source: "dev",
    enabled: true,
    reason: null,
    consent: null,
    live: false,
    orders: false,
    written: null,
    name: row.name,
    card: row.card,
    free: false,
    kind: "data",
    mark: null,
    claims: [id],
    verbs: [] as string[],
    nodes: [] as string[],
    fields: [] as Schemas["PluginField"][],
    skill: [] as string[],
    indicators: [] as string[],
    panes: [] as Schemas["PluginPaneKind"][],
    sidecars: [] as Schemas["PluginSidecar"][],
    data_budget: "0",
    spent_usd: "0",
    desk_records: false,
    notices: false,
    ui: null,
    layers: picked(id, row.layers, pick.layers, (one) => one.id).map((one): LayerDecl => (readiness[one.id] ? { ...one, readiness: readiness[one.id] } : one)),
    products: picked(id, row.products, pick.products, (one) => one.product),
  };
}

/** Layer `id` (`<plugin id>.<word>`) as its manifest declares it. */
export const layerDecl = (id: string): LayerDecl => pluginRow(id.slice(0, id.indexOf(".")), { layers: [id] }).layers[0]!;

/** `rows` (`GET /read/plugins` rows) each with its manifest's `card`, as the kernel serves it from the in-tree manifest. */
export const carded = <T extends { id: string }>(rows: T[]) => rows.map((row) => ({ ...row, card: PARSED[row.id]?.card ?? null }));
