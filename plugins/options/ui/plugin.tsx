// The Option chain pane.
import { ChartNoAxesCombined } from "lucide-react";
import { lazy } from "react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Options = lazy(() => import("./Options"));
const Preview = lazy(() => import("./Preview"));

export default definePlugin({ id: "options", panes: [{ kind: "chain", label: "Option chain", Icon: lucide(ChartNoAxesCombined), Preview, size: { min: { w: 480, h: 200 } }, link: true, Body: Options }] });
