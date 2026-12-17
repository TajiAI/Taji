// `pane_gate.sh`'s written pane: its props and the five members `held.ts` holds by name alone, drawn as a table by its
// own `./table`, with the figure the gate plants in `plugin.gatepane.figure`. Version 1 keeps `plugin.gatepane.kept`;
// every version draws what it reads back. `written.ts` writes version 2 with `VERSION` changed. Its count (`usePaneState`) and
// the offset of its 200-row box (`useScrollRegion("Gate rows")`) are carried from one version to the next.
import { useEffect, useState } from "react";
import { definePlugin, keep, read, Refused, setting, useNode, usePaneState, useProduct, useRows, useScrollRegion, type PaneProps } from "@taji/plugin";
import { Table } from "./table";

const VERSION: number = 1;
const KEPT = "plugin.gatepane.kept";

/** A read's state in words: `answered`, `pending`, or `refused <status>`. */
const state = (a: { error: Error | null; pending: boolean }) => (a.error ? `refused ${a.error instanceof Refused ? a.error.status : a.error.message}` : a.pending ? "pending" : "answered");

function Board(p: PaneProps) {
  const news = useProduct<unknown>("news", "symbols=SPY");
  const earnings = useRows("earnings", "symbols=SPY");
  const ui = useNode<unknown>("ui");
  const [settings, setSettings] = useState("pending");
  const [count, setCount] = usePaneState("count", 0);
  const region = useScrollRegion("Gate rows");
  useEffect(() => {
    read("ui/settings").then(
      (map) => setSettings(`answered ${Object.keys(map as object).length} keys`),
      (e: unknown) => setSettings(`refused ${e instanceof Refused ? e.status : String(e)}`),
    );
    if (VERSION === 1) keep(KEPT, "kept by version 1");
  }, []);
  return (
    <>
      <button data-eid="gatepane.bump" onClick={() => setCount((n) => n + 1)}>
        Bump
      </button>
      <div {...region} data-eid="gatepane.rows" style={{ height: 120, overflow: "auto" }}>
        {Array.from({ length: 200 }, (_, i) => (
          <div key={i} style={{ height: 20 }}>
            row {i}
          </div>
        ))}
      </div>
      <Table
        title={`gatepane version ${VERSION}`}
        rows={[
          ["place", p.place],
          ["paneId", String(p.paneId)],
          ["definePlugin", "gatepane.board"],
          ["useProduct news", state(news)],
          ["useRows earnings", state(earnings)],
          ["useNode ui", state(ui)],
          ["read ui/settings", settings],
          ["kept", setting(KEPT, "nothing kept")],
          ["figure", String(setting("plugin.gatepane.figure", "none"))],
          ["count", String(count)],
        ]}
      />
    </>
  );
}

export default definePlugin({ id: "gatepane", panes: [{ kind: "gatepane.board", label: "Board", Body: Board }] });
