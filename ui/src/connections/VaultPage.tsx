// The vault's page: lock now, the 12-hour lock, the device, a new backup
// password, and forget everything. Every act is a `link/vault/*` verb that
// takes no secret, or the link sheet's vault or forget form; the page takes no secret.
import Said, { useSaid } from "@taji/kit/ui/Said";
import { refusal } from "../link/forms";
import { deviceName } from "../link/device";
import { openLink, unlockAgain } from "../link/Sheet";
import { VaultRows } from "../link/Vault";
import "../link/wipe.css";
import { type LinkNode, invalidate, useDisplayTz, verb } from "@taji/plugin";
import { Back } from "./Provider";
import Act from "@taji/kit/ui/Act";

/** The vault's state in one line, as the page head reads it; `short` for the list's narrow row, where a lock time means unlocked. */
export function useVaultLine(link: LinkNode | undefined, short = false): string {
  const zone = useDisplayTz();
  const vault = link?.vault;
  if (vault?.state === "unlocked") {
    if (typeof vault.locks_at === "number") {
      const at = new Date(vault.locks_at * 1000).toLocaleTimeString("en-US", { timeZone: zone, hour12: false, hour: "2-digit", minute: "2-digit" });
      return short ? `Locks at ${at}` : `Unlocked · locks at ${at}`;
    }
    if (vault.ttl_hours === null) return short ? "Never locks" : "Unlocked · nothing locks it";
    return "Unlocked";
  }
  if (vault?.state === "locked") return "Locked";
  return "Not sealed yet";
}

export default function VaultPage({ link, onBack }: { link: LinkNode | undefined; onBack: () => void }) {
  const line = useVaultLine(link);
  const state = link?.vault?.state;
  const device = deviceName(link);
  const [said, say] = useSaid();
  const lock = async () => {
    say(null);
    const answer = await verb("link/vault/lock", {});
    if (answer.status !== 200) say(refusal(answer.status, answer.body));
    await invalidate("link");
  };

  return (
    <div className="ppage vpage" data-eid="vault.page">
      <div className="ppage-head">
        <Back onBack={onBack} eid="vault.page.back" />
        <div className="ppage-title">
          <h2>Vault</h2>
        </div>
        <span className="ppage-cap" data-eid="vault.page.state">
          {line}
        </span>
      </div>
      <fieldset className="ppage-acts" disabled={link?.linking?.verb != null}>
        {state === "unlocked" && (
          <>
            <div className="vrows">
              <div className="vr">
                <span className="ls-label">Lock now</span>
                <Said className="vr-said" data-eid="vault.page.lock.said" said={said} />
                <Act className="vr-act" eid="vault.page.lock" onClick={() => void lock()}>
                  Lock
                </Act>
              </div>
              <VaultRows link={link} acts={{ door: () => openLink("vault") }} />
            </div>
            <div className="punlink">
              <Act variant="danger" className="vr-act" eid="vault.page.forget" onClick={() => openLink("forget")}>
                Forget everything
              </Act>
            </div>
          </>
        )}
        {state === "locked" && (
          <>
            <div className="vrows">
              <div className="vr">
                <span className="vr-val">{`Unlock to change ${device ? `${device}, ` : ""}the backup password or the locks.`}</span>
                <span className="vr-said" />
                <Act className="vr-act" eid="vault.page.unlock" onClick={() => unlockAgain()}>
                  Unlock
                </Act>
              </div>
            </div>
            <div className="punlink">
              <button type="button" className="ls-quiet wipe-arm" data-eid="vault.page.wipe" onClick={() => openLink("forget")}>
                Forgot the password? Forget everything
              </button>
            </div>
          </>
        )}
        {state !== "unlocked" && state !== "locked" && (
          <div className="vrows">
            <div className="vr">
              <span className="vr-said" />
              <Act className="vr-act" eid="vault.page.seal" onClick={() => openLink("vault")}>
                Seal your vault
              </Act>
            </div>
          </div>
        )}
      </fieldset>
    </div>
  );
}
