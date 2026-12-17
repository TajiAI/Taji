// Quit Taji, the one way to stop the kernel from the window: it names what runs
// and what Taji holds (the kernel's `busy`) before it asks the window
// (`taji.quit`, or posts `ui/quit` in a browser tab), and asks the kernel at
// once when `busy` names none: a quit refused over held exits opens the confirm
// on the kernel's list. And the first close of the window, which says once that
// Taji keeps running.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Alert } from "@taji/kit/ui/Alert";
import { askedClose, onAsked } from "./asked";
import { useNode, verb } from "@taji/plugin";
import { useDrag } from "@taji/kit/ui/drag";
import "@taji/kit/trade/confirm.css";
import { heldRefusal, quitSaid, type Busy } from "./running";
import Act from "@taji/kit/ui/Act";

type Quitter = (stopExits: boolean) => Promise<string[] | null | undefined>;
/** The window preload's (`window/src/preload.ts`); absent in a browser tab. */
const quitBridge = (): Quitter | undefined => (window as unknown as { taji?: { quit?: Quitter } }).taji?.quit;

/** `ui/quit`, stopping held exits too when `stopExits`: the kernel's `held` when it refused over them. */
async function quit(stopExits: boolean): Promise<string[] | null | undefined> {
  const bridge = quitBridge();
  if (bridge) return bridge(stopExits);
  const answer = await verb("ui/quit", stopExits ? { stop_exits: true } : {});
  return heldRefusal(answer.status, answer.body);
}

/** Quit Taji: `confirm` asks first while `busy` names anything or the kernel refuses over held exits, naming them. */
export function useQuit(): { ask: () => void; confirm: ReactNode } {
  const busy = useNode<Busy>("busy").data;
  const names = busy?.running ?? [];
  /** What the open confirm names held; null while it is closed. */
  const [held, setHeld] = useState<string[] | null>(null);
  const go = (stopExits: boolean) => void quit(stopExits).then((refused) => refused && setHeld(refused));
  const keep = useRef<HTMLButtonElement>(null);
  const drag = useDrag();
  const confirm = (
    <Alert.Root open={held !== null} onOpenChange={(now) => !now && setHeld(null)}>
      <Alert.Popup className="confirm" data-eid="quit.confirm" initialFocus={keep} ref={drag.ref}>
        <Alert.Title data-eid="quit.confirm.title" data-drag>Quit Taji?</Alert.Title>
        <Alert.Description className="cf-said" data-eid="quit.confirm.said">
          {quitSaid(names, held ?? [])}
        </Alert.Description>
        <Alert.Actions>
          <Alert.Close ref={keep} data-eid="quit.confirm.keep">
            Keep running
          </Alert.Close>
          <Act variant="danger" eid="quit.confirm.go" onClick={() => go((held ?? []).length > 0)}>
            Quit Taji
          </Act>
        </Alert.Actions>
      </Alert.Popup>
    </Alert.Root>
  );
  const shown = busy?.held ?? [];
  return { ask: () => (names.length + shown.length > 0 ? setHeld(shown) : go(false)), confirm };
}

export function QuitButton({ className, eid }: { className: string; eid: string }) {
  const { ask, confirm } = useQuit();
  return (
    <>
      <button type="button" className={className} data-eid={eid} onClick={ask}>
        Quit Taji
      </button>
      {confirm}
    </>
  );
}

/** Asked by the window on its first close (`#close=once`); Close window closes it, and later closes just close. */
export function CloseOnce() {
  const [open, setOpen] = useState(false);
  const { ask, confirm } = useQuit();
  const popup = useRef<HTMLDivElement>(null);
  useEffect(() => onAsked(() => askedClose() && setOpen(true)), []);

  return (
    <>
      <Alert.Root open={open} onOpenChange={(now) => !now && setOpen(false)}>
        {/* It opens on the window's close, not an act in the page: focus the sheet, so Close window wears no ring unasked. */}
        <Alert.Popup className="confirm" data-eid="close.once" ref={popup} initialFocus={popup}>
          <Alert.Description className="close-said" data-eid="close.once.said">
            Taji keeps running so what runs in it does. Quit Taji stops it.
          </Alert.Description>
          <Alert.Actions>
            <Alert.Close variant="prominent" data-eid="close.once.close" onClick={() => window.close()}>
              Close window
            </Alert.Close>
            <Act
              eid="close.once.quit"
              onClick={() => {
                setOpen(false);
                ask();
              }}
            >
              Quit Taji
            </Act>
          </Alert.Actions>
        </Alert.Popup>
      </Alert.Root>
      {confirm}
    </>
  );
}
