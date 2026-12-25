// The kernel's stock panes (`engine/crates/taji/src/stock_panes.rs`): the table, a product's rows or a stored table's;
// the card, a study's or a product row's; the profile, a product's latest row as bars by price; the levels, a chart's
// named levels; the view, a tree of parts over kernel reads.
import { ChartSpline, LayoutDashboard, List, Rows3, Table2 } from "lucide-react";
import { Suspense } from "react";
import { definePlugin, late, type PaneProps } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Table = late(() => import("./Table"));
const Card = late(() => import("./Card"));
const Profile = late(() => import("./Profile"));
const Levels = late(() => import("./Levels"));
const View = late(() => import("./View"));
const Eject = late(() => import("./View").then(({ ViewTools }) => ({ default: ViewTools })));
/** Its own boundary: a pane's head has none, so it would take the window down to load. */
const ViewTools = (pane: PaneProps) => (
  <Suspense>
    <Eject {...pane} />
  </Suspense>
);

export default definePlugin({
  id: "stock",
  panes: [
    { kind: "taji.table", label: "Table", Icon: lucide(Table2), link: true, source: "any", Body: Table },
    { kind: "taji.card", label: "Card", Icon: lucide(ChartSpline), link: true, source: "any", Body: Card },
    { kind: "taji.profile", label: "Profile", Icon: lucide(Rows3), source: "any", Body: Profile },
    { kind: "taji.levels", label: "Levels", Icon: lucide(List), source: "any", Body: Levels },
    { kind: "taji.view", label: "View", Icon: lucide(LayoutDashboard), link: true, source: "any", Body: View, Tools: ViewTools },
  ],
});
