// The Calendar: a pane.
import { CalendarDays } from "lucide-react";
import { definePlugin, late } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Calendar = late(() => import("./Calendar"));
const Preview = late(() => import("./Preview"));

export default definePlugin({ id: "calendar", panes: [{ kind: "calendar", label: "Calendar", Icon: lucide(CalendarDays), Preview, source: "economic", Body: Calendar }] });
