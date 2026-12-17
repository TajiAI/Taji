// Settings: this device's settings, apart from Connections. The vault's row (its page in place), the Recorder's row (its
// page in place), Open Taji at login where the window can, and Voice. Every figure is the kernel's (`link`, `recorder`,
// the voice reads); the page holds only which page is open.
import { createColumnHelper } from "@tanstack/react-table";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { LinkNode } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import Table, { features } from "@taji/kit/table/Table";
import Card from "@taji/kit/ui/Card";
import { openLink, useLinkOpen } from "../link/Sheet";
import { onPhone } from "@taji/plugin/host";
import VaultPage, { useVaultLine } from "../connections/VaultPage";
import { RecorderPage, RecorderRow } from "../connections/Recorder";
import OpenAtLogin, { canOpenAtLogin } from "../connections/OpenAtLogin";
import Voice from "../connections/Voice";
import { useSheetClear } from "../connections/clear";
import { openedQuery } from "../shell/asked";
import "../connections/page.css";
import "./settings.css";

type Shown = "vault" | "recorder" | null;
const OPENED = openedQuery();

export default function Settings({ link }: { link: LinkNode | undefined }) {
  const vaultLine = useVaultLine(link, true);
  const main = useRef<HTMLDivElement>(null);
  const clear = useSheetClear(main);
  const [shown, show] = useState<Shown>(OPENED.get("vault") === "1" ? "vault" : OPENED.get("recorder") === "1" ? "recorder" : null);
  const sheet = useLinkOpen() && !onPhone();
  const prev = useRef<Shown>(shown);

  // Back to the list returns focus to the row that opened the page.
  useEffect(() => {
    const was = prev.current;
    prev.current = shown;
    if (was && shown === null) document.querySelector<HTMLElement>(`[data-eid="${was}.row"]`)?.focus();
  }, [shown]);

  useEffect(() => {
    // An open sheet takes Escape first; an open page takes it before the window's keymap, bound earlier, leaves for the desk.
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !sheet && shown !== null) {
        event.preventDefault();
        show(null);
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [sheet, shown]);

  const back = () => show(null);
  return (
    <div className="settings" data-eid="settings">
      <div className="settings-main" ref={main} style={clear !== null ? { paddingRight: clear } : undefined}>
        <div className="settings-page">
          <div className="settings-head" data-eid="settings.head">
            <h1 tabIndex={-1} data-eid="page.title">
              Settings
            </h1>
          </div>
          {shown === "vault" ? (
            <VaultPage link={link} onBack={back} />
          ) : shown === "recorder" ? (
            <RecorderPage onBack={back} />
          ) : (
            <>
              <Section eid="settings.vault" title="Vault">
                <Card>
                  <div data-eid="vault.list">
                    <Table
                      columns={vaultColumns}
                      rows={[{ line: vaultLine, state: link?.vault?.state }]}
                      rowKey={() => "vault"}
                      empty=""
                      onRow={() => show("vault")}
                      rowProps={() => ({ "data-eid": "vault.row" })}
                    />
                  </div>
                </Card>
              </Section>
              <Section eid="settings.recorder" title="Recorder">
                <Card>
                  <RecorderRow selected={false} onPick={() => show("recorder")} />
                </Card>
              </Section>
              {canOpenAtLogin() && (
                <Section eid="settings.startup" title="Startup">
                  <Card>
                    <OpenAtLogin />
                  </Card>
                </Section>
              )}
              <Section eid="settings.voice" title="Voice">
                <Voice />
              </Section>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function Section({ eid, title, children }: { eid: string; title: string; children: ReactNode }) {
  return (
    <section className="settings-sec" data-eid={eid}>
      <h2>{title}</h2>
      {children}
    </section>
  );
}

type VaultRow = { line: string; state: string | undefined };
const vaultCol = createColumnHelper<typeof features, VaultRow>();
/** The vault's one row: its state, then Settings (the row's own pick) or Seal. */
const vaultColumns = vaultCol.columns([
  vaultCol.display({
    id: "name",
    header: "",
    cell: (c) => (
      <span className="prov-id">
        <span className="prov-name">Vault</span>
        <span className="prov-cap" data-eid="vault.row.state">
          {c.row.original.line}
        </span>
      </span>
    ),
  }),
  vaultCol.display({
    id: "act",
    header: "",
    meta: { width: "120px" },
    cell: (c) =>
      c.row.original.state === "unlocked" || c.row.original.state === "locked" ? (
        <Button variant="glass" size="small" data-eid="vault.settings">
          Settings
        </Button>
      ) : (
        <Button
          variant="glass"
          size="small"
          data-eid="vault.settings"
          onClick={(event) => {
            event.stopPropagation();
            openLink("vault");
          }}
        >
          Seal
        </Button>
      ),
  }),
]);

