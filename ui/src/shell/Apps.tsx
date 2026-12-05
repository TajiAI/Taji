// The Plugins sheet, opened by the left bar's Plugins (`side.apps`): what Taji can add, in cards. The page's token cannot
// post `plugins/*` (the link sheet's alone), so every act closes this and opens it: Turn off, Turn on and Remove at its
// own list, Install at the offer's consent page (`ui/src/sheet/Install.tsx`).
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useSyncExternalStore } from "react";
import { Refused, useNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import { refusal } from "../link/forms";
import { openLink, useLinkOpen } from "../link/Sheet";
import { KINDS } from "./layout";
import "./apps.css";

// The shapes are the sheet's (`ui/src/sheet/Install.tsx`), which the page's code does not import: it holds the vault verbs.
/** A row of `GET /read/plugins`, as far as the cards read it. */
type Row = { id: string; name: string; version: string; source: "installed" | "dev" | "build"; publisher?: string; enabled: boolean; reason: string | null; ui?: { panes: { label: string }[] } | null; layers?: { label: string }[] };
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

/** What an unreadable index says: the kernel's own sentence. */
const reasonOf = (error: Error) => (error instanceof Refused ? refusal(error.status, error.body) : error.message);

function Card({ eid, name, by, line, panes, children }: { eid: string; name: string; by: string; line: string; panes: string[]; children?: React.ReactNode }) {
  return (
    <li className="pl-card" data-eid={eid}>
      <div className="pl-head">
        <span className="pl-name">{name}</span>
        <span className="pl-by">{by}</span>
      </div>
      <div className="pl-line">{line}</div>
      {panes.length > 0 && (
        <ul className="pl-panes" aria-label="What it adds">
          {panes.map((label) => (
            <li key={label} className="pl-pane">
              {label}
            </li>
          ))}
        </ul>
      )}
      {children && <div className="pl-acts">{children}</div>}
    </li>
  );
}

function Held({ row }: { row: Row }) {
  const dev = row.source === "dev";
  const state = row.enabled ? "On" : row.reason === "disabled" ? "Off" : `Off: ${row.reason}`;
  return (
    <Card
      eid={`apps.${row.id}`}
      name={row.name}
      by={dev ? "Development" : (row.publisher ?? "")}
      line={`${row.version} · ${state}${dev ? " · loaded from TAJI_PLUGINS" : ""}`}
      panes={(row.ui?.panes ?? []).map((pane) => pane.label)}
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
  // A plugin shipped with Taji that adds a pane or a chart layer; the compiled-in providers add neither.
  const features = held("build").filter((row) => (row.ui?.panes.length ?? 0) + (row.layers?.length ?? 0) > 0);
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
                    line={`${row.version} · ${row.enabled ? "On" : `Off: ${row.reason}`}`}
                    panes={[...(row.ui?.panes ?? []), ...(row.layers ?? [])].map((one) => one.label)}
                  />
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
