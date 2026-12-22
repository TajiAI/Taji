// Connections' showcase cards: `ShowCard`, the nested shell each card wears; the Your agent hero (AgentApps.tsx's rows
// beside the sample desk); Brokerages and Market data, their provider rows in the kernel's order, each row's trailing
// slot the first state of its table that holds (spec "Provider row states"), off `link`, `link/forms`, `flows`,
// `data/freshness`, `data/panels` and the root `plugins`; Channels (Channels.tsx's rows) and Your phone (Remote.tsx's).
// Each ends in its picture (Pictures.tsx).
import { useEffect, useState, type ReactNode } from "react";
import { useNode, verb, type LinkNode } from "@taji/plugin";
import { rowsState } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { Button } from "@taji/kit/liquikit/button";
import Said, { useSaid } from "@taji/kit/ui/Said";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import type { Freshness, FreshRow } from "@taji/kit/connections/fresh";
import { openLink } from "../link/Sheet";
import Ask, { useAgents } from "../link/Ask";
import { handedOf, type FlowsNode, type Hand } from "../link/flows";
import type { FormsNode, LinkForm } from "../link/forms";
import { useCompact } from "@taji/kit/shell/compact";
import Preview from "../first/Preview";
import AgentApps from "./AgentApps";
import { useConnectedApp, type Platform } from "./apps";
import Channels, { useChannels } from "./Channels";
import Remote, { type RemoteNode } from "./Remote";
import { Alert, Feeds, PhonePicture, Positions } from "./Pictures";
import { aboutOf, accountsOf, brokerages, CLASSES, doorOf, stagesOf, type PanelsNode, type PluginKind, type ProviderRow } from "./model";
import RowState, { HandRow, Unseated } from "./RowState";
import Row, { ProviderLogo, RowList } from "./Row";
import { refusedLine } from "./Matrix";
import { switchData } from "./Provider";
import { refusalLine } from "@taji/kit/trade/refusal";

type Card = components["schemas"]["PluginCard"];
export type Carded = PluginKind & { name?: string; card?: Card | null };

/** The keyless sources the free line names before "and K more". */
const NAMED = 3;

/** A card: the outer shell, then the inner card holding the title row (its `h2` and the optional act), `say`, the rows
 *  and the picture, which bleeds to the inner card's sides and foot. `wide` spans the bento's two columns; `beside` sets
 *  the picture to the right of the rest (the hero), under it in one column. */
export function ShowCard(props: { eid: string; title: string; say: ReactNode; act?: ReactNode; children: ReactNode; picture?: ReactNode; wide?: boolean; beside?: boolean }) {
  const { eid, title, say, act, children, picture, wide, beside } = props;
  return (
    <section className={["show", wide && "wide", beside && "beside"].filter(Boolean).join(" ")} data-eid={eid}>
      <div className="show-in">
        <div className="show-main">
          <div className="show-head">
            <h2>{title}</h2>
            {act}
          </div>
          {say}
          {children}
        </div>
        {picture}
      </div>
    </section>
  );
}

/** The hero: the user's agent apps, and the sample desk named for the first connected one; not drawn where this build
 *  lists no platform (`agent` with no `taji-register`), nor its picture on a phone, so the rows come first. */
export function AgentCard() {
  const platforms = useNode<{ platforms: Platform[] | null }>("agent").data?.platforms;
  const connected = useConnectedApp();
  const compact = useCompact() !== null;
  if (platforms === null) return null;
  return (
    <ShowCard
      eid="cx.agent"
      title="Your agent"
      wide
      beside
      say={<p className="show-say">Your agent reads your desk and trades through Taji. Live orders wait for your yes.</p>}
      picture={compact ? undefined : <Preview name={connected?.name ?? null} />}
    >
      <AgentApps />
    </ShowCard>
  );
}

export function ChannelsCard() {
  if (useChannels() === null) return null;
  return (
    <ShowCard eid="cx.channels" title="Channels" say={<p className="show-say">Alerts reach you; your agent answers. No order is approved.</p>} picture={<Alert />}>
      <Channels />
    </ShowCard>
  );
}

/** Your phone: nothing while the build seats no remote form or `read/remote` has not answered, as its row. */
export function PhoneCard() {
  const form = useNode<FormsNode>("link/forms").data?.forms.find((one) => one.post?.route === "remote/link");
  const read = useNode<RemoteNode>(form ? "remote" : null);
  if (!form || (!read.data && !read.error)) return null;
  return (
    <ShowCard eid="cx.phone" title="Your phone" say={<p className="show-say">Your desk on your phone, behind its passkey.</p>} picture={<PhonePicture node={read.data} />}>
      <Remote />
    </ShowCard>
  );
}

/** What the cards read beside their rows. */
export type CardsData = {
  rows: ProviderRow[] | null;
  link: LinkNode | undefined;
  forms: LinkForm[];
  formsRefused: Error | null;
  plugins: Carded[] | undefined;
  panels: PanelsNode | undefined;
  fresh: FreshRow[];
  delays: Freshness["delays"];
  onOpen: (key: string) => void;
};

/** The rows, their refusal in their place, or their frame pending (the stall gate's pending selector). */
function Rows({ data, some }: { data: CardsData; some: ProviderRow[] }) {
  if (data.formsRefused) return <p className="cx-refused">Taji could not read its link forms: {refusedLine(data.formsRefused)}</p>;
  if (data.rows === null) return <div className="cx-rows" data-pending="" />;
  return (
    <RowList>
      {some.map((row) => (
        <ProviderLine key={row.key} row={row} data={data} />
      ))}
    </RowList>
  );
}

/** A provider's row. `joined` (the Plugins sheet) says its sealed stages with its state, "Linked, paper", in place of their
 *  chips, and leaves what linking needs, its feed and where its key is set to its page. */
export function ProviderLine({ row, data, joined }: { row: ProviderRow; data: CardsData; joined?: boolean }) {
  const { link, forms, plugins, panels, fresh, delays } = data;
  const flows = useNode<FlowsNode>("flows").data;
  const [said, say] = useSaid();
  const card = plugins?.find((one) => one.id === row.key)?.card ?? null;
  const stages = stagesOf(link, row.key, forms);
  const state = rowsState(accountsOf(link, row.key));
  const inFlight = link?.linking?.verb != null && link.linking.record === row.key;
  const hand = handedOf(flows, row.key);
  // The kernel's lateness: on every class the provider serves, `Delayed`; on some, the chip names them.
  const late = delays[row.key] ?? [];
  const delay = late.length ? { provider: row.key, delay_s: Math.min(...late.map((one) => one.lag_s)) } : null;
  const served = new Set(fresh.filter((one) => one.sources.some((source) => source.source === row.key)).map((one) => one.class));
  const lateOn = [...served].every((cls) => late.some((one) => one.class === cls))
    ? undefined
    : late.map((one) => CLASSES.find((c) => c.id === one.class)?.name ?? one.class).join(", ");
  const env = link?.venues?.[row.key]?.source === "env";

  const about = row.unseated ?? (card?.value ?? (panels ? aboutOf(panels, row.key) : ""));
  const sealed = stages.filter((stage) => stage.sealed).map((stage) => (stage.env === "paper" ? "Paper" : "Live"));
  // One line a row: an unlinked row's cost is its chip; what linking needs and the feed join the sub line.
  const words = row.linked ? (joined ? [] : sealed) : [card?.cost].filter((one): one is string => !!one);
  const moved = row.linked || joined ? [] : [card?.needs, card?.feed].filter((one): one is string => !!one);
  const sub = [about, env && !joined && "Set in the environment", ...moved].filter(Boolean).join(" · ");
  const chips =
    words.length || delay ? (
      <>
        {words.map((chip) => (
          <span key={chip} className={chip === "Live" ? "acc-chip live" : "acc-chip"}>
            {chip}
          </span>
        ))}
        {delay && <DelayedChip eid={`prov.${row.key}.delayed`} delay={delay} on={lateOn} />}
      </>
    ) : null;

  const form = doorOf(link, row, forms);
  const trailing = row.unseated ? (
    <Unseated off={row.off} />
  ) : hand ? (
    <HandRow flow={hand} />
  ) : inFlight || state === "connecting" ? (
    <RowState state="connecting" />
  ) : state === "locked" || state === "failed" ? (
    <RowState state={state} />
  ) : row.down?.reopen ? (
    <>
      <Button
        variant="glass"
        size="small"
        data-eid={`prov.${row.key}.reopen`}
        aria-label={`Reopen ${row.label}`}
        onClick={async (event) => {
          // A press on Reopen is not a pick of the row.
          event.stopPropagation();
          say(null);
          const answer = await verb("link/data/reopen", { provider: row.key });
          if (answer.status !== 200) say(refusalLine(answer.status, answer.body));
        }}
      >
        Reopen
      </Button>
      <Said data-eid={`prov.${row.key}.reopen.said`} said={said} />
    </>
  ) : !row.form && !row.on ? (
    <Button
      variant="glass"
      size="small"
      data-eid={`prov.${row.key}.on`}
      aria-label={`Turn on ${row.label}`}
      onClick={(event) => {
        event.stopPropagation();
        void switchData(row.key, true, true);
      }}
    >
      Turn on
    </Button>
  ) : row.linked && row.form && !row.on ? (
    <span className="cx-off">Data off</span>
  ) : row.linked && row.form ? (
    joined && sealed.length > 0 ? (
      <span className="linked">
        <span className="dot" />
        Linked, {sealed.join(" and ").toLowerCase()}
      </span>
    ) : (
      <RowState state="bound" />
    )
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
      sub={
        row.down ? (
          <Said data-eid={`prov.${row.key}.down`}>{row.down.reason}</Said>
        ) : (
          sub || undefined
        )
      }
      chips={chips}
      trailing={trailing}
      onOpen={() => data.onOpen(row.key)}
      tip={!row.down && moved.length ? [...words, sub].join(" · ") : undefined}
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

/** `wide` where no hero is drawn: Brokerages takes its row. */
export function Brokerages({ data, onAgent, wide }: { data: CardsData; onAgent: () => void; wide?: boolean }) {
  const [said, say] = useSaid();
  const act = useAgentAct(onAgent, say);
  const some = brokerages(data.rows ?? []);
  return (
    <ShowCard
      eid="cx.brokerages"
      title="Brokerages"
      wide={wide}
      picture={<Positions />}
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

/** Market data's rows: `some` each a row, and `free`, the keyless sources, on one line. */
export function marketRows(all: ProviderRow[]): { some: ProviderRow[]; free: ProviderRow[] } {
  // A keyless source that wants you, off (Turn on) or down, is a row of its own, not the free line's.
  const wants = (row: ProviderRow) => row.form === null && (!row.on || row.down !== null);
  return {
    some: all.filter((row) => (row.kind === "data" && row.form !== null) || wants(row)),
    // Venues with no form (Coinbase, Kraken) serve free market data too.
    free: all.filter((row) => row.form === null && !wants(row)),
  };
}

export function MarketData({ data, onCompare }: { data: CardsData; onCompare: () => void }) {
  const [shown, setShown] = useState(false);
  const { some, free } = marketRows(data.rows ?? []);
  const on = free.filter((row) => row.linked && row.on).map((row) => row.label);
  const more = on.length - NAMED;
  return (
    <ShowCard
      eid="cx.data"
      title="Market data"
      picture={<Feeds />}
      act={
        <Button variant="glass" size="small" className="show-act" data-eid="prov.compare" onClick={onCompare}>
          Compare coverage
        </Button>
      }
      say={<p className="show-say">Data only: no order goes through them.</p>}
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
            <RowList eid="cx.data.free.list">
              {free.map((row) => (
                <ProviderLine key={row.key} row={row} data={data} />
              ))}
            </RowList>
          )}
        </>
      )}
    </ShowCard>
  );
}
