// A list row's state as the app's Switch. Unlinked: off, and on opens the link sheet (it stays off until `link` says
// linked). Linked: on, and off opens the unlink confirm, the provider page's own verbs; the key never leaves the vault
// without it. A keyless provider's switch is whether Taji reads its data.
import { openLink } from "../link/Sheet";
import Switch from "@taji/kit/ui/Switch";
import type { ProviderRow } from "./model";
import { OffSwitch } from "./Confirm";
import { switchData } from "./Provider";

export default function ProviderSwitch({ row, env }: { row: ProviderRow; env: boolean }) {
  const eid = `prov.${row.key}.link`;
  // A click on the switch is not a pick of the row.
  const keep = { onClick: (event: { stopPropagation: () => void }) => event.stopPropagation() };

  if (!row.form)
    return (
      <span className="prov-sw" {...keep}>
        <Switch eid={eid} label={`${row.on ? "Turn off" : "Turn on"} ${row.label}`} on={row.on} onValueChange={(next) => void switchData(row.key, next, row.linked)} />
      </span>
    );
  if (!row.linked)
    return (
      <span className="prov-sw" {...keep}>
        <Switch eid={eid} label={`Link ${row.label}`} on={false} onValueChange={(next) => next && openLink(row.form!)} />
      </span>
    );

  const data = row.kind === "data";
  return (
    <span className="prov-sw" {...keep}>
      <OffSwitch
        eid={eid}
        label={`Unlink ${row.label}`}
        disabled={env ? "Set in the environment" : undefined}
        title={`Unlink ${row.label}?`}
        words="Its key leaves your vault."
        act="Unlink"
        ask="prov.unlink"
        route={data ? "link/data/unlink" : "link/venue/unlink"}
        body={data ? { provider: row.key } : { venue: row.key }}
        node="link"
      />
    </span>
  );
}
