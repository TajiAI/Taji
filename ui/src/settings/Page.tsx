// Settings: this device's settings, apart from Connections, in one card of titled sections: the vault's row (its page in place), the
// Recorder's row (its page in place) and Open Taji at login where the window can; then Voice mode, its own titled card. Every figure is the kernel's (`link`, `recorder`,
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

  // Back to the list returns focus to the row that opened the page: its button, the row itself taking none.
  useEffect(() => {
    const was = prev.current;
    prev.current = shown;
    if (was && shown === null) document.querySelector<HTMLElement>(`[data-eid="${was}.row"] .row-go`)?.focus();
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
              <Card className="settings-card">
                <Group eid="settings.vault">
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
                </Group>
                <Group eid="settings.recorder">
                  <RecorderRow selected={false} onPick={() => show("recorder")} />
                </Group>
                {canOpenAtLogin() && (
                  <Group eid="settings.startup" title="Startup">
                    <OpenAtLogin />
                  </Group>
                )}
              </Card>
              <section className="settings-sec" data-eid="settings.voice" aria-labelledby="settings.voice.title">
                <h2 className="settings-sec-title" id="settings.voice.title">
                  Voice mode
                </h2>
                <Card className="settings-card">
                  <Voice />
                </Card>
              </section>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

/** One setting's section in the page's one card, a hairline above it: its `h2`, then its rows. With no `title` its one
 *  row's name, the section's own, is the `h2` (`${eid}.title`), so the name shows once. */
function Group({ eid, title, children }: { eid: string; title?: string; children: ReactNode }) {
  return (
    <section className="settings-grp" data-eid={eid} aria-labelledby={`${eid}.title`}>
      {title && (
        <h2 className="settings-grp-title" id={`${eid}.title`}>
          {title}
        </h2>
      )}
      <div className="settings-grp-body">{children}</div>
    </section>
  );
}

type VaultRow = { line: string; state: string | undefined };
const vaultCol = createColumnHelper<typeof features, VaultRow>();
/** The vault's one row: its state, then Manage (the row's own pick) or Seal. */
const vaultColumns = vaultCol.columns([
  vaultCol.display({
    id: "name",
    header: "",
    cell: (c) => (
      <span className="prov-id">
        <h2 className="prov-name" id="settings.vault.title">
          Vault
        </h2>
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
          Manage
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

