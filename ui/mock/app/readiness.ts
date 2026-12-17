// The four feature plugins' `GET /read/plugins` rows with the `readiness` the kernel serves for them, and their layers'
// catalog rows. Each layer is its manifest's (`manifests.ts`); each readiness is the kernel's against `data-coverage.json`'s
// links, a scene's other links passing theirs as `over`.
import type { Readiness } from "@taji/kit/connections/readiness";
import type { CatalogRow } from "../../../plugins/chart/ui/Catalog";
import { layerDecl, pluginRow } from "./manifests";

/** A layer by id, its catalog `about` and the readiness staged for it. */
type Layer = { id: string; about: string; readiness: Readiness };
type Feature = { id: string; layers: Layer[]; panes: { kind: string; label: string; readiness: Readiness }[] };

/** A class's row, its `sentence` and `short` as the kernel words them (`plugin/readiness.rs`'s `words`) against `data-coverage.json`'s links. */
const row = (cls: string, missing: Readiness[number]["missing"], sentence: string, short: string) => ({ class: cls, missing, sentence, short });
/** Ready on each of `classes`, the sentence and short line naming who is asked. */
const ready = (said: string, short: string, ...classes: string[]): Readiness => classes.map((cls) => row(cls, [], said, short));
const depth = (providers: string[]) => [{ product: "depth", providers, span: "live" }];
/** The order book layers' with no linked provider serving equities' or futures' book live; crypto's Alpaca serves. */
const DEPTH: Readiness = [
  row("equity", depth(["ibkr", "robinhood-agentic", "robinhood-web", "schwab", "tradestation"]), "Needs order book on equities: link Interactive Brokers, Robinhood Agentic, Robinhood Web, Schwab or TradeStation", "Needs a source · Interactive Brokers, Robinhood Agentic +3"),
  row("future", depth(["ibkr", "robinhood-web", "tradestation"]), "Needs order book on futures: link Interactive Brokers, Robinhood Web or TradeStation", "Needs a source · Interactive Brokers, Robinhood Web +1"),
  row("crypto", [], "Ready: order book from Alpaca", "Ready · Alpaca"),
];
const TRADES: Readiness = [row("equity", [], "Ready: trades from Alpaca or Yahoo Finance", "Ready · Alpaca, Yahoo Finance"), row("future", [{ product: "trades", providers: ["ibkr", "massive", "tradestation"], span: "live" }], "Needs trades on futures: link Interactive Brokers, Massive or TradeStation", "Needs a source · Interactive Brokers, Massive +1"), row("crypto", [], "Ready: trades from Alpaca", "Ready · Alpaca")];
const DARK = ready("Ready: trades from Alpaca", "Ready · Alpaca", "equity");
const CHAINS = ready("Ready: option chains from Alpaca or Yahoo Finance", "Ready · Alpaca, Yahoo Finance", "option");
const layer = (id: string, about: string, readiness: Readiness): Layer => ({ id, about, readiness });

const FEATURES: Feature[] = [
  {
    id: "taji-orderflow",
    layers: [
      layer("taji-orderflow.liquidity", "A liquidity heatmap: the peak resting size at every price of the book, both sides.", DEPTH),
      layer("taji-orderflow.prints", "Every print, sized and sided.", TRADES),
      layer("taji-orderflow.bbo", "The best bid and ask at each second's close.", DEPTH),
      layer("taji-orderflow.footprint", "Each second's traded size at every price, by side: summed into a chart's bars.", TRADES),
      layer("taji-orderflow.book", "The book at each second's close: bids positive, asks negative.", DEPTH),
    ],
    panes: [],
  },
  {
    id: "taji-darkpool",
    layers: [
      layer("taji-darkpool.prints", "Off-exchange prints of at least min_usd.", DARK),
      layer("taji-darkpool.levels", "Notional of the off-exchange prints by price, per New York session.", DARK),
    ],
    panes: [],
  },
  {
    id: "taji-gex",
    layers: [
      layer("taji-gex.walls", "Dealer exposure at spot: net, calls, puts, flip, walls, magnet and max pain.", CHAINS),
      layer("taji-gex.profile", "Dealer exposure by strike, and by days to expiry, inside a window of spot.", CHAINS),
      layer("taji-gex.curve", "Net dealer exposure at hypothetical spots around spot.", CHAINS),
    ],
    panes: [],
  },
  { id: "taji-sectors", layers: [], panes: [{ kind: "taji-sectors.map", label: "Sector heatmap", readiness: ready("Ready: index members from SSGA", "Ready · SSGA", "index") }] },
];

/** With nothing linked but the keyless sources: crypto's book needs a link too. */
const DEPTH_UNLINKED: Readiness = [...DEPTH.slice(0, 2), row("crypto", depth(["alpaca", "ibkr", "robinhood-web"]), "Needs order book on crypto: link Alpaca, Interactive Brokers or Robinhood Web", "Needs a source · Alpaca, Interactive Brokers +1")];
export const NOTHING_LINKED_READINESS: Record<string, Readiness> = {
  "taji-orderflow.liquidity": DEPTH_UNLINKED,
  "taji-orderflow.bbo": DEPTH_UNLINKED,
  "taji-orderflow.book": DEPTH_UNLINKED,
};
/** SSGA, which alone serves index members, linked with its data off. */
export const SSGA_OFF_READINESS: Record<string, Readiness> = { "taji-sectors.map": [row("index", [{ product: "constituents", providers: ["ssga"], span: "now" }], "Needs index members on indexes: turn on SSGA", "Needs a source · SSGA")] };

/** The four plugins' rows, a layer's or pane's readiness `over`'s where it names one. */
export function featureRows(over: Record<string, Readiness> = {}) {
  return FEATURES.map((one) => {
    const row = pluginRow(one.id, { layers: one.layers.map((each) => each.id), products: [], readiness: Object.fromEntries(one.layers.map((each) => [each.id, over[each.id] ?? each.readiness])) });
    return {
      ...row,
      source: "build",
      ui:
        one.panes.length === 0
          ? null
          : { frame: `/plugin/${one.id}/frame`, name: row.name, items: [], reads: [], panes: one.panes.map((pane) => ({ ...pane, icon: null, readiness: over[pane.kind] ?? pane.readiness })) },
    };
  });
}

/** Each layer's `desk/<id>/catalog` row, as `layer_row` words it, its readiness as `featureRows`'. */
export const featureCatalog = (over: Record<string, Readiness> = {}): CatalogRow[] =>
  FEATURES.flatMap((one) =>
    one.layers.map(({ id, about, readiness }) => {
      const decl = layerDecl(id);
      return {
        id,
        kind: "layer",
        title: decl.label,
        about,
        origin: "taji",
        needs: [],
        schema: null,
        indicator: { name: id, short: decl.label, category: "Plugins", defaults: {}, plots: [] },
        readiness: over[id] ?? readiness,
        streams: decl.streams,
      };
    }),
  );
