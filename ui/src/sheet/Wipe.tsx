// The way out of a lost backup password: forget the vault, behind an `Alert`, so the welcome and the vault form
// can offer the seal again. Every key goes with it.
import { AlertDialog } from "@base-ui/react/alert-dialog";
import { useRef, useState } from "react";
import { Alert } from "@taji/kit/ui/Alert";
import { invalidate } from "@taji/plugin";
import { useDrag } from "@taji/kit/ui/drag";
import { stood } from "./Link";
import { forget, forgotten } from "./vault";
import "../link/wipe.css";
import Act from "@taji/kit/ui/Act";

/** `button` is the host's quiet text-button class; a refusal goes to the host's own error slot; `disabled` while the host's own vault verb runs. */
export default function Wipe({
  button,
  eid,
  disabled = false,
  onRefused,
  onWiped,
}: {
  button: string;
  eid: string;
  disabled?: boolean;
  onRefused: (words: string) => void;
  onWiped: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [posting, setPosting] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const drag = useDrag();

  const wipe = async () => {
    if (!stood()) return;
    setPosting(true);
    const refused = await forget();
    setPosting(false);
    setOpen(false);
    if (refused !== null) return onRefused(refused);
    onWiped();
    await invalidate("link");
  };

  return (
    <Alert.Root open={open} onOpenChange={setOpen}>
      <AlertDialog.Trigger className={`${button} wipe-arm`} data-eid={eid} disabled={disabled}>
        Forgot the password? Forget everything
      </AlertDialog.Trigger>
      <Alert.Popup data-eid={`${eid}.armed`} initialFocus={cancel} ref={drag.ref}>
        <Alert.Icon />
        <Alert.Title data-drag>Forget everything?</Alert.Title>
        <Alert.Description>{forgotten()}</Alert.Description>
        <Alert.Actions>
          <Act variant="danger" eid={`${eid}.confirm`} disabled={posting} onClick={() => void wipe()}>
            Forget everything
          </Act>
          <Alert.Close ref={cancel} data-eid={`${eid}.cancel`}>
            Cancel
          </Alert.Close>
        </Alert.Actions>
      </Alert.Popup>
    </Alert.Root>
  );
}
