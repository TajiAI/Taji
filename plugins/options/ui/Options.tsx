// The Option chain pane: Chain, Strategy builder, Strategy finder, Volatility and Volume are live; a reopen lands on the
// mode last shown (the window's setting). The underlying, an item (`kind:text`), is the window's setting too: the chart's
// symbol at the first open, then the last picked. Linked to a chart's group, the underlying is that chart's and a pick
// moves it. The finder's Edit strategy stages the draft.
import { Tabs } from "@base-ui/react/tabs";
import { lazy, Suspense, useEffect, useMemo, useState, type ComponentType } from "react";
import { keep, setSymbol, setting, useNode, type PaneProps } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { useCompact } from "@taji/kit/shell/compact";
import { Button } from "@taji/kit/liquikit/button";
import Builder from "./Builder";
import ChainMode from "./ChainMode";
import FinderMode from "./FinderMode";
import { MODE_KEY, UNDERLYING_KEY } from "./model";
import "./options.css";

const MODES = [
  { id: "chain", name: "Chain" },
  { id: "builder", name: "Strategy builder" },
  { id: "finder", name: "Strategy finder" },
  { id: "volatility", name: "Volatility" },
  { id: "volume", name: "Volume" },
] as const;
// Loaded when picked: the window's first load stays without them.
const LATE = { volatility: () => import("./Volatility"), volume: () => import("./Volume") };

type ModeProps = { chart: string | null; underlying: string; onUnderlying: (item: string) => void };

// A lazy component keeps its first result, so a chunk that failed stands in a Try again that builds it anew.
function Late({ mode, ...props }: { mode: keyof typeof LATE } & ModeProps) {
  const [attempt, setAttempt] = useState(0);
  const Mode = useMemo(
    () =>
      lazy<ComponentType<ModeProps>>(() =>
        LATE[mode]().catch(() => ({
          default: () => (
            <div className="ox-said" role="alert" data-eid="options.failed">
              <p>This tab did not load.</p>
              <Button type="button" onClick={() => setAttempt(attempt + 1)} data-eid="options.retry">
                Try again
              </Button>
            </div>
          ),
        })),
      ),
    [mode, attempt],
  );
  return (
    <Suspense>
      <Mode {...props} />
    </Suspense>
  );
}

export default function Options({ chart, linked }: PaneProps) {
  const seen = useNode<{ symbol: string | null; instrument?: { underlying?: string } | null }>(chart ? `${chart}/view` : null).data;
  const [own, setUnderlying] = useState<string | null>(() => setting<string | null>(UNDERLYING_KEY, null));
  const charted = seen?.instrument?.underlying ?? seen?.symbol ?? null;
  const underlying = linked ? charted : own;
  // The first open takes the chart's item, an option's underlying (no index → optionable underlying mapping is known to Taji).
  useEffect(() => {
    if (!linked && own === null && charted) pick(charted);
  }, [linked, own, charted]);
  const pick = (item: string) => {
    if (linked) return void (chart && send(setSymbol(chart, item)));
    setUnderlying(item);
    keep(UNDERLYING_KEY, item);
  };

  const [shown, setShownNow] = useState<string>(() => {
    const kept = setting<unknown>(MODE_KEY, "chain");
    return MODES.some((mode) => mode.id === kept) ? (kept as string) : "chain";
  });
  const setShown = (mode: string) => {
    setShownNow(mode);
    keep(MODE_KEY, mode);
  };

  return (
    <div className="ox" data-eid="options" data-compact={useCompact() ?? undefined} role="region" aria-label="Options">
      <Tabs.Root className="ox-content" value={shown} onValueChange={(next: string) => setShown(next)}>
        <Tabs.List className="ox-modes" aria-label="Options mode">
          {MODES.map((mode) => (
            <Tabs.Tab key={mode.id} value={mode.id} className="ox-chip" data-eid={`options.mode.${mode.id}`}>
              {mode.name}
            </Tabs.Tab>
          ))}
        </Tabs.List>
        {underlying !== null && shown === "chain" && <ChainMode key={underlying} chart={chart} underlying={underlying} onUnderlying={pick} />}
        {underlying !== null && shown === "builder" && <Builder chart={chart} underlying={underlying} onUnderlying={pick} />}
        {underlying !== null && shown === "finder" && <FinderMode chart={chart} underlying={underlying} onUnderlying={pick} onEdited={() => setShown("builder")} />}
        {underlying !== null && (shown === "volatility" || shown === "volume") && <Late key={shown} mode={shown} chart={chart} underlying={underlying} onUnderlying={pick} />}
      </Tabs.Root>
    </div>
  );
}
