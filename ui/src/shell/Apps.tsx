// The Plugins sheet, opened by the left bar's Plugins (`side.apps`): what Taji can add, in cards. The page's token cannot
// post `plugins/*` (the link sheet's alone), so every act closes this and opens it: Turn off, Turn on and Remove at its
// own list, Install at the offer's consent page, Set budget at the plugin's own budget page (`ui/src/sheet/Install.tsx`).
// A plugin the agent wrote is Yours: its seated `<id>@N`, the hosts that version reaches and its switch; it has no Remove
// (`plugins/uninstall` refuses it). A card names the helpers its plugin runs beside it, one outside the sandbox said so; a
// plugin shipped with Taji that runs from boot has its switch, which the sheet turns on through your consent. A plugin
// with verbs, which may buy data while one runs, shows its data budget and what it has spent. A plugin granted trades
// (`[ui] trades`) says what its panes may do with your accounts and orders.
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useSyncExternalStore } from "react";
import { Refused, useNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { money } from "@taji/kit/book/rows";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import { refusal } from "../link/forms";
import { openLink, useLinkOpen } from "../link/Sheet";
import { KINDS } from "./layout";
import { helpersOf, stateOf, type Sidecar } from "./plugins";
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
  reason: string | null;
  ui?: { panes: { label: string }[]; trades?: boolean } | null;
  layers?: { label: string }[];
  written?: { head: number | null; seated: number | null; hosts: string[] } | null;
  /** Set on a plugin shipped with Taji that runs from boot, waiting for your consent or seated on it. */
  consent?: { digest: string } | null;
  sidecars?: Sidecar[];
  /** The sandbox its process runs in: a process plugin's alone. */
  sandbox?: string | null;
  verbs?: unknown[];
  /** Its own data budget and what every pull naming it cost, decimal strings. */
  data_budget?: string;
  spent_usd?: string;
};
/** A row of `GET /read/plugins/index`, as far as the cards read it. */
type Offer = { id: string; name: string; version: string; publisher: string; panes: string[]; refused: { error: string; reason: string } | null; installed: unknown };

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

/** Whether a plugin may buy data: a process plugin, which does only inside one of its verb calls still open. */
const buys = (row: Row) => row.sandbox != null && (row.verbs?.length ?? 0) > 0;

/** What a plugin granted trades may do, said on its card. */
const TRADES = "Trades: reads every account, stages orders in your ticket and asks to send them; each send waits for your approval.";

/** What an unreadable index says: the kernel's own sentence. */
const reasonOf = (error: Error) => (error instanceof Refused ? refusal(error.status, error.body) : error.message);

function Card({
  eid,
  name,
  by,
  line,
  panes,
  hosts = [],
  helpers = null,
  trades = false,
  spend,
  live,
  children,
}: {
  eid: string;
  name: string;
  by: string;
  line: string;
  panes: string[];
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
  return (
    <li className="pl-card" data-eid={eid}>
      <div className="pl-head">
        <span className="pl-name">
          {name}
          {live && <LiveMark eid={`${eid}.live`} />}
        </span>
        <span className="pl-by">{by}</span>
      </div>
      <div className="pl-line">{line}</div>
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
      {panes.length > 0 && (
        <ul className="pl-panes" aria-label="What it adds">
          {panes.map((label) => (
            <li key={label} className="pl-pane">
              {label}
            </li>
          ))}
        </ul>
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

function Held({ row }: { row: Row }) {
  const dev = row.source === "dev";
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      by={dev ? "Development" : (row.publisher ?? "")}
      line={`${row.version} · ${stateOf(row)}${dev ? " · loaded from your development folder" : ""}`}
      panes={(row.ui?.panes ?? []).map((pane) => pane.label)}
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
function Yours({ row }: { row: Row }) {
  const n = row.written?.seated ?? row.written?.head;
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      by="Yours"
      line={`${row.id}@${n ?? ""} · ${stateOf(row)}`}
      panes={[...(row.ui?.panes ?? []), ...(row.layers ?? [])].map((one) => one.label)}
      hosts={row.written?.hosts ?? []}
      trades={row.ui?.trades}
    >
      <Button size="small" data-eid={`apps.${row.id}.turn`} onClick={hand("plugins")}>
        {row.enabled ? "Turn off" : "Turn on"}
      </Button>
    </Card>
  );
}

function Section({ name, eid, children }: { name: string; eid: string; children: React.ReactNode }) {
  return (
    <section className="pl-sec" data-eid={`apps.sec.${eid}`}>
      <h3 className="pl-sec-name">{name}</h3>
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
  const held = (source: Row["source"]) => (rows.data ?? []).filter((row) => row.source === source);
  const installed = held("installed");
  const dev = held("dev");
  const yours = held("written");
  // A plugin shipped with Taji that adds a pane or a chart layer, runs a helper, runs from boot or may buy data; the
  // compiled-in providers do none of these.
  const features = held("build").filter((row) => (row.ui?.panes.length ?? 0) + (row.layers?.length ?? 0) + (row.sidecars?.length ?? 0) > 0 || row.consent || buys(row));
  const available = (index.data ?? []).filter((offer) => offer.installed === null);
  return (
    <Dialog.Root open={shown} onOpenChange={(next) => !next && closeApps()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="pl-scrim" data-eid="apps.scrim" />
        <Dialog.Popup className="apps" data-eid="apps" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <div className="pl-top">
            <Dialog.Title className="pl-title">Add panes and commands to Taji</Dialog.Title>
            <Close eid="apps.close" />
          </div>
          <div className="pl-body">
            <Section name="Installed" eid="installed">
              {installed.length === 0 ? (
                <p className="pl-none" data-eid="apps.none">
                  Nothing installed yet.
                </p>
              ) : (
                <ul className="pl-grid">
                  {installed.map((row) => (
                    <Held key={row.id} row={row} />
                  ))}
                </ul>
              )}
            </Section>
            {yours.length > 0 && (
              <Section name="Yours" eid="yours">
                <ul className="pl-grid">
                  {yours.map((row) => (
                    <Yours key={row.id} row={row} />
                  ))}
                </ul>
              </Section>
            )}
            {dev.length > 0 && (
              <Section name="Development" eid="development">
                <ul className="pl-grid">
                  {dev.map((row) => (
                    <Held key={row.id} row={row} />
                  ))}
                </ul>
              </Section>
            )}
            <Section name="Built in" eid="builtin">
              <ul className="pl-grid">
                <Card eid="apps.taji" name="Taji" by="Built in" line="The panes that ship with Taji." panes={KINDS.map((one) => one.word)} />
                {features.map((row) => (
                  <Card
                    key={row.id}
                    eid={`apps.${row.id}`}
                    name={row.name}
                    by="Built in"
                    line={`${row.version} · ${stateOf(row)}`}
                    panes={[...(row.ui?.panes ?? []), ...(row.layers ?? [])].map((one) => one.label)}
                    helpers={helpersOf(row.sidecars)}
                    trades={row.ui?.trades}
                    spend={row}
                  >
                    {row.consent ? (
                      <Button size="small" data-eid={`apps.${row.id}.turn`} onClick={hand("plugins")}>
                        {row.reason === "consent" ? "Turn on" : "Turn off"}
                      </Button>
                    ) : null}
                  </Card>
                ))}
              </ul>
            </Section>
            {index.error ? (
              <Section name="Available" eid="available">
                <p className="pl-none" role="alert" data-eid="apps.index.refused">
                  The plugin index could not be read: {reasonOf(index.error)}
                </p>
              </Section>
            ) : (
              available.length > 0 && (
                <Section name="Available" eid="available">
                  <ul className="pl-grid">
                    {available.map((offer) => {
                      const unsupported = offer.refused?.error === "unsupported";
                      return (
                        <Card key={`${offer.id} ${offer.version}`} eid={`apps.offer.${offer.id}`} name={offer.name} by={offer.publisher} line={offer.version} panes={offer.panes}>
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
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
