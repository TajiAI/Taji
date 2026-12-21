// `pane_gate.sh`'s draft (`verb/plugins/gatedraft/provisional`): its version's words beside a count `usePaneState` carries.
import { definePlugin, usePaneState } from "@taji/plugin";
import { Section, Stat } from "@taji/plugin/kit";

const VERSION: number = 1;

function Draft() {
  const [count, setCount] = usePaneState("count", 0);
  return (
    <Section title="Draft">
      <p data-eid="gatedraft.title">gatedraft version {VERSION}</p>
      <button type="button" data-eid="gatedraft.bump" onClick={() => setCount((n) => n + 1)}>
        Bump
      </button>
      <span data-eid="gatedraft.count">{count}</span>
      <Stat label="Count" value={String(count)} />
    </Section>
  );
}

export default definePlugin({ id: "gatedraft", panes: [{ kind: "gatedraft.pane", label: "Gate draft", Body: Draft }] });
