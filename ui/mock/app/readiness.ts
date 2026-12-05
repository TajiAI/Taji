// The four feature plugins' `GET /read/plugins` rows with the `readiness` the kernel serves for them, and their layers'
// catalog rows. Layers, labels and the classes each reads are the manifests' (`plugins/taji-*/taji-plugin.toml`); each
// readiness is the kernel's against `data-coverage.json`'s links, a scene's other links passing theirs as `over`.
import type { Readiness } from "@taji/kit/connections/readiness";
import type { CatalogRow } from "../../../plugins/chart/ui/Catalog";

type Layer = { id: string; label: string; product: string; renderer: string; slot: string; description: string; readiness: Readiness };
type Feature = { id: string; name: string; layers: Layer[]; panes: { kind: string; label: string; readiness: Readiness }[] };

const ready = (...classes: string[]): Readiness => classes.map((cls) => ({ class: cls, missing: [] }));
const depth = (providers: string[]) => [{ product: "depth", providers, span: "live" }];
/** The order book layers' with no linked provider serving equities' or futures' book live; crypto's Alpaca serves. */
const DEPTH: Readiness = [
  { class: "equity", missing: depth(["ibkr", "robinhood-agentic", "robinhood-web", "schwab", "tradestation"]) },
  { class: "future", missing: depth(["ibkr", "robinhood-web", "tradestation"]) },
  { class: "crypto", missing: [] },
];
const TRADES = ready("equity", "future", "crypto");
const CHAINS = ready("index", "equity");
const layer = (id: string, label: string, renderer: string, slot: string, description: string, readiness: Readiness, product = id): Layer => ({ id, label, product, renderer, slot, description, readiness });

const FEATURES: Feature[] = [
  {
    id: "taji-orderflow",
    name: "Order flow",
    layers: [
      layer("taji-orderflow.liquidity", "Liquidity", "taji.heatmap", "behind", "A liquidity heatmap: the peak resting size at every price of the book, both sides.", DEPTH, "taji-orderflow.depth"),
      layer("taji-orderflow.prints", "Prints", "taji.bubbles", "above", "Every print, sized and sided.", TRADES),
      layer("taji-orderflow.bbo", "Best bid and ask", "taji.levels", "above", "The best bid and ask at each second's close.", DEPTH),
      layer("taji-orderflow.footprint", "Footprint", "taji.footprint", "main", "Each second's traded size at every price, by side: summed into a chart's bars.", TRADES),
      layer("taji-orderflow.book", "Book", "taji.profile", "dock", "The book at each second's close: bids positive, asks negative.", DEPTH),
    ],
    panes: [],
  },
  {
    id: "taji-darkpool",
    name: "Dark pool",
    layers: [
      layer("taji-darkpool.prints", "Off-exchange prints", "taji.bubbles", "above", "Off-exchange prints of at least min_usd.", ready("equity")),
      layer("taji-darkpool.levels", "Off-exchange levels", "taji.profile", "dock", "Notional of the off-exchange prints by price, per New York session.", ready("equity")),
    ],
    panes: [],
  },
  {
    id: "taji-gex",
    name: "GEX",
    layers: [
      layer("taji-gex.walls", "GEX levels", "taji.levels", "above", "Dealer exposure at spot: net, calls, puts, flip, walls, magnet and max pain.", CHAINS, "taji-gex.levels"),
      layer("taji-gex.profile", "GEX profile", "taji.profile", "dock", "Dealer exposure by strike, and by days to expiry, inside a window of spot.", CHAINS, "taji-gex.strikes"),
      layer("taji-gex.curve", "GEX curve", "taji.profile", "dock", "Net dealer exposure at hypothetical spots around spot.", CHAINS),
    ],
    panes: [],
  },
  { id: "taji-sectors", name: "Sector heatmap", layers: [], panes: [{ kind: "taji-sectors.map", label: "Sector heatmap", readiness: ready("index") }] },
];

/** With nothing linked but the keyless sources: crypto's book needs a link too. */
const DEPTH_UNLINKED: Readiness = [...DEPTH.slice(0, 2), { class: "crypto", missing: depth(["alpaca", "ibkr", "robinhood-web"]) }];
export const NOTHING_LINKED_READINESS: Record<string, Readiness> = {
  "taji-orderflow.liquidity": DEPTH_UNLINKED,
  "taji-orderflow.bbo": DEPTH_UNLINKED,
  "taji-orderflow.book": DEPTH_UNLINKED,
};
/** SSGA, which alone serves index members, linked with its data off. */
export const SSGA_OFF_READINESS: Record<string, Readiness> = { "taji-sectors.map": [{ class: "index", missing: [{ product: "constituents", providers: ["ssga"], span: "now" }] }] };

/** The four plugins' rows, a layer's or pane's readiness `over`'s where it names one. */
export function featureRows(over: Record<string, Readiness> = {}) {
  return FEATURES.map((one) => ({
    id: one.id,
    version: "0.1.0",
    source: "build",
    enabled: true,
    reason: null,
    name: one.name,
    free: false,
    kind: "data",
    mark: null,
    claims: [one.id],
    verbs: [],
    nodes: [],
    skill: [],
    indicators: [],
    products: [],
    layers: one.layers.map(({ description: _, readiness, ...decl }) => ({ ...decl, shader: null, style: [], readiness: over[decl.id] ?? readiness })),
    ui:
      one.panes.length === 0
        ? null
        : { frame: `/plugin/${one.id}/frame`, name: one.name, items: [], reads: [], panes: one.panes.map((pane) => ({ ...pane, icon: null, readiness: over[pane.kind] ?? pane.readiness })) },
  }));
}

/** Each layer's `desk/<id>/catalog` row, as `layer_row` words it, its readiness as `featureRows`'. */
export const featureCatalog = (over: Record<string, Readiness> = {}): CatalogRow[] =>
  FEATURES.flatMap((one) =>
    one.layers.map((decl) => ({ definition: decl.id, name: decl.id, title: decl.label, short: decl.label, description: decl.description, category: "Plugins", defaults: {}, schema: null, readiness: over[decl.id] ?? decl.readiness })),
  );
