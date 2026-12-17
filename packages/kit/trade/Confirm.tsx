// `OrderConfirm`, the one confirm behind every act that moves money (Send, Cancel, Halt) and a delete of many drawings, on `ui/Alert.tsx`. Focus lands on the safe answer, Esc keeps, and the act fires once — the button, Keep and Esc are
// dead while its post is in flight, so the confirm cannot be closed and asked again over a post still out. Keep and the act are `Act`s: a destructive act and a Sell `danger`, a Buy `prominent`.
// On the phone it is the sheet's review (`ui/Sheet.tsx`, hugging what it says): the act its one commit, Keep under it;
// held while the post is out, which only its Close and Back can shut; refused, over its line, while the link is down.
// A sheet already up (the phone ticket's answer) draws `SheetConfirm` in place, on its own `useConfirmGo`.
import { useRef, useState, type ReactNode } from "react";
import { useCompact } from "../shell/compact";
import { useRefused } from "../state/link";
import { Alert } from "../ui/Alert";
import PhoneSheet from "../ui/Sheet";
import { useDrag } from "../ui/drag";
import "./confirm.css";
import Act from "../ui/Act";

type ConfirmProps = {
  open: boolean;
  onClose(): void;
  onConfirm(): void | Promise<void>;
  title: string;
  eid: string;
  children: ReactNode;
  keep: string;
  act: string;
  tone: "danger" | "buy" | "sell";
};

const TONE = { danger: "danger", buy: "prominent", sell: "danger" } as const;

/** The act's one post: dead while it is out, and in a sheet while the link is down. */
export function useConfirmGo(sheet: boolean) {
  const [busy, setBusy] = useState(false);
  // Two taps inside one render both read `busy` false.
  const out = useRef(false);
  const down = useRefused("Orders");
  const go = async (onConfirm: () => void | Promise<void>) => {
    if (out.current || (sheet && down.refused)) return;
    out.current = true;
    setBusy(true);
    try {
      await onConfirm();
    } finally {
      out.current = false;
      setBusy(false);
    }
  };
  return { busy, down, go };
}

/** The confirm as a sheet's body: its lines, the act its one commit, Keep under it. */
export function SheetConfirm({ eid, children, keep, act, tone, onClose, onConfirm, go }: Omit<ConfirmProps, "open" | "title"> & { go: ReturnType<typeof useConfirmGo> }) {
  const { busy, down } = go;
  return (
    <div className="confirm cf-sheet" data-eid={eid}>
      <div className="cf-lines">{children}</div>
      <div className="cf-foot">
        {down.line}
        <Act variant={TONE[tone]} data-commit eid={`${eid}.${tone === "danger" ? "confirm" : "send"}`} disabled={busy || down.refused} {...down.describe} onClick={() => void go.go(onConfirm)}>
          {busy ? "Sending…" : act}
        </Act>
        <Act eid={`${eid}.keep`} disabled={busy} onClick={onClose}>
          {keep}
        </Act>
      </div>
    </div>
  );
}

export default function OrderConfirm({ open, onClose, onConfirm, title, eid, children, keep, act, tone }: ConfirmProps) {
  const keepRef = useRef<HTMLButtonElement>(null);
  const drag = useDrag();
  const sheet = useCompact() !== null;
  const go = useConfirmGo(sheet);

  if (sheet)
    return (
      <PhoneSheet open={open} height="hug" onHeight={() => {}} onClose={onClose} held={go.busy} title={title}>
        <SheetConfirm eid={eid} keep={keep} act={act} tone={tone} onClose={onClose} onConfirm={onConfirm} go={go}>
          {children}
        </SheetConfirm>
      </PhoneSheet>
    );

  return (
    <Alert.Root open={open} onOpenChange={(now) => !now && !go.busy && onClose()}>
      <Alert.Popup className="confirm" data-eid={eid} initialFocus={keepRef} ref={drag.ref}>
        <Alert.Title data-drag>{title}</Alert.Title>
        <Alert.Description className="cf-lines" render={<div />}>
          {children}
        </Alert.Description>
        <Alert.Actions>
          <Alert.Close ref={keepRef} data-eid={`${eid}.keep`} disabled={go.busy}>
            {keep}
          </Alert.Close>
          <Act variant={TONE[tone]} eid={`${eid}.${tone === "danger" ? "confirm" : "send"}`} disabled={go.busy} onClick={() => void go.go(onConfirm)}>
            {act}
          </Act>
        </Alert.Actions>
      </Alert.Popup>
    </Alert.Root>
  );
}

/** A place refused for legs only Taji would hold (`held_exits`): what was sent, the kernel's reason (`<eid>.why`), and the
 *  act that sends it again with `held: true`; drawn in place given a sheet's `go`, else as `OrderConfirm`. */
export function HeldConfirm({ eid, line, why, act, tone, onClose, onConfirm, go }: Omit<ConfirmProps, "open" | "title" | "keep" | "children"> & { line: ReactNode; why: string; go?: ReturnType<typeof useConfirmGo> }) {
  const lines = (
    <>
      <div className="num">{line}</div>
      <div data-eid={`${eid}.why`}>{why}</div>
    </>
  );
  return go ? (
    <SheetConfirm eid={eid} keep="Cancel" act={act} tone={tone} onClose={onClose} onConfirm={onConfirm} go={go}>
      {lines}
    </SheetConfirm>
  ) : (
    <OrderConfirm open onClose={onClose} onConfirm={onConfirm} title="Taji holds these exits" eid={eid} keep="Cancel" act={act} tone={tone}>
      {lines}
    </OrderConfirm>
  );
}
