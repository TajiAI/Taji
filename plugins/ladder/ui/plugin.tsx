// The ladder: the DOM as a pane, by the kernel's `ladder` kind.
import { Rows3 } from "lucide-react";
import { lazy } from "react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Ladder = lazy(() => import("./Ladder"));
const Preview = lazy(() => import("./Preview"));

export default definePlugin({
  id: "ladder",
  panes: [{ kind: "ladder", label: "Ladder", Icon: lucide(Rows3), Preview, size: { min: { w: 220, h: 200 } }, link: true, Body: Ladder }],
});
