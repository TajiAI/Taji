// The kernel's stock panes (`engine/crates/taji/src/stock_panes.rs`): the table, a product's rows or a stored table's;
// the card, a study's or a product row's; the profile, a product's latest row as bars by price; the levels, a chart's
// named levels.
import { ChartSpline, List, Rows3, Table2 } from "lucide-react";
import { lazy } from "react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Table = lazy(() => import("./Table"));
const Card = lazy(() => import("./Card"));
const Profile = lazy(() => import("./Profile"));
const Levels = lazy(() => import("./Levels"));

export default definePlugin({
  id: "stock",
  panes: [
    { kind: "taji.table", label: "Table", Icon: lucide(Table2), link: true, Body: Table },
    { kind: "taji.card", label: "Card", Icon: lucide(ChartSpline), link: true, Body: Card },
    { kind: "taji.profile", label: "Profile", Icon: lucide(Rows3), Body: Profile },
    { kind: "taji.levels", label: "Levels", Icon: lucide(List), Body: Levels },
  ],
});
