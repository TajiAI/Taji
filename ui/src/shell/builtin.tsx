// The window's own contribution, registered before every plugin's (`app.tsx`): the Order ticket and Agent panes.
import { ReceiptText } from "lucide-react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";
import { TicketBody } from "../trade/Ticket";
import { agentPane } from "../agent/plugin";

/** The Order ticket card in the Add pane gallery: Sell and Buy halves, order-type tabs, two fields and the place button. */
function Preview() {
  return (
    <svg viewBox="0 0 220 96" width="100%" height="100%" aria-hidden="true">
      <rect x={16} y={6} width={92} height={20} rx={4} style={{ fill: "var(--sell-tint)" }} />
      <rect x={22} y={13} width={22} height={5} rx={2.5} style={{ fill: "var(--down)" }} />
      <rect x={112} y={6} width={92} height={20} rx={4} style={{ fill: "var(--buy-tint)" }} />
      <rect x={176} y={13} width={22} height={5} rx={2.5} style={{ fill: "var(--accent)" }} />
      <line x1={16} x2={204} y1={35} y2={35} style={{ stroke: "var(--surface-2)", strokeWidth: 2 }} />
      <rect x={16} y={34} width={52} height={2} rx={1} style={{ fill: "var(--accent)" }} />
      <rect x={16} y={42} width={188} height={13} rx={3} style={{ fill: "none", stroke: "var(--line-control)" }} />
      <rect x={22} y={46.5} width={44} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
      <rect x={16} y={60} width={188} height={13} rx={3} style={{ fill: "none", stroke: "var(--line-control)" }} />
      <rect x={22} y={64.5} width={32} height={4} rx={2} style={{ fill: "var(--ink-3)" }} />
      <rect x={16} y={78} width={188} height={14} rx={5} style={{ fill: "var(--accent)" }} />
    </svg>
  );
}

export default definePlugin({
  id: "shell",
  panes: [{ kind: "ticket", label: "Order ticket", Icon: lucide(ReceiptText), Preview, Body: TicketBody }, agentPane],
});
