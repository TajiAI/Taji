// A first run's Vault step, `&form=seal`: the seal over the page's stage (`ui/src/first/First.tsx`), centred as the welcome's
// unlock is, then the backup password the kernel minted, shown once. It has no close: the step cannot be skipped. "I saved
// it", or a vault found sealed already, closes the view; the page hears the vault on `/ws/live` and the close.
import { CircleAlert, EyeOff, Lock, ShieldCheck } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { type LinkNode, invalidate, useNode } from "@taji/plugin";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { deviceIcon, deviceName, deviceNote } from "../link/device";
import { vaultCopy, vaultOf } from "../link/forms";
import { Saved } from "../link/Vault";
import { done } from "./Link";
import { seal } from "./vault";
import "./seal.css";

export default function Seal() {
  const link = useNode<LinkNode>("link").data;
  const [posting, setPosting] = useState(false);
  const [said, say] = useSaid();
  // The device could not ask: the next seal goes by the password alone.
  const [bare, setBare] = useState(false);
  const [minted, setMinted] = useState<{ password: string; by: string | null } | null>(null);
  const device = bare ? null : deviceName(link);
  const DeviceIcon = deviceIcon(link);
  const unbound = device === null ? null : deviceNote(link);
  const words = vaultCopy(link);
  // Sealed elsewhere before this view's own mint: nothing left to seal.
  const sealed = link !== undefined && vaultOf(link) !== "unsealed";
  useEffect(() => {
    if (sealed && minted === null && !posting) done();
  }, [sealed, minted, posting]);

  const sealIt = async () => {
    setPosting(true);
    say(null);
    const got = await seal(device);
    setPosting(false);
    if (got === "sealed") return done();
    if ("said" in got) {
      if (got.bare) setBare(true);
      return say(got.said);
    }
    setMinted({ password: got.password, by: device });
    void invalidate("link");
  };

  if (minted !== null) {
    const saved = words.saved(minted.by);
    return (
      <div className="seal" data-eid="first.seal.view" data-state="saved">
        <div className="seal-col">
          <Ring sealed>
            <Lock aria-hidden />
          </Ring>
          <h1>{saved.title}</h1>
          <p className="seal-lede">{saved.lede}</p>
          <Saved password={minted.password} eid="first.seal.saved" line={false} onSaved={done} />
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
    <div className="seal" data-eid="first.seal.view" data-state={posting ? "posting" : "idle"}>
      <div className="seal-col">
        <Ring>
          <DeviceIcon aria-hidden />
        </Ring>
        <h1>{words.mint.title}</h1>
        <p className="seal-lede">{words.mint.lede}</p>
        <div className="seal-acts">
          <Button variant="prominent" size="large" block autoFocus data-eid="first.seal.mint" disabled={link === undefined || posting} onClick={() => void sealIt()}>
            {device ? <DeviceIcon aria-hidden /> : <Lock aria-hidden />}
            {posting ? words.mint.busy : device ? `${words.mint.by} with ${device}` : words.mint.act}
          </Button>
          <Said as="p" className="seal-said" data-eid="first.seal.said" said={said} />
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

/** The device's ring, drawn round once the vault is sealed. */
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
