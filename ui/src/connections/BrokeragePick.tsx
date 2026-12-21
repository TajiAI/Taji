// A "Link a brokerage" that names none: `trigger` opens a popover of the brokerages the Connections card lists
// (`brokerages`), each row opening its link form.
import { Popover } from "@base-ui/react/popover";
import { useState, type ReactElement } from "react";
import { useNode, type LinkNode } from "@taji/plugin";
import Float from "@taji/kit/ui/Float";
import { PopoverTrigger } from "@taji/kit/ui/Pop";
import { useLayer } from "@taji/kit/ui/Sheet";
import type { FormsNode } from "../link/forms";
import { openLink } from "../link/Sheet";
import type { Carded } from "./Cards";
import { brokerages, doorOf, providers, type CoverageNode } from "./model";
import Row, { ProviderLogo, RowList } from "./Row";

function Brokerages({ onPicked }: { onPicked: () => void }) {
  const link = useNode<LinkNode>("link").data;
  const node = useNode<CoverageNode>("data/coverage").data;
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const plugins = useNode<Carded[]>("plugins").data;
  if (!node || !forms || !plugins) return (
      <p className="pending-line" role="status" data-eid="brokerage.pick.pending">
        Reading brokerages…
      </p>
    );
  return (
    <RowList eid="brokerage.pick.rows">
      {brokerages(providers(node, link, forms, plugins)).map((row) => {
        const form = doorOf(link, row, forms)!;
        return (
          <Row
            key={row.key}
            eid={`brokerage.pick.${row.key}`}
            logo={<ProviderLogo provider={row.key} />}
            name={row.label}
            sub={plugins.find((one) => one.id === row.key)?.card?.value ?? undefined}
            chips={row.linked ? ["Linked"] : undefined}
            trailing={null}
            onOpen={() => {
              onPicked();
              openLink(form);
            }}
          />
        );
      })}
    </RowList>
  );
}

export default function BrokeragePick({ trigger }: { trigger: ReactElement }) {
  const [open, setOpen] = useState(false);
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={trigger} />
      <Popover.Portal container={useLayer()}>
        <Popover.Positioner className="presets-layer" side="top" align="start" sideOffset={6}>
          <Popover.Popup className="brokerage-pick" render={(props) => <Float {...props} corner="--r-glass-dialog" />} data-eid="brokerage.pick">
            <Popover.Title className="brokerage-pick-title">Link a brokerage</Popover.Title>
            <Brokerages onPicked={() => setOpen(false)} />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
