// A destructive act's second step, the popup of a `Popover.Root` around its trigger (or hung on `anchor`), below it and aligned to its
// end so it stays inside the card: what it does, the act in the danger ink, and Keep, which takes the focus. The list's
// unlink, a provider page's and the vault's Forget everything; `OffSwitch` and `UnlinkAct` wear it on a row.
import { Popover } from "@base-ui/react/popover";
import { useRef, useState, type RefObject } from "react";
import { invalidate, verb } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { PopoverPop } from "@taji/kit/ui/Pop";
import Switch from "@taji/kit/ui/Switch";
import { refusal } from "../link/forms";

export default function RowConfirm({ anchor, title, words, act, eid, busy = false, onAct }: { anchor?: RefObject<Element | null>; title: string; words: string; act: string; eid: string; busy?: boolean; onAct: () => void }) {
  const keep = useRef<HTMLButtonElement>(null);
  return (
    <PopoverPop anchor={anchor} align="end" className="confirm-pop" data-eid={`${eid}.confirm`} initialFocus={keep}>
      <Popover.Title className="confirm-title">{title}</Popover.Title>
      <Popover.Description className="confirm-words">{words}</Popover.Description>
      <div className="confirm-acts">
        <Button size="small" className="confirm-go" disabled={busy} data-eid={`${eid}.go`} onClick={onAct}>
          {act}
        </Button>
        <Popover.Close ref={keep} render={<Button size="small" />}>
          Keep
        </Popover.Close>
      </div>
    </PopoverPop>
  );
}

type Unlink = { title: string; words: string; act: string; ask: string; route: string; body: Record<string, unknown>; node: string };

/** A confirm's state: `go` posts `route` with `body`, says a refusal in the confirm's words, and rereads `node`. */
export function useConfirm({ route, body, node }: Pick<Unlink, "route" | "body" | "node">) {
  const [asking, setAsking] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // A refusal belongs to the confirm that raised it: opening or closing one clears it.
  const open = (next: boolean) => {
    setSaid(null);
    setAsking(next);
  };
  const go = async () => {
    setBusy(true);
    setSaid(null);
    const answer = await verb(route, body);
    setBusy(false);
    if (answer.status !== 200) return setSaid(refusal(answer.status, answer.body));
    setAsking(false);
    await invalidate(node);
  };
  return { asking, said, busy, open, go };
}

/** A list row's switch while on: flipped off, it asks `title` (`ask` the confirm's eid); `act` posts `route` with `body`,
 *  says a refusal in the confirm's words, and rereads `node`. */
export function OffSwitch({ eid, label, disabled, ...unlink }: Unlink & { eid: string; label: string; disabled?: string }) {
  const { asking, said, busy, open, go } = useConfirm(unlink);
  const anchor = useRef<HTMLSpanElement>(null);
  return (
    <Popover.Root open={asking} onOpenChange={(next) => next || open(false)}>
      <span className="prov-sw-anchor" role="group" ref={anchor}>
        <Switch eid={eid} label={label} on disabled={disabled} onValueChange={(next) => next || open(true)} />
      </span>
      <RowConfirm anchor={anchor} title={unlink.title} words={said ?? unlink.words} act={unlink.act} eid={unlink.ask} busy={busy} onAct={() => void go()} />
    </Popover.Root>
  );
}

/** A row's Unlink act: pressed, it asks `title` as `OffSwitch` does. */
export function UnlinkAct({ eid, label, ...unlink }: Unlink & { eid: string; label: string }) {
  const { asking, said, busy, open, go } = useConfirm(unlink);
  const anchor = useRef<HTMLSpanElement>(null);
  return (
    <Popover.Root open={asking} onOpenChange={(next) => next || open(false)}>
      <span className="prov-sw-anchor" role="group" ref={anchor}>
        <Button variant="glass" size="small" data-eid={eid} aria-label={label} onClick={() => open(true)}>
          Unlink
        </Button>
      </span>
      <RowConfirm anchor={anchor} title={unlink.title} words={said ?? unlink.words} act={unlink.act} eid={unlink.ask} busy={busy} onAct={() => void go()} />
    </Popover.Root>
  );
}
