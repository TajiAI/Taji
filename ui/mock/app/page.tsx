// The plugin the `page-pane` scenes register (`main.ts`): a compiled-in plugin whose page's entry opens its pane, over no
// read.
import { FileText } from "lucide-react";
import { definePlugin } from "@taji/plugin";
import { lucide } from "@taji/kit/ui/lucide";

function Sample() {
  return (
    <div data-eid="sample.page" style={{ padding: "var(--sp-24)", color: "var(--ink)" }}>
      <h2 style={{ fontSize: "var(--fs-title)", fontWeight: 500, marginBottom: "var(--sp-8)" }}>Sample page</h2>
      <p style={{ fontSize: "var(--fs-body)", color: "var(--ink-2)" }}>A compiled-in plugin's page, drawn as a pane.</p>
    </div>
  );
}

export default definePlugin({
  id: "sample",
  pages: [{ id: "sample", label: "Sample", order: 10, pane: "sample.page" }],
  panes: [{ kind: "sample.page", label: "Sample", Icon: lucide(FileText), size: { w: 960, h: 640, min: { w: 480, h: 320 } }, Body: Sample }],
});
