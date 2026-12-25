// A tool opened: its picture beside its mark, name, line, state and acts, then what it puts on the chart and the desk, each
// with the act that does it; under those what today's manifest says of it, and three more tools.
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { invalidate, sayRefused, useNode, verb } from "@taji/plugin";
import { openView } from "@taji/plugin/window";
import { linkForm, notFor, readyOn, turnedOff, type Readiness } from "@taji/kit/connections/readiness";
import { named } from "@taji/kit/link/forms";
import { Button } from "@taji/kit/liquikit/button";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { classOf } from "@taji/kit/state/item";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import LiveMark from "@taji/kit/ui/LiveMark";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { refusal } from "../../link/forms";
import { openLink } from "../../link/Sheet";
import { addKind, focusedChartOf } from "../layout";
import { helpersOf } from "../plugins";
import { budgeted, budgetLine, SOURCE, TRADES, type Layer, type Offer, type Pane, type Row, type Shot, type Tool } from "./model";
import type { Reads } from "./reads";
import { closeApps, connections } from "./store";
import { byHand, PluginMark, RunState, Tile, Turn } from "./Tools";

const EID = "apps.detail";
/** An add unanswered this long is refused, so its Add can be pressed again. */
const ANSWER_MS = 10_000;

/** A screenshot, a press opening it over the sheet at its natural size, fitted to the window, never upscaled; its close gives
 *  focus back to it. */
function Picture({ shot, small }: { shot: Shot; small?: boolean }) {
  return (
    <Dialog.Root>
      <Dialog.Trigger className="pl-shot" data-small={small ? "" : undefined} aria-label={`View full size: ${shot.caption}`} data-eid={`${EID}.shot`}>
        <img src={shot.src} alt={shot.caption} onError={(event) => void (event.currentTarget.hidden = true)} />
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Backdrop className="pl-view-scrim" data-eid="apps.shot.scrim" />
        <Dialog.Popup className="pl-view" data-eid="apps.shot" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <img className="pl-view-img" src={shot.src} alt={shot.caption} />
          <div className="pl-view-foot">
            <Dialog.Title className="pl-view-cap">{shot.caption}</Dialog.Title>
            <Close eid="apps.shot.close" />
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Install({ offer }: { offer: Offer }) {
  const unsupported = offer.refused?.error === "unsupported";
  return (
    <Button
      size="small"
      variant="prominent"
      disabled={unsupported}
      data-tip={unsupported ? refusal(409, offer.refused) : undefined}
      data-eid={`${EID}.install`}
      onClick={() => openLink("install", offer.id)}
    >
      Install
    </Button>
  );
}

/** A held plugin's acts, every one the link sheet's or Connections'. */
function Acts({ row, connects }: { row: Row; connects: ReadonlySet<string> }) {
  return (
    <>
      <Turn row={row} eid={EID} />
      {row.source === "installed" && (
        <Button size="small" className="confirm-go" data-eid={`${EID}.remove`} onClick={byHand}>
          Remove
        </Button>
      )}
      {connects.has(row.id) && (
        <Button size="small" data-eid={`${EID}.connections`} onClick={() => connections(row.id)}>
          Open in Connections
        </Button>
      )}
      {budgeted(row) && (
        <Button size="small" data-eid={`${EID}.set-budget`} onClick={() => openLink("plugins", row.id)}>
          Set budget
        </Button>
      )}
    </>
  );
}

/** One thing a tool adds: its name, what it lacks, and its act. */
function Added({ eid, name, say, act }: { eid: string; name: string; say?: string | null; act?: ReactNode }) {
  return (
    <li className="pl-added" data-eid={eid}>
      <span className="pl-added-words">
        <span className="pl-cut">{name}</span>
        {say && <span className="pl-added-say">{say}</span>}
      </span>
      {act && <span className="pl-added-act">{act}</span>}
    </li>
  );
}

/** The first sentence of a class still short of something: what a layer or pane lacks where no chart says which class. */
const lacking = (readiness: Readiness | undefined) => readiness?.find((one) => one.missing.length > 0)?.sentence;

type Bound = { definition: { id: string } };
type Listed = { rows: { id: string; indicator?: { defaults?: unknown } | null }[] };

/** Each chart layer with Add for the desk's focused chart, then "On your chart" once the kernel's chart holds it. */
function Layers({ layers, on, reads }: { layers: Layer[]; on: boolean; reads: Reads }) {
  const { desk, cards } = reads;
  const node = useNode<LayoutNode>(on && desk ? `desk/${desk}/layout` : null).data;
  const pane = node ? focusedChartOf(node) : null;
  const chart = pane === null ? null : `desk/${desk}/chart/${pane}`;
  const symbol = useNode<{ symbol?: string | null }>(chart && `${chart}/view`).data?.symbol;
  const bound = useNode<Bound[]>(chart && `${chart}/indicators`).data;
  const catalog = useNode<Listed>(chart && `desk/${desk}/catalog?kind=indicator,layer`);
  const [adding, setAdding] = useState<string | null>(null);
  const [said, say] = useSaid();
  const add = async (id: string) => {
    setAdding(id);
    say(null);
    const params = catalog.data?.rows.find((row) => row.id === id)?.indicator?.defaults ?? {};
    const answer = await verb(`${chart}/add_indicator`, { definition: id, params }, AbortSignal.timeout(ANSWER_MS));
    if (answer.status === 200) await invalidate(`${chart}/indicators`);
    else say(refusal(answer.status, answer.body));
    setAdding(null);
  };
  return (
    <section className="pl-adds" data-eid={`${EID}.layers`}>
      <h4 className="pl-adds-name">{chart ? "On your chart" : "Chart layers"}</h4>
      <ul className="pl-list">
        {layers.map((layer) => {
          const ready = chart && symbol ? readyOn(layer.readiness, classOf(symbol)) : null;
          const lacks = ready ? (ready.state === "none" ? notFor(layer.label, layer.readiness!, classOf(symbol!)) : ready.state === "link" ? ready.sentence : null) : lacking(layer.readiness);
          const provider = ready?.state === "link" ? ready.missing[0]!.providers[0] : undefined;
          const eid = `${EID}.layer.${layer.id ?? layer.label}`;
          const id = layer.id;
          const act = !chart || !id ? null : bound?.some((one) => one.definition.id === id) ? (
            <span className="linked" data-eid={`${eid}.on`}>
              <span className="dot" />
              On your chart
            </span>
          ) : (
            <>
              {provider && (
                <Button
                  size="small"
                  data-eid={`${eid}.link`}
                  aria-label={`Link ${named(provider)}`}
                  onClick={() => {
                    const form = linkForm(provider, turnedOff(cards.link), cards.forms);
                    if (form) openLink(form);
                    else connections(provider);
                  }}
                >
                  Link
                </Button>
              )}
              {ready?.state !== "none" && (
                <Button size="small" data-eid={`${eid}.add`} aria-label={`Add ${layer.label}`} disabled={!bound || catalog.pending || adding !== null} onClick={() => void add(id)}>
                  {adding === id ? "Adding…" : "Add"}
                </Button>
              )}
            </>
          );
          return <Added key={layer.label} eid={eid} name={layer.label} say={lacks} act={act} />;
        })}
      </ul>
      <Said as="p" className="refusal" data-eid={`${EID}.layers.said`} said={said} />
    </section>
  );
}

/** Each pane with Open, which places it as the pane gallery does and leaves for the desk; answered once this page is left, it moves
 *  nobody and a refusal is the host's note. */
function Panes({ panes, desk }: { panes: Pane[]; desk: string | null }) {
  const [opening, setOpening] = useState(false);
  const [said, say] = useSaid();
  const left = useRef(false);
  useEffect(() => {
    left.current = false;
    return () => void (left.current = true);
  }, []);
  const open = async (kind: string) => {
    setOpening(true);
    say(null);
    const refused = await addKind(desk!, kind);
    if (left.current) return refused === null ? undefined : sayRefused(refused);
    setOpening(false);
    if (refused) return say(refused);
    closeApps();
    openView("desk");
  };
  return (
    <section className="pl-adds" data-eid={`${EID}.panes`}>
      <h4 className="pl-adds-name">Panes</h4>
      <ul className="pl-list">
        {panes.map(({ label, kind, readiness }) => (
          <Added
            key={label}
            eid={`${EID}.pane.${kind ?? label}`}
            name={label}
            say={lacking(readiness)}
            act={
              desk && kind ? (
                <Button size="small" data-eid={`${EID}.pane.${kind}.open`} aria-label={`Open ${label}`} disabled={opening} onClick={() => void open(kind)}>
                  Open
                </Button>
              ) : null
            }
          />
        ))}
      </ul>
      <Said as="p" className="refusal" data-eid={`${EID}.panes.said`} said={said} />
    </section>
  );
}

/** One section of the words, not drawn when `items` holds nothing. */
function Words({ eid, name, items }: { eid: string; name: string; items: { head: string; say?: string }[] }) {
  if (items.length === 0) return null;
  return (
    <section data-eid={eid}>
      <h4 className="pl-words-name">{name}</h4>
      <ul className="pl-items">
        {items.map(({ head, say }) => (
          <li key={head} className="pl-item">
            <span>{head}</span>
            {say && <span className="pl-item-say">{say}</span>}
          </li>
        ))}
      </ul>
    </section>
  );
}

const mayOf = (row: Row) =>
  [
    ...(row.consent?.lines ?? []),
    helpersOf(row.sidecars),
    row.ui?.trades && TRADES,
    ...(row.written?.hosts ?? []).map((host) => `Reaches ${host}`),
    budgeted(row) && budgetLine(row),
    row.desk_records && "Keeps its own records for each desk.",
    row.notices && "May raise notices.",
  ].filter((line): line is string => !!line);

export default function Detail({ tool, reads }: { tool: Tool; reads: Reads }) {
  const { row, offer } = tool;
  const [first, ...rest] = row?.details?.shots ?? [];
  const paragraphs = (row?.details?.text ?? offer?.details_text ?? "").split(/\n\s*\n/).map((one) => one.trim()).filter(Boolean);
  const panes: Pane[] = row ? (row.ui?.panes ?? []) : (offer!.ui?.panes ?? offer!.panes.map((label) => ({ label })));
  const layers = (row ?? offer)!.layers ?? [];
  // An offer's and a plugin off's have nothing to add yet.
  const on = row?.enabled === true;
  const from = row ? SOURCE[row.source] : "From the plugin registry";
  const facts: [string, string | undefined | false][] = [
    ["Id", tool.id],
    ["Version", row?.source === "written" ? `${row.id}@${row.written?.seated ?? row.written?.head ?? ""}` : (row ?? offer)!.version],
    ["Source", from],
    ["Publisher", (row ?? offer)!.publisher],
    ["Terms", row?.terms],
    ["Data", row?.free && "Free data"],
  ];
  const at = reads.tools.findIndex((one) => one.key === tool.key);
  const more = [...reads.tools.slice(at + 1), ...reads.tools.slice(0, Math.max(at, 0))].slice(0, 3);
  return (
    <article className="pl-detail" data-eid={EID} aria-label={tool.name} data-bare={first ? undefined : ""}>
      {first && (
        <div className="pl-shots" data-eid={`${EID}.shots`}>
          <Picture shot={first} />
          <p className="pl-cap">{first.caption}</p>
          {rest.length > 0 && (
            <div className="pl-strip">
              {rest.map((shot) => (
                <Picture key={shot.src} shot={shot} small />
              ))}
            </div>
          )}
        </div>
      )}
      <div className="pl-side">
        <span className="pl-mark" aria-hidden="true">
          <PluginMark id={tool.id} source={row?.source} size={28} />
        </span>
        <h3 className="pl-name">
          <span>{tool.name}</span>
          {row?.live === true && <LiveMark eid={`${EID}.live`} />}
        </h3>
        {tool.line && <p className="pl-line">{tool.line}</p>}
        <p className="pl-from">
          {row && <RunState row={row} eid={EID} />}
          <span>{from}</span>
        </p>
        <div className="pl-acts">{row ? <Acts row={row} connects={reads.connects} /> : <Install offer={offer!} />}</div>
        {layers.length > 0 && <Layers layers={layers} on={on} reads={reads} />}
        {panes.length > 0 && <Panes panes={panes} desk={on ? reads.desk : null} />}
      </div>
      <div className="pl-words">
        {paragraphs.length > 0 && (
          <section data-eid={`${EID}.about`}>
            <h4 className="pl-words-name">About</h4>
            {paragraphs.map((one) => (
              <p key={one} className="pl-para">
                {one}
              </p>
            ))}
          </section>
        )}
        <Words
          eid={`${EID}.adds`}
          name="What else it adds"
          items={[
            ...(row?.indicators ?? []).map((name) => ({ head: `Script: ${name}` })),
            ...(row?.products ?? []).map((one) => ({ head: `Data: ${one.product}`, say: one.description })),
            ...(row?.verbs ?? []).flatMap((one) => (one.name ? [{ head: `Agent tool: ${one.name}`, say: one.description }] : [])),
          ]}
        />
        <Words eid={`${EID}.may`} name="What it may do" items={(row ? mayOf(row) : (offer!.lines ?? [])).map((head) => ({ head }))} />
        <dl className="pl-facts" data-eid={`${EID}.facts`}>
          {facts.flatMap(([term, value]) =>
            value
              ? [
                  <div key={term} className="pl-fact">
                    <dt>{term}</dt>
                    <dd>{value}</dd>
                  </div>,
                ]
              : [],
          )}
        </dl>
      </div>
      {more.length > 0 && (
        <section className="pl-others" data-eid={`${EID}.more`} aria-label="More tools">
          <h3 className="pl-sec-name">More tools</h3>
          <ul className="pl-trio">
            {more.map((one) => (
              <Tile key={one.key} tool={one} eid={`${EID}.more.${one.id}`} small />
            ))}
          </ul>
        </section>
      )}
    </article>
  );
}
