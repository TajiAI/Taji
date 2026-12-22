// A first run's Vault step, `&form=seal`: the seal over the page's stage (`ui/src/first/First.tsx`), centred as the welcome's
// unlock is: the backup password shown once, then "I saved it", which seals (`useSeal`) and closes the view, as a vault
// found sealed already does. It has no close: the step cannot be skipped. The page hears the vault on `/ws/live` and the close.
import { CircleAlert, EyeOff, Lock, ShieldCheck } from "lucide-react";
import { useEffect, type ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { type LinkNode, useNode } from "@taji/plugin";
import { deviceIcon, deviceNote } from "../link/device";
import { vaultCopy, vaultOf } from "../link/forms";
import { Saved } from "../link/Vault";
import { done } from "./Link";
import { useSeal } from "./useSeal";
import "./seal.css";

export default function Seal() {
  const link = useNode<LinkNode>("link").data;
  const sealing = useSeal(link);
  const { device, password } = sealing;
  const DeviceIcon = deviceIcon(link);
  const unbound = device === null ? null : deviceNote(link);
  const words = vaultCopy(link);
  // Sealed elsewhere before this view showed a password: nothing left to seal.
  const sealed = link !== undefined && vaultOf(link) !== "unsealed";
  useEffect(() => {
    if (sealed && password === null) done();
  }, [sealed, password]);

  if (password !== null) {
    const saved = words.saved(device);
    return (
      <div className="seal" data-eid="first.seal.view" data-state="saved">
        <div className="seal-col">
          <Ring sealed>
            <Lock aria-hidden />
          </Ring>
          <h1>{saved.title}</h1>
          <p className="seal-lede">{saved.lede}</p>
          <Saved password={password} eid="first.seal.saved" line={false} {...sealing.shown} onSaved={async () => void ((await sealing.save()) && done())} />
          <ul className="seal-facts">
            <li>
              <CircleAlert aria-hidden />
              {saved.fact}
            </li>
          </ul>
        </div>
      </div>
    );
  }
  const [stays, unseen] = words.mint.facts;
  return (
    <div className="seal" data-eid="first.seal.view" data-state="idle">
      <div className="seal-col">
        <Ring>
          <DeviceIcon aria-hidden />
        </Ring>
        <h1>{words.mint.title}</h1>
        <p className="seal-lede">{words.mint.lede}</p>
        <div className="seal-acts">
          <Button variant="prominent" size="large" block autoFocus data-eid="first.seal.mint" disabled={link === undefined} onClick={sealing.show}>
            {device ? <DeviceIcon aria-hidden /> : <Lock aria-hidden />}
            {device ? `${words.mint.by} with ${device}` : words.mint.act}
          </Button>
        </div>
        <ul className="seal-facts" data-eid="first.seal.facts">
          <li>
            <ShieldCheck aria-hidden />
            {stays}
          </li>
          <li>
            <EyeOff aria-hidden />
            {unseen}
          </li>
        </ul>
        {unbound && <p className="seal-note">{unbound}</p>}
      </div>
    </div>
  );
}

/** The device's ring, drawn round over the backup password. */
function Ring({ sealed = false, children }: { sealed?: boolean; children: ReactNode }) {
  return (
    <div className="seal-ring" data-sealed={sealed || undefined}>
      <svg viewBox="0 0 92 92" aria-hidden="true">
        <circle className="bg" cx="46" cy="46" r="45" />
        <circle className="fg" cx="46" cy="46" r="45" />
      </svg>
      {children}
    </div>
  );
}
