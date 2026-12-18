// The Plugins sheet, opened by the left bar's Plugins (`side.apps`): a directory of what Taji can add, equal cards under
// section heads, a section with nothing in it not drawn. A card is its plugin's declared mark (`useMarks`, else a muted glyph of how
// it came: agent-written, development, installed or offered), its name over a by-line, its state where it has a switch,
// its one-line description (`card.value`, else its manifest's `about` off `data/panels`; an offer's `description`), why it is off when not by your
// switch, one line of what it adds, its helpers, trades grant and data budget, and its acts at its foot.
// The build's own row (one whose window half is compiled in: `panes` on the wire) is no card: its chart layers join the
// Taji card's. The page's token cannot post `plugins/*` (the link sheet's alone), so every act closes this and opens it:
// Turn off, Turn on and Remove at its own list, Install at the offer's consent page, Set budget at the plugin's own budget
// page (`ui/src/sheet/Install.tsx`). A plugin the agent wrote is Yours: its seated `<id>@N`, the hosts that version
// reaches and its switch; it has no Remove (`plugins/uninstall` refuses it). A plugin shipped with Taji has its switch
// (`featured`): one that runs from boot the sheet turns on through your consent; a compiled-in one's switch is read by
// the next launch, its card saying so ("Off after relaunch") until then. An index refused `no_registry` is a foot line.
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useSyncExternalStore, type ReactNode } from "react";
import { Blocks, FlaskConical, Sparkles, type LucideIcon } from "lucide-react";
import { Refused, useNode } from "@taji/plugin";
import { openView } from "@taji/plugin/window";
import { Button } from "@taji/kit/liquikit/button";
import { useMarks } from "@taji/kit/book/AccountFace";
import { money } from "@taji/kit/book/rows";
import Mark from "@taji/kit/shell/Mark";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import { aboutOf, type PanelsNode } from "../connections/model";
import { refusal } from "../link/forms";
import { openLink, useLinkOpen } from "../link/Sheet";
import { KINDS } from "./layout";
import { buys, featured, helpersOf, relaunchOf, switchedOn, type Sidecar } from "./plugins";
import LiveMark from "@taji/kit/ui/LiveMark";
import "./apps.css";

// The shapes are the sheet's (`ui/src/sheet/Install.tsx`), which the page's code does not import: it holds the vault verbs.
/** A row of `GET /read/plugins`, as far as the cards read it. */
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
  ui?: { panes: { label: string }[]; trades?: boolean } | null;
  /** The panes its window half draws where that half is compiled into the window: the build's own row's. */
  panes?: { label: string }[];
  layers?: { label: string }[];
  written?: { head: number | null; seated: number | null; hosts: string[] } | null;
  /** Set on a plugin shipped with Taji that runs from boot, waiting for your consent or seated on it. */
  consent?: { digest: string } | null;
  /** A compiled-in plugin's switch the next launch reads, where it moved since this one. */
  relaunch?: boolean | null;
  sidecars?: Sidecar[];
  /** The sandbox its process runs in: a process plugin's alone. */
  sandbox?: string | null;
  verbs?: unknown[];
  /** Its own data budget and what every pull naming it cost, decimal strings. */
  data_budget?: string;
  spent_usd?: string;
};
/** A row of `GET /read/plugins/index`, as far as the cards read it. */
type Offer = {
  id: string;
  name: string;
  version: string;
  publisher: string;
  /** Its manifest's `about`; `null` without one. */
  description?: string | null;
  panes: string[];
  layers?: { label: string }[];
  refused: { error: string; reason: string } | null;
  installed: unknown;
};

let open = false;
const waiting = new Set<() => void>();
const set = (to: boolean) => {
  open = to;
  for (const wake of waiting) wake();
};
const subscribe = (wake: () => void) => {
  waiting.add(wake);
  return () => void waiting.delete(wake);
};
const now = () => open;
export const openApps = () => set(true);
export const closeApps = () => set(false);

/** A card's act handed the link sheet: this sheet shows again once that one closes. */
let handed = false;
/** An act of a card: the link sheet takes over, where the kernel's verb is posted and its answer said. */
const hand = (form: "plugins" | "install", target?: string) => () => {
  closeApps();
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

function Card({
  eid,
  name,
  tile,
  by,
  state = null,
  why = null,
  relaunch = null,
  say,
  adds,
  hosts = [],
  helpers = null,
  trades = false,
  spend,
  live,
  children,
}: {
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
  children?: React.ReactNode;
}) {
  const budget = spend && buys(spend) ? spend : null;
  const counts = [counted(adds.panes.length, "pane"), counted(adds.layers.length, "chart layer")].filter(Boolean).join(", ");
  const names = [...adds.panes, ...adds.layers].join(", ");
  return (
    <li className="pl-card" data-eid={eid}>
      <div className="pl-head">
        <span className="pl-mark" aria-hidden="true">
          {tile}
        </span>
        <div className="pl-who">
          <h4 className="pl-name">
            <span className="pl-name-text">{name}</span>
            {live && <LiveMark eid={`${eid}.live`} />}
          </h4>
          {by && <div className="pl-by">{by}</div>}
        </div>
        {state && (
          <span className={state === "On" ? "st yours pl-state" : "pl-state"} data-eid={`${eid}.state`}>
            {state}
          </span>
        )}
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
          Data budget {money(budget.data_budget)} · {money(budget.spent_usd)} spent
        </div>
      )}
      {hosts.length > 0 && (
        <ul className="pl-hosts" aria-label="What it reaches">
          {hosts.map((host) => (
            <li key={host} className="pl-host">
              {host}
            </li>
          ))}
        </ul>
      )}
      {(children || budget) && (
        <div className="pl-acts">
          {children}
          {budget && (
            <Button size="small" data-eid={`${eid}.set-budget`} onClick={hand("plugins", budget.id)}>
              Set budget
            </Button>
          )}
        </div>
      )}
    </li>
  );
}

function Held({ row, say }: { row: Row; say: string | null }) {
  const dev = row.source === "dev";
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      tile={<Tile id={row.id} glyph={dev ? FlaskConical : Blocks} />}
      by={dev ? row.version : [row.publisher, row.version].filter(Boolean).join(" · ")}
      {...stateOf(row, !dev)}
      say={say}
      adds={{ panes: labels(row.ui?.panes), layers: labels(row.layers) }}
      helpers={helpersOf(row.sidecars)}
      trades={row.ui?.trades}
      spend={row}
      live={row.live === true}
    >
      {!dev && (
        <>
          <Button size="small" data-eid={`apps.${row.id}.turn`} onClick={hand("plugins")}>
            {row.enabled ? "Turn off" : "Turn on"}
          </Button>
          <Button size="small" className="confirm-go" data-eid={`apps.${row.id}.remove`} onClick={hand("plugins")}>
            Remove
          </Button>
        </>
      )}
    </Card>
  );
}

/** A plugin the agent wrote: its seated version, else its newest, the hosts the seated one reaches, and its switch. */
function Yours({ row, say }: { row: Row; say: string | null }) {
  const n = row.written?.seated ?? row.written?.head;
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      tile={<Tile id={row.id} glyph={Sparkles} />}
      by={`${row.id}@${n ?? ""}`}
      {...stateOf(row, true)}
      say={say}
      adds={{ panes: labels(row.ui?.panes), layers: labels(row.layers) }}
      hosts={row.written?.hosts ?? []}
      trades={row.ui?.trades}
    >
      <Button size="small" data-eid={`apps.${row.id}.turn`} onClick={hand("plugins")}>
        {row.enabled ? "Turn off" : "Turn on"}
      </Button>
    </Card>
  );
}

/** A plugin shipped with Taji: its switch, what the next launch makes of it where that waits, its budget where it may buy data. */
function Feature({ row, say }: { row: Row; say: string | null }) {
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      tile={<Tile id={row.id} glyph={Blocks} />}
      {...stateOf(row, true)}
      relaunch={relaunchOf(row)}
      say={say}
      adds={{ panes: labels(row.ui?.panes), layers: labels(row.layers) }}
      helpers={helpersOf(row.sidecars)}
      trades={row.ui?.trades}
      spend={row}
    >
      <Button size="small" data-eid={`apps.${row.id}.turn`} onClick={hand("plugins")}>
        {switchedOn(row) ? "Turn off" : "Turn on"}
      </Button>
      {row.kind && (
        <Button size="small" data-eid={`apps.${row.id}.connections`} onClick={connections(row.id)}>
          Open in Connections
        </Button>
      )}
    </Card>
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
  const linking = useLinkOpen();
  useEffect(() => {
    if (linking || !handed) return;
    handed = false;
    openApps();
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
            {installed.length > 0 && (
              <Section name="Installed" eid="installed">
                <ul className="pl-grid">
                  {installed.map((row) => (
                    <Held key={row.id} row={row} say={sayOf(row)} />
                  ))}
                </ul>
              </Section>
            )}
            {yours.length > 0 && (
              <Section name="Yours" eid="yours" say="Written by your agent.">
                <ul className="pl-grid">
                  {yours.map((row) => (
                    <Yours key={row.id} row={row} say={sayOf(row)} />
                  ))}
                </ul>
              </Section>
            )}
            {dev.length > 0 && (
              <Section name="Development" eid="development" say="Loaded from your development folder.">
                <ul className="pl-grid">
                  {dev.map((row) => (
                    <Held key={row.id} row={row} say={sayOf(row)} />
                  ))}
                </ul>
              </Section>
            )}
            <Section name="Built in" eid="builtin" say="Ships with Taji.">
              <ul className="pl-grid">
                <Card
                  eid="apps.taji"
                  name="Taji"
                  tile={<Mark size={22} />}
                  say="The panes and chart layers that ship with Taji."
                  adds={{ panes: KINDS.map((one) => one.word), layers: own.flatMap((row) => labels(row.layers)) }}
                />
                {features.map((row) => (
                  <Feature key={row.id} row={row} say={sayOf(row)} />
                ))}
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
                    {available.map((offer) => {
                      const unsupported = offer.refused?.error === "unsupported";
                      return (
                        <Card
                          key={`${offer.id} ${offer.version}`}
                          eid={`apps.offer.${offer.id}`}
                          name={offer.name}
                          tile={<Tile id={offer.id} glyph={Blocks} />}
                          by={`${offer.publisher} · ${offer.version}`}
                          say={offer.description}
                          adds={{ panes: offer.panes, layers: labels(offer.layers) }}
                        >
                          <Button
                            size="small"
                            disabled={unsupported}
                            data-tip={unsupported ? refusal(409, offer.refused) : undefined}
                            data-eid={`apps.offer.${offer.id}.install`}
                            onClick={hand("install", offer.id)}
                          >
                            Install
                          </Button>
                        </Card>
                      );
                    })}
                  </ul>
                </Section>
              )
            )}
            {unset && (
              <p className="pl-foot" data-eid="apps.foot">
                No plugin registry is set up. Ask your agent to write a plugin.
              </p>
            )}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
