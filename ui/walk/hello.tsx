// The `hello` plugin's page (`plugins/hello`, composed by
// `engine/crates/taji-open/examples/hello.rs`): one view that reads the plugin's
// node and posts its verb. Built into its own bundle by `plugin_gate.sh`
// (`TAJI_UI_PLUGINS=ui/walk/hello.tsx`).
import { Hand } from "lucide-react";
import { definePlugin, invalidate, useNode, verb } from "@taji/plugin";

function HelloPage() {
  const hello = useNode<{ waves: number }>("hello");
  return (
    <div className="pg" data-eid="hello.page" style={{ padding: 24 }}>
      <h1 style={{ fontSize: 16, marginBottom: 12 }}>Hello</h1>
      <p data-eid="hello.waves">{hello.data ? `${hello.data.waves} waves` : hello.error ? "no hello node" : "…"}</p>
      <button
        type="button"
        data-eid="hello.wave"
        style={{ marginTop: 12 }}
        onClick={() => void verb("hello/wave", {}).then(() => invalidate("hello"))}
      >
        Wave
      </button>
    </div>
  );
}

export default definePlugin({ id: "hello", pages: [{ id: "hello", label: "Hello", order: 10, Icon: () => <Hand size={28} strokeWidth={1.5} absoluteStrokeWidth />, Body: HelloPage }] });
