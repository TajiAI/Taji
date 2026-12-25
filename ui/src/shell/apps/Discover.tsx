// Discover's sections, one category's alone, or a search's matches over them all, its last row the ask of the user's agent.
import { ChevronRight, Sparkles } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { mac } from "@taji/kit/shell/keymap";
import { useCompact } from "@taji/kit/shell/compact";
import { useDisplayTz } from "@taji/plugin";
import { draftOf, keepDraft } from "../../agent/drafts";
import { agentWindow } from "../../agent/popout";
import { showAgent, useAgentAt, usePlacedPane } from "../../agent/place";
import AppMark from "../../connections/AppMark";
import type { Platform } from "../../connections/apps";
import { caption } from "../../connections/Channels";
import { marketRows } from "../../connections/Cards";
import { brokerages, type ProviderRow } from "../../connections/model";
import { remoteLine } from "../../connections/Remote";
import ListRow from "../../connections/Row";
import { Agents, Free, PHONE, Providers, Reaches, TALKS, Voices } from "./Connected";
import { held, rankOf, rowTool, SOURCE, type Found, type Row, type Tool } from "./model";
import { reasonOf, type Reads, type Wait } from "./reads";
import { closeAsked, go, type Category } from "./store";
import { PluginLine, Tile } from "./Tools";

/** The agent app connected to this Taji: null with none, undefined until read. */
type Connected = Platform | null | undefined;

/** The tools All draws, so the brokers stay on its first screen. */
const FEW = 4;

type Section = { id: string; name: string; found: Found[]; draw: (ids: string[]) => ReactNode } & Partial<Wait>;

export function Part({ id, name, act, alone, children }: { id: string; name: string; act?: ReactNode; alone?: boolean; children: ReactNode }) {
  return (
    <section className="pl-sec" data-eid={`apps.sec.${id}`} aria-label={name}>
      {!alone && (
        <div className="pl-sec-head">
          <h3 className="pl-sec-name">{name}</h3>
          {act}
        </div>
      )}
      {children}
    </section>
  );
}

export const Refusal = ({ eid, children }: { eid: string; children: ReactNode }) => (
  <p className="pl-refused" role="alert" data-eid={eid}>
    {children}
  </p>
);

/** Rows or tiles in place while their reads pend. */
export const Reading = ({ tiles }: { tiles?: boolean }) => (
  <div className={tiles ? "pl-tiles" : "pl-rows"} data-pending="">
    {[0, 1, 2, 3].map((one) => (
      <span key={one} className={tiles ? "pl-ghost-tile" : "pl-ghost-row"} />
    ))}
  </div>
);

export const Tiles = ({ tools }: { tools: Tool[] }) => (
  <ul className="pl-tiles">
    {tools.map((tool) => (
      <Tile key={tool.key} tool={tool} />
    ))}
  </ul>
);

/** `zone`, the display zone, is a search's: it alone reads the lines. */
function sectionsOf(reads: Reads, zone?: string): Section[] {
  const { tools, cards, agents, channels, voices, phone, waits } = reads;
  const rows = cards.rows ?? [];
  const { some, free } = marketRows(rows);
  const provider = (row: ProviderRow): Found => ({ id: row.key, name: row.label, line: reads.lineOf({ id: row.key, card: cards.plugins?.find((one) => one.id === row.key)?.card as Row["card"] }) });
  const drawn = (ids: string[]) => <Providers reads={reads} ids={ids} />;
  const reach = channels.map((row) => ({ id: row.id, name: row.name, line: zone ? caption(row, zone) : "" }));
  return [
    {
      id: "tools",
      name: "Tools",
      found: tools.map((tool) => ({ id: tool.key, name: tool.name, line: tool.line })),
      draw: (ids) => <Tiles tools={ids.flatMap((id) => tools.find((tool) => tool.key === id) ?? [])} />,
      ...waits.tools,
    },
    { id: "brokers", name: "Brokers", found: brokerages(rows).map(provider), draw: drawn, ...waits.brokers },
    { id: "data", name: "Market data", found: [...some, ...free].map(provider), draw: drawn, ...waits.data },
    {
      id: "agents",
      name: "Agents",
      found: agents.map((row) => ({ id: row.id, name: row.name, line: "" })),
      draw: (ids) => <Agents ids={ids} />,
      ...waits.agents,
    },
    {
      id: "reach",
      name: "Reach you",
      found: [...(phone ? [{ id: PHONE, name: "Your phone", line: `${remoteLine(phone)} ${phone.via} Remote Control` }] : []), ...reach],
      draw: (ids) => <Reaches ids={ids} />,
      ...waits.reach,
    },
    { id: "voice", name: "Voice", found: voices.map((row) => ({ id: row.id, name: row.name, line: TALKS })), draw: (ids) => <Voices reads={reads} ids={ids} />, ...waits.voice },
  ];
}

/** The held plugins a search finds that no category draws: they add no pane or layer and connect nothing. */
function othersOf(reads: Reads): Section[] {
  const drawn = new Set([...reads.tools.map((tool) => tool.id), ...reads.connects]);
  const others = held(reads.plugins ?? []).filter((row) => !drawn.has(row.id));
  return (Object.keys(SOURCE) as Row["source"][]).map((source) => {
    const tools = others.filter((row) => row.source === source).map((row) => rowTool(row, reads.lineOf(row)));
    return {
      id: source,
      name: SOURCE[source],
      found: tools.map((tool) => ({ id: tool.id, name: tool.name, line: tool.line })),
      draw: (ids) => ids.map((id) => <PluginLine key={id} tool={tools.find((tool) => tool.id === id)! as Tool & { row: Row }} />),
    };
  });
}

/** Whether a section before `section` says its refusal: a read several categories wait on is refused once. */
const repeats = (sections: Section[], section: Section) => !!section.refused && sections.find((one) => one.refused === section.refused) !== section;

const Rows = ({ section, ids }: { section: Section; ids: string[] }) => (section.id === "tools" ? section.draw(ids) : <div className="pl-rows">{section.draw(ids)}</div>);

export default function Discover({ reads, category }: { reads: Reads; category: Category }) {
  const all = category === "all";
  const sections = sectionsOf(reads).filter((one) => all || one.id === category);
  const free = marketRows(reads.cards.rows ?? []).free.filter((row) => row.linked);
  const resting = new Set(free.map((row) => row.key));
  return sections.map((section) => {
    const ids = section.found.map((one) => one.id).filter((id) => section.id !== "data" || !resting.has(id));
    const few = all && section.id === "tools" && ids.length > FEW;
    const tools = section.id === "tools";
    const none = ids.length === 0 && !section.reading && !section.refused && !(section.id === "data" && free.length > 0);
    if (all && repeats(sections, section)) return null;
    if (none && all && !(tools && (reads.indexRefused || reads.unset))) return null;
    return (
      <Part
        key={section.id}
        id={section.id}
        name={section.name}
        alone={!all}
        act={
          few && (
            <button type="button" className="pl-more" data-eid="apps.tools.all" aria-label={`All ${ids.length} tools`} onClick={() => go({ category: "tools" })}>
              All {ids.length}
              <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          )
        }
      >
        {section.refused ? <Refusal eid={`apps.${section.id}.refused`}>{section.refused}</Refusal> : section.reading ? <Reading tiles={tools} /> : ids.length > 0 && <Rows section={section} ids={few ? ids.slice(0, FEW) : ids} />}
        {section.id === "data" && <Free rows={free} />}
        {none && <p className="pl-none">None in this build of Taji.</p>}
        {tools && reads.indexRefused && <Refusal eid="apps.index.refused">The plugin index could not be read: {reasonOf(reads.indexRefused)}</Refusal>}
        {tools && reads.unset && !all && (
          <p className="pl-none" data-eid="apps.foot">
            Need something else? Ask your agent to write a plugin.
          </p>
        )}
      </Part>
    );
  });
}

export function Results({ reads, query, connected }: { reads: Reads; query: string; connected: Connected }) {
  const all = [...sectionsOf(reads, useDisplayTz()), ...othersOf(reads)];
  const sections = all
    .map((section) => {
      const ranked = section.found.flatMap((one) => {
        const rank = rankOf(query, one, section.name);
        return rank === null ? [] : [{ id: one.id, rank }];
      });
      return { section, best: Math.min(...ranked.map((one) => one.rank)), ids: ranked.toSorted((a, b) => a.rank - b.rank).map((one) => one.id) };
    })
    .filter(({ ids }) => ids.length > 0)
    .toSorted((a, b) => a.best - b.best);
  return (
    <>
      {sections.map(({ section, ids }) => (
        <Part key={section.id} id={section.id} name={section.name}>
          <Rows section={section} ids={ids} />
        </Part>
      ))}
      {all.map(
        (section) =>
          section.refused &&
          !repeats(all, section) && (
            <Refusal key={section.id} eid={`apps.${section.id}.refused`}>
              {section.refused}
            </Refusal>
          ),
      )}
      <Ask words={query.trim()} desk={reads.desk} connected={connected} lone={sections.length === 0 && !all.some((one) => one.refused || one.reading)} />
    </>
  );
}

/** The search's last row: `words` go before the desk's draft in the composer, unsent, and the conversation shows. `lone`, nothing
 *  matched with every section read, it is the page's one act, which Return presses. */
function Ask({ words, desk, connected, lone }: { words: string; desk: string | null; connected: Connected; lone: boolean }) {
  const at = useAgentAt();
  const placed = usePlacedPane(true);
  const compact = useCompact() !== null;
  const none = connected === null;
  const name = none ? "Connect an agent to have it made" : "Ask your agent to make it";
  const ask = () => {
    // The words stay in the search, whose results show again once an agent is connected.
    if (none) return go({ tab: "discover", category: "agents", searching: false });
    if (desk === null) return;
    const { text } = draftOf(desk);
    keepDraft(desk, { text: text ? `${words}\n${text}` : words });
    closeAsked();
    if (at === "window") void agentWindow()?.open();
    else if (at !== "float" && (placed === null || compact)) showAgent("float");
  };
  return (
    <div className="pl-ask pl-rows" data-lone={lone ? "" : undefined}>
      <ListRow
        eid="apps.ask"
        logo={connected ? <AppMark app={connected} /> : <Sparkles size={20} strokeWidth={1.75} aria-hidden="true" />}
        name={name}
        sub={words}
        trailing={
          <>
            {lone && !compact && <kbd className="pl-key">{mac() ? "Return" : "Enter"}</kbd>}
            <Button size="small" variant={lone ? "prominent" : "glass"} data-eid="apps.ask.go" data-lone={lone ? "" : undefined} aria-label={name} disabled={!none && (!connected || desk === null)} onClick={ask}>
              {none ? "Connect" : "Ask"}
            </Button>
          </>
        }
      />
    </div>
  );
}
