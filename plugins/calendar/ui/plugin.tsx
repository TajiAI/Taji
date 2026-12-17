// The Calendar: a pane.
import { CalendarDays } from "lucide-react";
import { lazy } from "react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Calendar = lazy(() => import("./Calendar"));
const Preview = lazy(() => import("./Preview"));

export default definePlugin({ id: "calendar", panes: [{ kind: "calendar", label: "Calendar", Icon: lucide(CalendarDays), Preview, Body: Calendar }] });
