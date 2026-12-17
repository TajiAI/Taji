// Connections' showcase cards: `ShowCard`, the nested shell each card wears, and the Brokerages and Market data cards,
// their provider rows in the kernel's order, each row's trailing slot the first state of its table that holds (spec
// "Provider row states"), all off `link`, `link/forms`, `flows`, `data/freshness`, `data/panels` and the root `plugins`.
import { useEffect, useState, type ReactNode } from "react";
import { useNode, type LinkNode } from "@taji/plugin";
import { rowsState } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { Button } from "@taji/kit/liquikit/button";
import Said, { useSaid } from "@taji/kit/ui/Said";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { delayOf, type FreshRow } from "@taji/kit/connections/fresh";
import { openLink } from "../link/Sheet";
import Ask, { useAgents } from "../link/Ask";
import { handedOf, type FlowsNode, type Hand } from "../link/flows";
import type { LinkForm } from "../link/forms";
import { aboutOf, accountsOf, formFor, stagesOf, type PanelsNode, type PluginKind, type ProviderRow } from "./model";
import RowState, { HandRow } from "./RowState";
import Row, { ProviderLogo } from "./Row";

type Card = components["schemas"]["PluginCard"];
export type Carded = PluginKind & { name?: string; card?: Card | null };

/** The keyless sources the free line names before "and K more". */
const NAMED = 3;

/** A card: the outer shell, then the inner card holding the title row (its `h2` and the optional act), `say`, the rows
 *  and the picture. */
export function ShowCard({ eid, title, say, act, children, picture }: { eid: string; title: string; say: ReactNode; act?: ReactNode; children: ReactNode; picture?: ReactNode }) {
  return (
    <section className="show" data-eid={eid}>
      <div className="show-in">
        <div className="show-head">
          <h2>{title}</h2>
          {act}
        </div>
        {say}
        {children}
        {picture}
      </div>
    </section>
  );
}

/** What the cards read beside their rows. */
export type CardsData = {
  rows: ProviderRow[] | null;
  link: LinkNode | undefined;
  forms: LinkForm[];
  formsRefused: { message: string } | null;
  plugins: Carded[] | undefined;
  panels: PanelsNode | undefined;
  fresh: FreshRow[];
  onOpen: (key: string) => void;
};

/** The rows, their refusal in their place, or their frame pending (the stall gate's pending selector). */
function Rows({ data, some }: { data: CardsData; some: ProviderRow[] }) {
  if (data.formsRefused) return <p className="cx-refused">Taji could not read its link forms: {data.formsRefused.message}</p>;
  if (data.rows === null) return <div className="cx-rows" data-pending="" />;
  return (
    <div className="cx-rows">
      {some.map((row) => (
        <ProviderLine key={row.key} row={row} data={data} />
      ))}
    </div>
  );
}

function ProviderLine({ row, data, keyless }: { row: ProviderRow; data: CardsData; keyless?: boolean }) {
  const { link, forms, plugins, panels, fresh } = data;
  const flows = useNode<FlowsNode>("flows").data;
  const card = plugins?.find((one) => one.id === row.key)?.card ?? null;
  const stages = stagesOf(link, row.key, forms);
  const state = rowsState(accountsOf(link, row.key));
  const inFlight = link?.linking?.verb != null && link.linking.record === row.key;
  const hand = handedOf(flows, row.key);
  const delay = delayOf(fresh, row.key);
  const env = link?.venues?.[row.key]?.source === "env";

  const about = row.unseated ?? (keyless ? (row.on ? "On" : "Off") : (card?.value ?? (panels ? aboutOf(panels, row.key) : "")));
  const sub = env ? [about, "Set in the environment"].filter(Boolean).join(" · ") : about;
  const sealed = stages.filter((stage) => stage.sealed).map((stage) => (stage.env === "paper" ? "Paper" : "Live"));
  const words = row.linked ? sealed : [card?.cost, card?.needs, card?.feed].filter((one): one is string => !!one);
  const chips =
    words.length || delay ? (
      <>
        {words.map((chip) => (
          <span key={chip} className={chip === "Live" ? "acc-chip live" : "acc-chip"}>
            {chip}
          </span>
        ))}
        {delay && <DelayedChip eid={`prov.${row.key}.delayed`} delay={delay} />}
      </>
    ) : null;

  const form = stages.length ? formFor(row.key, stages[0]!.env, forms) : row.form;
  const trailing = row.unseated ? (
    <RowState state="not_running" />
  ) : hand ? (
    <HandRow flow={hand} />
  ) : inFlight || state === "connecting" ? (
    <RowState state="connecting" />
  ) : state === "locked" || state === "failed" ? (
    <RowState state={state} />
  ) : row.linked && row.form && !row.on ? (
    <span className="cx-off">Data off</span>
  ) : row.linked && row.form ? (
    <RowState state="bound" />
  ) : form ? (
    <Button
      variant="glass"
      size="small"
      data-eid={`prov.${row.key}.link`}
      data-form={form}
      aria-label={`Link ${row.label}`}
      onClick={(event) => {
        event.stopPropagation();
        openLink(form);
      }}
    >
      Link
    </Button>
  ) : null;

  return (
    <Row
      eid={`prov.${row.key}`}
      logo={<ProviderLogo provider={row.key} />}
      name={row.label}
      sub={sub || undefined}
      chips={chips}
      trailing={trailing}
      // An unlinked provider has no page yet.
      onOpen={row.linked ? () => data.onOpen(row.key) : undefined}
    />
  );
}

/** Ask while the kernel's `first` flow serves a prompt and nothing is handed; once handed, its pill. Ask's 200 is held
 *  until the read serves a hand: a second press while `changed flows` is in flight would start a second chat. */
function useAgentAct(onAgent: () => void, say: (text: string) => void): ReactNode {
  const flows = useNode<FlowsNode>("flows").data;
  const first = flows?.first;
  const agents = useAgents(first);
  const [held, hold] = useState<Hand | null>(null);
  const anyHanded = flows !== undefined && Object.values(flows).some((flow) => flow.hand);
  useEffect(() => {
    if (anyHanded) hold(null);
  }, [anyHanded]);
  // One pill: a hand-off on a provider's own flow stands on its row, so the card draws none.
  if (first?.hand) return <HandRow flow={first} onPress={onAgent} />;
  if (!first || anyHanded) return null;
  if (held) return <HandRow flow={{ ...first, hand: held }} onPress={onAgent} />;
  if (!agents?.length) return null;
  return (
    <Ask
      flow={first}
      rows={agents}
      eid="first.agent"
      onRefused={say}
      onAsked={(hand) => {
        hold(hand);
        onAgent();
      }}
    />
  );
}

export function Brokerages({ data, onAgent }: { data: CardsData; onAgent: () => void }) {
  const [said, say] = useSaid();
  const act = useAgentAct(onAgent, say);
  const some = (data.rows ?? []).filter((row) => row.kind === "venue" && row.form !== null);
  return (
    <ShowCard
      eid="cx.brokerages"
      title="Brokerages"
      act={act && <span className="show-act">{act}</span>}
      say={
        <Said as="p" className="show-say" said={said}>
          Trade from Taji. Their market data comes along.
        </Said>
      }
    >
      <Rows data={data} some={some} />
    </ShowCard>
  );
}

export function MarketData({ data, onCompare }: { data: CardsData; onCompare: () => void }) {
  const [shown, setShown] = useState(false);
  const all = data.rows ?? [];
  const some = all.filter((row) => row.kind === "data" && row.form !== null);
  // Venues with no form (Coinbase, Kraken) serve free market data too.
  const free = all.filter((row) => row.form === null);
  const on = free.filter((row) => row.linked && row.on).map((row) => row.label);
  const more = on.length - NAMED;
  return (
    <ShowCard
      eid="cx.data"
      title="Market data"
      act={
        <Button variant="glass" size="small" className="show-act" data-eid="prov.compare" onClick={onCompare}>
          Compare coverage
        </Button>
      }
      say={<p className="show-say">Data only. No orders, no account access.</p>}
    >
      <Rows data={data} some={some} />
      {data.rows !== null && !data.formsRefused && free.length > 0 && (
        <>
          <p className="cx-free" data-eid="cx.data.free">
            <span>
              {on.length} free {on.length === 1 ? "source" : "sources"} on{on.length > 0 && `: ${on.slice(0, NAMED).join(", ")}`}
              {more > 0 && ` and ${more} more`}
            </span>
            <button type="button" className="cx-show" data-eid="cx.data.free.show" aria-expanded={shown} onClick={() => setShown((was) => !was)}>
              {shown ? "Hide" : "Show"}
            </button>
          </p>
          {shown && (
            <div className="cx-rows" data-eid="cx.data.free.list">
              {free.map((row) => (
                <ProviderLine key={row.key} row={row} data={data} keyless />
              ))}
            </div>
          )}
        </>
      )}
    </ShowCard>
  );
}
