// A fork of Taji's option pane, written as your agent's plugin: the built-in's modes (Chain, Strategy builder, Strategy
// finder, Volatility, Volume) from the same files over the same reads. A Bid or Ask in Chain stages a one-leg draft in
// Taji's ticket; the fork never sends it, sending is yours there. The kernel sets `ID` to the fork's id when it forks.
import { useState } from "react";
import { definePlugin, draft, keep, pickSymbol, Refused, refusalLine, say, setChartSymbol, setting, STAGE_LOADING, trackTerms, useDisplayTz, useNode, usePickedAccount, useProduct, useStage, type PaneProps } from "@taji/plugin";
import { Tabs } from "@taji/plugin/kit";
import Builder from "./Builder";
import { ChainTable, useChainView } from "./chain";
import { draftRefusal } from "./door";
import { singleStage } from "./draft";
import FinderMode from "./FinderMode";
import { price } from "./model";
import { Strip, type StatRead } from "./strip";
import Volatility from "./Volatility";
import Volume from "./Volume";
import "./chain.css";
import "./finder.css";
import "./options.css";
import "./strategy.css";
import "./surface.css";

const ID = "__ID__";
const UNDERLYING = `plugin.${ID}.underlying`;
const MODE = `plugin.${ID}.mode`;
const LABEL = (act: "Buy" | "Sell", occ: string, px: number) => `${act} ${occ} at ${price(px)}: stage in your ticket`;
const NONE = new Map<string, "Buy" | "Sell">();
const MODES = [
  { id: "chain", name: "Chain" },
  { id: "builder", name: "Strategy builder" },
  { id: "finder", name: "Strategy finder" },
  { id: "volatility", name: "Volatility" },
  { id: "volume", name: "Volume" },
] as const;

/** A refusal in its own words. */
const wordsOf = (error: unknown) => (error instanceof Refused ? refusalLine(error.status, error.body) : error instanceof Error ? error.message : String(error));

/** The `statistics` strip for `item`: the read's refusal in its own words where it is refused. */
function Stats({ item }: { item: string }) {
  const read = useProduct<StatRead>("statistics", `symbols=${encodeURIComponent(item)}`);
  const zone = useDisplayTz();
  if (read.error)
    return (
      <p className="oxs oxs-need" data-eid="options.stats.refused">
        {wordsOf(read.error)}
      </p>
    );
  return <Strip read={read.data ?? null} ready={null} sources={[]} zone={zone} now={Date.now()} />;
}

function Chain({ item, onPick }: { item: string; onPick: (item: string) => void }) {
  const view = useChainView(item);
  const stage = useStage();
  const rule = usePickedAccount("option");
  const [said, setSaid] = useState<string | null>(null);
  const quoted = async (occ: string, side: "Buy" | "Sell") => {
    if (stage === null) return setSaid(STAGE_LOADING);
    if (rule === null) return setSaid(`No ${stage} account trades options`);
    const body = singleStage(view.rowOf(occ), side, stage === "live", trackTerms());
    if (body === null) return setSaid(`No quote for ${occ}`);
    const answer = await draft(rule.id, "stage", body);
    setSaid(answer.status === 200 ? "Staged in your ticket" : draftRefusal(answer.status, answer.body));
  };
  return (
    <ChainTable
      view={view}
      staged={NONE}
      held={null}
      label={LABEL}
      onQuote={(occ, side) => void quoted(occ, side)}
      onSearch={() => void pickSymbol().then((picked) => picked && onPick(picked))}
      stats={
        <>
          <Stats item={item} />
          <p className="oxs oxs-note" data-eid="options.fork.note">
            Bid and Ask stage in your ticket; sending is yours there.
          </p>
        </>
      }
    >
      {said && <p className="ox-said">{said}</p>}
    </ChainTable>
  );
}

/** The underlying: the linked chart's (an option's underlying), a pick setting that chart; unlinked, the pane's own pick, the chart's until there is one. */
function Body({ chart, linked }: PaneProps) {
  const seen = useNode<{ symbol: string | null; instrument?: { underlying?: string } | null }>(chart ? `${chart}/view` : null).data;
  const [own, setOwn] = useState<string | null>(() => setting<string | null>(UNDERLYING, null));
  const charted = seen?.instrument?.underlying ?? seen?.symbol ?? null;
  const item = linked ? charted : (own ?? charted);
  const pick = (next: string) => {
    if (linked) return void setChartSymbol(next).catch((error: unknown) => say(wordsOf(error)));
    setOwn(next);
    keep(UNDERLYING, next);
  };
  const [shown, setShownNow] = useState<string>(() => {
    const kept = setting<unknown>(MODE, "chain");
    return MODES.some((mode) => mode.id === kept) ? (kept as string) : "chain";
  });
  const setShown = (mode: string) => {
    setShownNow(mode);
    keep(MODE, mode);
  };
  return (
    <div className="ox" data-eid="options" role="region" aria-label="Options">
      <Tabs.Root className="ox-content" value={shown} onValueChange={(next: string) => setShown(next)}>
        <Tabs.List className="ox-modes" aria-label="Options mode">
          {MODES.map((mode) => (
            <Tabs.Tab key={mode.id} value={mode.id} className="ox-chip" data-eid={`options.mode.${mode.id}`}>
              {mode.name}
            </Tabs.Tab>
          ))}
        </Tabs.List>
        {item !== null && shown === "chain" && <Chain key={item} item={item} onPick={pick} />}
        {item !== null && shown === "builder" && <Builder underlying={item} onUnderlying={pick} />}
        {item !== null && shown === "finder" && <FinderMode underlying={item} onUnderlying={pick} onEdited={() => setShown("builder")} />}
        {item !== null && shown === "volatility" && <Volatility underlying={item} onUnderlying={pick} />}
        {item !== null && shown === "volume" && <Volume underlying={item} onUnderlying={pick} />}
      </Tabs.Root>
    </div>
  );
}

export default definePlugin({ id: ID, panes: [{ kind: `${ID}.chain`, label: "My option chain", size: { min: { w: 480, h: 200 } }, link: true, Body }] });
