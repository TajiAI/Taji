// The Plugins sheet, opened by the left bar's Plugins (`side.apps`): a directory of what Taji can add, equal cards under
// section heads, a section with nothing in it not drawn. A card is its plugin's declared mark (`useMarks`, else a muted glyph of how
// it came: agent-written, development, installed or offered), its name over a by-line, its state where it has a switch,
// its one-line description (`card.value`, else its manifest's `about` off `data/panels`; an offer's `description`), why it is off when not by your
// switch, one line of what it adds, its helpers, trades grant and data budget, and its acts at its foot.
// A card's name opens its detail in place of the grid, until Back: its acts in its head, its screenshots (`details.shots`, each
// pressed to full size),
// its `details.text` else the card's line, all it adds with each readiness, what it may do (an offer's consent lines) and
// its facts. The Taji card does not open.
// The build's own row (one whose window half is compiled in: `panes` on the wire) is no card: its chart layers join the
// Taji card's. The page's token cannot post `plugins/*` (the link sheet's alone), so every act closes this and opens it:
// Turn off, Turn on and Remove at its own list, Install at the offer's consent page, Set budget at the plugin's own budget
// page (`ui/src/sheet/Install.tsx`); this shows again, on the same detail, once that closes. A plugin the agent wrote is
// Yours: its seated `<id>@N`, the hosts that version reaches and its switch; it has no Remove (`plugins/uninstall`
// refuses it). A plugin shipped with Taji has its switch (`featured`): one that runs from boot the sheet turns on through
// your consent; a compiled-in one's switch is read by the next launch, its card saying so ("Off after relaunch") until
// then. An index refused `no_registry` is a foot line.
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useSyncExternalStore, type ReactNode } from "react";
import { Blocks, ChevronLeft, FlaskConical, Sparkles, type LucideIcon } from "lucide-react";
import { Refused, useNode } from "@taji/plugin";
import { openView } from "@taji/plugin/window";
import { Button } from "@taji/kit/liquikit/button";
import { useMarks } from "@taji/kit/book/AccountFace";
import { money } from "@taji/kit/book/rows";
import Mark from "@taji/kit/shell/Mark";
import Float from "@taji/kit/ui/Float";
import IconAct, { Close } from "@taji/kit/ui/IconAct";
import { aboutOf, type PanelsNode } from "../connections/model";
import { refusal } from "../link/forms";
import { openLink, useLinkOpen } from "../link/Sheet";
import { KINDS } from "./layout";
import { buys, featured, helpersOf, relaunchOf, switchedOn, type Sidecar } from "./plugins";
import LiveMark from "@taji/kit/ui/LiveMark";
import "./apps.css";

/** What a pane or layer needs on each class it is read on: `missing` empty, it is ready there. */
type Readiness = { sentence: string; missing: unknown[] }[];
type Labelled = { label: string; readiness?: Readiness };
// The shapes are the sheet's (`ui/src/sheet/Install.tsx`), which the page's code does not import: it holds the vault verbs.
/** A row of `GET /read/plugins`, as far as the cards and the detail read it. */
type Row = {
  id: string;
  name: string;
  version: string;
  source: "installed" | "dev" | "build" | "written";
  publisher?: string;
  /** Opted in to trade live; `null` while the vault is locked. */
  live?: boolean | null;
  enabled: boolean;
  /** A provider's: a brokerage that trades, or a data provider; it has a card in Connections. */
  kind?: "venue" | "data";
  reason: string | null;
  card?: { value?: string } | null;
  ui?: { panes: Labelled[]; trades?: boolean } | null;
  /** The panes its window half draws where that half is compiled into the window: the build's own row's. */
  panes?: { label: string }[];
  layers?: Labelled[];
  indicators?: string[];
  products?: { product: string; description: string }[];
  written?: { head: number | null; seated: number | null; hosts: string[] } | null;
  /** Set on a plugin shipped with Taji that runs from boot, waiting for your consent or seated on it. */
  consent?: { digest: string; lines?: string[] } | null;
  /** A compiled-in plugin's switch the next launch reads, where it moved since this one. */
  relaunch?: boolean | null;
  sidecars?: Sidecar[];
  /** The sandbox its process runs in: a process plugin's alone. */
  sandbox?: string | null;
  /** Its routes; one with a `name` is an agent tool. */
  verbs?: { name?: string; description?: string }[];
  /** Its own data budget and what every pull naming it cost, decimal strings. */
  data_budget?: string;
  spent_usd?: string;
  desk_records?: boolean;
  notices?: boolean;
  terms?: string;
  free?: boolean;
  /** Its manifest's `[details]`: plain text in paragraphs split on blank lines, and its screenshots. */
  details?: { text: string; shots: { src: string; caption: string }[] } | null;
};
/** A row of `GET /read/plugins/index`, as far as the cards and the detail read it. */
type Offer = {
  id: string;
  name: string;
  version: string;
  publisher: string;
  /** Its manifest's `about`; `null` without one. */
  description?: string | null;
  /** Its manifest's `[details] text`; `null` without one. */
  details_text?: string | null;
  panes: string[];
  ui?: { panes: Labelled[] };
  layers?: Labelled[];
  /** What installing it lets it do, word for word as its consent page says. */
  lines?: string[];
  refused: { error: string; reason: string } | null;
  installed: unknown;
};

let open = false;
/** The card whose detail shows, `row:<id>` or `offer:<id>`: kept while an act hands off, cleared as the sheet closes or opens anew. */
let picked: string | null = null;
const waiting = new Set<() => void>();
const set = (to: boolean, pick = picked) => {
  open = to;
  picked = pick;
  for (const wake of waiting) wake();
};
const subscribe = (wake: () => void) => {
  waiting.add(wake);
  return () => void waiting.delete(wake);
};
const now = () => open;
const nowPicked = () => picked;
export const openApps = () => set(true, null);
export const closeApps = () => set(false, null);
/** The card Back returns to, its open control focused once the grid draws. */
let back: string | null = null;
const pick = (key: string | null) => set(open, key);

/** A card's act handed the link sheet: this sheet shows again once that one closes. */
let handed = false;
/** An act of a card: the link sheet takes over, where the kernel's verb is posted and its answer said. */
const hand = (form: "plugins" | "install", target?: string) => () => {
  set(false);
  handed = true;
  openLink(form, target);
};

/** A provider card's act: its card in Connections, which holds its sign-in, options and routing. */
const connections = (id: string) => () => {
  closeApps();
  void import("../connections/Page").then((page) => page.pick({ kind: "provider", key: id }));
  openView("connections");
};

/** What a plugin granted trades may do, said on its card. */
const TRADES = "Trades: reads every account, stages orders in your ticket and asks to send them; each send waits for your approval.";

/** What an unreadable index says: the kernel's own sentence. */
const reasonOf = (error: Error) => (error instanceof Refused ? refusal(error.status, error.body) : error.message);

const labels = (list: { label: string }[] | undefined) => (list ?? []).map((one) => one.label);
const counted = (n: number, word: string) => (n === 0 ? null : `${n} ${word}${n === 1 ? "" : "s"}`);

/** What a card adds: its panes' labels, then its chart layers'. */
type Adds = { panes: string[]; layers: string[] };

/** A held card's state, said once: On where it has a switch, Off whenever it is off, and why when not by your switch. */
const stateOf = (row: Row, switched: boolean) => ({
  state: row.enabled ? (switched ? ("On" as const) : null) : ("Off" as const),
  why: row.enabled || row.reason === "disabled" ? null : row.reason === "consent" ? "Waits for your consent" : row.reason,
});

/** A card's tile: the mark its plugin row declares, else `glyph`, muted. */
function Tile({ id, glyph: Glyph }: { id: string; glyph: LucideIcon }) {
  const src = useMarks()(id)?.src;
  return src ? <img src={src} alt="" /> : <Glyph size={16} strokeWidth={1.75} />;
}

/** What a card and its detail both say. */
type Face = {
  eid: string;
  name: string;
  tile: ReactNode;
  by?: string;
  state?: "On" | "Off" | null;
  why?: string | null;
  /** What the next launch makes of its switch, where it moved since this one. */
  relaunch?: string | null;
  say?: string | null;
  adds: Adds;
  hosts?: string[];
  helpers?: string | null;
  /** Its `[ui] trades` grant: its panes read every account, stage orders and ask to send them. */
  trades?: boolean;
  /** A plugin's row: where it may buy data, its budget and spend, and Set budget, which the link sheet sets by hand. */
  spend?: Row;
  /** Opted in to trade live. */
  live?: boolean;
  /** Its acts but Set budget, each `data-eid` under `eid`. */
  acts?: (eid: string) => ReactNode;
};

const budgetOf = (spend: Row | undefined) => (spend && buys(spend) ? spend : null);
const budgetLine = (row: Row) => `Data budget ${money(row.data_budget)} · ${money(row.spent_usd)} spent`;

/** The acts at a card's foot or in a detail's head: its own, then Set budget where it may buy data. */
function Acts({ face, eid }: { face: Face; eid: string }) {
  const budget = budgetOf(face.spend);
  const acts = face.acts?.(eid);
  if (!acts && !budget) return null;
  return (
    <div className="pl-acts">
      {acts}
      {budget && (
        <Button size="small" data-eid={`${eid}.set-budget`} onClick={hand("plugins", budget.id)}>
          Set budget
        </Button>
      )}
    </div>
  );
}

function State({ eid, state }: { eid: string; state: Face["state"] }) {
  return state ? (
    <span className={state === "On" ? "st yours pl-state" : "pl-state"} data-eid={`${eid}.state`}>
      {state}
    </span>
  ) : null;
}

function Hosts({ hosts }: { hosts: string[] }) {
  return hosts.length > 0 ? (
    <ul className="pl-hosts" aria-label="What it reaches">
      {hosts.map((host) => (
        <li key={host} className="pl-host">
          {host}
        </li>
      ))}
    </ul>
  ) : null;
}

function Card({ face, onOpen }: { face: Face; onOpen?: () => void }) {
  const { eid, name, by, why, relaunch, say, adds, helpers, trades, live, hosts = [] } = face;
  const budget = budgetOf(face.spend);
  const counts = [counted(adds.panes.length, "pane"), counted(adds.layers.length, "chart layer")].filter(Boolean).join(", ");
  const names = [...adds.panes, ...adds.layers].join(", ");
  return (
    <li className="pl-card" data-eid={eid}>
      <div className="pl-head">
        <span className="pl-mark" aria-hidden="true">
          {face.tile}
        </span>
        <div className="pl-who">
          <h4 className="pl-name">
            {onOpen ? (
              <button type="button" className="pl-name-text pl-open" data-eid={`${eid}.open`} onClick={onOpen}>
                {name}
              </button>
            ) : (
              <span className="pl-name-text">{name}</span>
            )}
            {live && <LiveMark eid={`${eid}.live`} />}
          </h4>
          {by && <div className="pl-by">{by}</div>}
        </div>
        <State eid={eid} state={face.state} />
      </div>
      {say && (
        <p className="pl-say" data-eid={`${eid}.say`}>
          {say}
        </p>
      )}
      {why && (
        <div className="pl-line" data-eid={`${eid}.why`}>
          {why}
        </div>
      )}
      {relaunch && (
        <div className="pl-line" data-eid={`${eid}.relaunch`}>
          {relaunch}
        </div>
      )}
      {counts && (
        <div className="pl-adds" data-eid={`${eid}.adds`} data-tip={names}>
          {counts} · {names}
        </div>
      )}
      {helpers && (
        <div className="pl-line" data-eid={`${eid}.helpers`}>
          {helpers}
        </div>
      )}
      {trades && (
        <div className="pl-line" data-eid={`${eid}.trades`}>
          {TRADES}
        </div>
      )}
      {budget && (
        <div className="pl-line" data-eid={`${eid}.budget`}>
          {budgetLine(budget)}
        </div>
      )}
      <Hosts hosts={hosts} />
      <Acts face={face} eid={eid} />
    </li>
  );
}

const turn = (on: boolean) => (eid: string) => (
  <Button size="small" data-eid={`${eid}.turn`} onClick={hand("plugins")}>
    {on ? "Turn off" : "Turn on"}
  </Button>
);

/** An installed or development plugin's face: a development one has no acts. */
function heldFace(row: Row, say: string | null): Face {
  const dev = row.source === "dev";
  return {
    eid: `apps.${row.id}`,
    name: row.name,
    tile: <Tile id={row.id} glyph={dev ? FlaskConical : Blocks} />,
    by: dev ? row.version : [row.publisher, row.version].filter(Boolean).join(" · "),
    ...stateOf(row, !dev),
    say,
    adds: { panes: labels(row.ui?.panes), layers: labels(row.layers) },
    helpers: helpersOf(row.sidecars),
    trades: row.ui?.trades,
    spend: row,
    live: row.live === true,
    acts: dev
      ? undefined
      : (eid) => (
          <>
            {turn(row.enabled)(eid)}
            <Button size="small" className="confirm-go" data-eid={`${eid}.remove`} onClick={hand("plugins")}>
              Remove
            </Button>
          </>
        ),
  };
}

/** A plugin the agent wrote: its seated version, else its newest, the hosts the seated one reaches, and its switch. */
function yoursFace(row: Row, say: string | null): Face {
  const n = row.written?.seated ?? row.written?.head;
  return {
    eid: `apps.${row.id}`,
    name: row.name,
    tile: <Tile id={row.id} glyph={Sparkles} />,
    by: `${row.id}@${n ?? ""}`,
    ...stateOf(row, true),
    say,
    adds: { panes: labels(row.ui?.panes), layers: labels(row.layers) },
    hosts: row.written?.hosts ?? [],
    trades: row.ui?.trades,
    acts: turn(row.enabled),
  };
}

/** A plugin shipped with Taji: its switch, what the next launch makes of it where that waits, its budget where it may buy data. */
function featureFace(row: Row, say: string | null): Face {
  return {
    eid: `apps.${row.id}`,
    name: row.name,
    tile: <Tile id={row.id} glyph={Blocks} />,
    ...stateOf(row, true),
    relaunch: relaunchOf(row),
    say,
    adds: { panes: labels(row.ui?.panes), layers: labels(row.layers) },
    helpers: helpersOf(row.sidecars),
    trades: row.ui?.trades,
    spend: row,
    acts: (eid) => (
      <>
        {turn(switchedOn(row))(eid)}
        {row.kind && (
          <Button size="small" data-eid={`${eid}.connections`} onClick={connections(row.id)}>
            Open in Connections
          </Button>
        )}
      </>
    ),
  };
}

const rowFace = (row: Row, say: string | null) => (row.source === "written" ? yoursFace : row.source === "build" ? featureFace : heldFace)(row, say);

function offerFace(offer: Offer): Face {
  const unsupported = offer.refused?.error === "unsupported";
  return {
    eid: `apps.offer.${offer.id}`,
    name: offer.name,
    tile: <Tile id={offer.id} glyph={Blocks} />,
    by: `${offer.publisher} · ${offer.version}`,
    say: offer.description,
    adds: { panes: offer.panes, layers: labels(offer.layers) },
    acts: (eid) => (
      <Button
        size="small"
        disabled={unsupported}
        data-tip={unsupported ? refusal(409, offer.refused) : undefined}
        data-eid={`${eid}.install`}
        onClick={hand("install", offer.id)}
      >
        Install
      </Button>
    ),
  };
}

const SOURCE: Record<Row["source"], string> = { build: "Ships with Taji", written: "Written by your agent", dev: "Development", installed: "Installed" };

/** Each different sentence of `readiness`, or only those still missing something. */
const sentences = (readiness: Readiness | undefined, unready: boolean) => [
  ...new Set((readiness ?? []).filter((one) => !unready || one.missing.length > 0).map((one) => one.sentence)),
];

/** One section of the detail, not drawn when `items` holds nothing. */
function Part({ eid, name, items }: { eid: string; name: string; items: { key: string; head: string; say?: string[] }[] }) {
  if (items.length === 0) return null;
  return (
    <div className="pl-part" data-eid={eid}>
      <h5 className="pl-part-name">{name}</h5>
      <ul className="pl-items">
        {items.map((item) => (
          <li key={item.key} className="pl-item">
            <span className="pl-item-head">{item.head}</span>
            {item.say?.map((line) => (
              <span key={line} className="pl-item-say">
                {line}
              </span>
            ))}
          </li>
        ))}
      </ul>
    </div>
  );
}

const lineItems = (lines: (string | null | false | undefined)[]) => lines.filter((line): line is string => !!line).map((line) => ({ key: line, head: line }));

/** A screenshot in the detail's strip, a press opening it over the sheet at its natural size, fitted to the window, never
 * upscaled; its close gives focus back to it. */
function Shot({ shot, eid }: { shot: { src: string; caption: string }; eid: string }) {
  return (
    <Dialog.Root>
      <figure>
        <Dialog.Trigger className="pl-shot-open" aria-label={`View full size: ${shot.caption}`} data-eid={eid}>
          <img src={shot.src} alt={shot.caption} onError={(event) => void (event.currentTarget.hidden = true)} />
        </Dialog.Trigger>
        <figcaption>{shot.caption}</figcaption>
      </figure>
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

/** A card opened: its head with Back and its acts, its screenshots, its words, all it adds, what it may do and its facts. */
function Detail({ face, row, offer }: { face: Face; row?: Row; offer?: Offer }) {
  const eid = "apps.detail";
  const shots = row?.details?.shots ?? [];
  const text = row?.details?.text ?? offer?.details_text ?? face.say;
  const paragraphs = (text ?? "").split(/\n\s*\n/).map((one) => one.trim()).filter(Boolean);
  const panes: Labelled[] = row ? (row.ui?.panes ?? row.panes ?? []) : (offer!.ui?.panes ?? offer!.panes.map((label) => ({ label })));
  const layers = row?.layers ?? offer?.layers ?? [];
  const budget = budgetOf(row);
  const facts: [string, string][] = [
    ["Id", row?.id ?? offer!.id],
    ["Version", row?.version ?? offer!.version],
    ["Source", row ? SOURCE[row.source] : "From the plugin registry"],
    ...((row?.publisher ?? offer?.publisher) ? [["Publisher", (row?.publisher ?? offer?.publisher)!] as [string, string]] : []),
    ...(row?.terms ? [["Terms", row.terms] as [string, string]] : []),
    ...(row?.free ? [["Data", "Free data"] as [string, string]] : []),
  ];
  return (
    <article className="pl-detail" data-eid={eid} aria-label={face.name}>
      <div className="pl-detail-head">
        <IconAct
          label="All plugins"
          eid={`${eid}.back`}
          icon={ChevronLeft}
          onClick={() => {
            back = face.eid;
            pick(null);
          }}
        />
        <span className="pl-mark" aria-hidden="true">
          {face.tile}
        </span>
        <div className="pl-who">
          <h4 className="pl-name">
            <span className="pl-name-text">{face.name}</span>
            {face.live && <LiveMark eid={`${eid}.live`} />}
          </h4>
          {face.by && <div className="pl-by">{face.by}</div>}
        </div>
        <State eid={eid} state={face.state} />
        <Acts face={face} eid={eid} />
      </div>
      {face.why && (
        <p className="pl-line" data-eid={`${eid}.why`}>
          {face.why}
        </p>
      )}
      {face.relaunch && (
        <p className="pl-line" data-eid={`${eid}.relaunch`}>
          {face.relaunch}
        </p>
      )}
      {shots.length > 0 && (
        <ul className="pl-shots" data-eid={`${eid}.shots`} aria-label="Screenshots">
          {shots.map((shot) => (
            <li key={shot.src} className="pl-shot">
              <Shot shot={shot} eid={`${eid}.shot`} />
            </li>
          ))}
        </ul>
      )}
      {paragraphs.length > 0 && (
        <div className="pl-part" data-eid={`${eid}.about`}>
          <h5 className="pl-part-name">About</h5>
          {paragraphs.map((one) => (
            <p key={one} className="pl-para">
              {one}
            </p>
          ))}
        </div>
      )}
      <Part
        eid={`${eid}.adds`}
        name="What it adds"
        items={[
          ...panes.map((pane) => ({ key: `pane ${pane.label}`, head: `Pane: ${pane.label}`, say: sentences(pane.readiness, true) })),
          ...layers.map((layer) => ({ key: `layer ${layer.label}`, head: `Chart layer: ${layer.label}`, say: sentences(layer.readiness, false) })),
          ...(row?.indicators ?? []).map((name) => ({ key: `script ${name}`, head: `Script: ${name}` })),
          ...(row?.products ?? []).map((one) => ({ key: `product ${one.product}`, head: `Data: ${one.product}`, say: [one.description] })),
          ...(row?.verbs ?? []).flatMap((verb) => (verb.name ? [{ key: `tool ${verb.name}`, head: `Agent tool: ${verb.name}`, say: verb.description ? [verb.description] : [] }] : [])),
        ]}
      />
      <Part
        eid={`${eid}.may`}
        name="What it may do"
        items={
          offer
            ? lineItems(offer.lines ?? [])
            : lineItems([
                ...(row!.consent?.lines ?? []),
                face.helpers,
                face.trades && TRADES,
                ...(face.hosts ?? []).map((host) => `Reaches ${host}`),
                budget && budgetLine(budget),
                row!.desk_records && "Keeps its own records for each desk.",
                row!.notices && "May raise notices.",
              ])
        }
      />
      <dl className="pl-facts" data-eid={`${eid}.facts`}>
        {facts.map(([term, value]) => (
          <div key={term} className="pl-fact">
            <dt>{term}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </article>
  );
}

function Section({ name, eid, say, children }: { name: string; eid: string; say?: string; children: React.ReactNode }) {
  return (
    <section className="pl-sec" data-eid={`apps.sec.${eid}`}>
      <div className="pl-sec-head">
        <h3 className="pl-sec-name">{name}</h3>
        {say && <span className="pl-sec-say">{say}</span>}
      </div>
      {children}
    </section>
  );
}

export default function Apps() {
  const shown = useSyncExternalStore(subscribe, now, now);
  const chosen = useSyncExternalStore(subscribe, nowPicked, nowPicked);
  const linking = useLinkOpen();
  useEffect(() => {
    if (linking || !handed) return;
    handed = false;
    set(true);
  }, [linking]);
  const rows = useNode<Row[]>(shown ? "plugins" : null);
  const index = useNode<Offer[]>(shown ? "plugins/index" : null);
  const panels = useNode<PanelsNode>(shown ? "data/panels" : null);
  /** Its `[card]` line, else its manifest's `about`, as Connections says it. */
  const sayOf = (row: Row) => row.card?.value || (panels.data ? aboutOf(panels.data, row.id) : "") || null;
  const held = (source: Row["source"]) => (rows.data ?? []).filter((row) => row.source === source);
  const installed = held("installed");
  const dev = held("dev");
  const yours = held("written");
  const build = held("build");
  const own = build.filter((row) => (row.panes?.length ?? 0) > 0);
  const features = build.filter(featured);
  const available = (index.data ?? []).filter((offer) => offer.installed === null);
  const unset = index.error instanceof Refused && (index.error.body as { error?: unknown } | null)?.error === "no_registry";
  const pickedRow = [...installed, ...dev, ...yours, ...features].find((row) => chosen === `row:${row.id}`);
  const pickedOffer = available.find((offer) => chosen === `offer:${offer.id}`);
  const detail = pickedRow ? <Detail face={rowFace(pickedRow, sayOf(pickedRow))} row={pickedRow} /> : pickedOffer && <Detail face={offerFace(pickedOffer)} offer={pickedOffer} />;
  const opened = !!detail;
  useEffect(() => {
    const to = opened ? "apps.detail.back" : back && `${back}.open`;
    if (!to) return;
    back = null;
    document.querySelector<HTMLElement>(`[data-eid="${to}"]`)?.focus();
  }, [opened]);
  const card = (row: Row) => <Card key={row.id} face={rowFace(row, sayOf(row))} onOpen={() => pick(`row:${row.id}`)} />;
  return (
    <Dialog.Root open={shown} onOpenChange={(next) => !next && closeApps()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="pl-scrim" data-eid="apps.scrim" />
        <Dialog.Popup className="apps" data-eid="apps" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <div className="pl-top">
            <div>
              <Dialog.Title className="pl-title">Plugins</Dialog.Title>
              <Dialog.Description className="pl-sub" data-eid="apps.say">
                Panes, chart layers and tools for your desk.
              </Dialog.Description>
            </div>
            <Close eid="apps.close" />
          </div>
          <div className="pl-body">
            {detail || (
              <>
                {installed.length > 0 && (
                  <Section name="Installed" eid="installed">
                    <ul className="pl-grid">{installed.map(card)}</ul>
                  </Section>
                )}
                {yours.length > 0 && (
                  <Section name="Yours" eid="yours" say="Written by your agent.">
                    <ul className="pl-grid">{yours.map(card)}</ul>
                  </Section>
                )}
                {dev.length > 0 && (
                  <Section name="Development" eid="development" say="Loaded from your development folder.">
                    <ul className="pl-grid">{dev.map(card)}</ul>
                  </Section>
                )}
                <Section name="Built in" eid="builtin" say="Ships with Taji.">
                  <ul className="pl-grid">
                    <Card
                      face={{
                        eid: "apps.taji",
                        name: "Taji",
                        tile: <Mark size={22} />,
                        say: "The panes and chart layers that ship with Taji.",
                        adds: { panes: KINDS.map((one) => one.word), layers: own.flatMap((row) => labels(row.layers)) },
                      }}
                    />
                    {features.map(card)}
                  </ul>
                </Section>
                {index.error && !unset ? (
                  <Section name="Available" eid="available">
                    <p className="pl-line" role="alert" data-eid="apps.index.refused">
                      The plugin index could not be read: {reasonOf(index.error)}
                    </p>
                  </Section>
                ) : (
                  available.length > 0 && (
                    <Section name="Available" eid="available" say="From the plugin registry.">
                      <ul className="pl-grid">
                        {available.map((offer) => (
                          <Card key={`${offer.id} ${offer.version}`} face={offerFace(offer)} onOpen={() => pick(`offer:${offer.id}`)} />
                        ))}
                      </ul>
                    </Section>
                  )
                )}
                {unset && (
                  <p className="pl-foot" data-eid="apps.foot">
                    No plugin registry is set up. Ask your agent to write a plugin.
                  </p>
                )}
              </>
            )}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
