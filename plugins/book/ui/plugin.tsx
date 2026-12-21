// The book: the toolbar's Trade group (the book chip) and the Positions and orders pane.
import { BookOpen } from "lucide-react";
import { definePlugin, late, type ToolbarProps } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";
import BookChip from "./BookChip";

// Loaded when first shown: the window's first load stays without them.
const Preview = late(() => import("./Preview"));
const Trading = late(() => import("./Trading"));

/** The book chip: every account of the stage at a glance, its popover each account and where orders go. */
function Tools({ link, linkRefused, onView }: ToolbarProps) {
  return <BookChip link={link} refused={linkRefused} onView={onView} />;
}

export default definePlugin({
  id: "book",
  panes: [{ kind: "book", label: "Positions and orders", Icon: lucide(BookOpen), Preview, size: { min: { w: 360, h: 120 } }, link: true, Body: Trading }],
  fills: [{ slot: "toolbar.trade@1", order: 10, Body: Tools }],
});
