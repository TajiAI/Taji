// Terms & disclosures: each source whose manifest states its vendor's terms, by name, on a page of their own that the
// first run's foot and the Connections page each open with one quiet link. Nothing else draws a `terms` text.
import { Dialog } from "@base-ui/react/dialog";
import { useState } from "react";
import { named } from "@taji/kit/link/forms";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import { useNode } from "@taji/plugin";
import type { PluginKind } from "./model";
import "./terms.css";

/** Each plugin that states terms: its name and the text, in the kernel's order. */
export const termsOf = (plugins: (PluginKind & { name?: string })[] | undefined): { id: string; name: string; text: string }[] =>
  (plugins ?? []).flatMap((one) => (one.terms ? [{ id: one.id, name: one.name ?? named(one.id), text: one.terms }] : []));

/** The quiet link and the page it opens; nothing while no source states terms. */
export default function TermsLink({ eid }: { eid: string }) {
  const rows = termsOf(useNode<(PluginKind & { name?: string })[]>("plugins").data);
  const [open, setOpen] = useState(false);
  if (rows.length === 0) return null;
  return (
    <>
      <button type="button" className="terms-link" data-eid={eid} onClick={() => setOpen(true)}>
        Terms & disclosures
      </button>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <Dialog.Portal>
          <Dialog.Backdrop className="scrim" />
          <Dialog.Popup className="terms-float" data-eid="terms.page" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
            <div className="terms-top">
              <Dialog.Title className="terms-title">Terms & disclosures</Dialog.Title>
              <Close eid="terms.close" />
            </div>
            <dl className="terms-list">
              {rows.map((row) => (
                <div key={row.id} data-eid={`terms.${row.id}`}>
                  <dt>{row.name}</dt>
                  <dd>{row.text}</dd>
                </div>
              ))}
            </dl>
          </Dialog.Popup>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}
