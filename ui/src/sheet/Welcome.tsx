// A first run's welcome, `&form=welcome`: the unlock of a locked vault, over the page's welcome stage
// (`ui/src/first/First.tsx`), which keeps the top bar and the board. It closes itself once an unlock's done line has
// stood, or when the vault is no longer locked; the page hears the vault on `/ws/live` and the close. An unsealed
// vault has no welcome: the page's hero stands, and the link sheet seals at the first Link.
import { Fingerprint, KeyRound } from "lucide-react";
import { useEffect, useRef, useState, type SubmitEvent } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { Field, Input } from "@taji/kit/liquikit/field";
import { type LinkNode, invalidate, useNode } from "@taji/plugin";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Art, Lead } from "../first/Hero";
import { deviceName } from "../link/device";
import type { Phase } from "../link/FieldRow";
import { vaultCopy, vaultOf } from "../link/forms";
import { done } from "./Link";
import { unlock, unlockBy, type Unlocked } from "./vault";
import Wipe from "./Wipe";

/** How long the unlock's done line stands before the view closes. */
const LINGER = 1200;

export default function Welcome() {
  const link = useNode<LinkNode>("link").data;
  const vault = vaultOf(link);
  const [phase, setPhase] = useState<Phase>("idle");
  const [said, say] = useSaid();
  const [password, setPassword] = useState("");
  // `said` is why the device cannot open the vault now: a note under the password field, not its error.
  const [note, setNote] = useState(false);
  // The unlock by the backup password, asked for or forced by the device.
  const [backup, setBackup] = useState(false);
  // The unlock this welcome made, so its done line stands once the vault reads unlocked.
  const [finished, setFinished] = useState(false);
  // The welcome fading out before the view closes, the page's board fading in after.
  const [leaving, setLeaving] = useState(false);
  const words = vaultCopy(link).unlock;
  const device = deviceName(link);
  // The device opens the vault where it can and holds a slot; else the password does.
  const asks = device !== null && link?.vault?.device?.enrolled === true;
  const typing = backup || !asks;
  const field = useRef<HTMLInputElement>(null);
  const welcome = useRef<HTMLFormElement>(null);

  const ready = link !== undefined;
  useEffect(() => {
    if (ready) field.current?.focus();
  }, [ready]);

  const leave = () => {
    setLeaving(true);
    const fade = parseFloat(getComputedStyle(welcome.current!).transitionDuration) * 1000;
    setTimeout(done, fade);
  };
  // A vault no longer locked (opened elsewhere, or forgotten) leaves nothing here to unlock: the board.
  useEffect(() => {
    if (ready && vault !== "locked" && !finished && phase !== "posting" && !leaving) leave();
  }, [ready, vault, finished, phase]);
  const refuse = (words: string, noted = false) => {
    say(words);
    setNote(noted);
    setPhase("refused");
  };
  const begin = () => {
    say(null);
    setPhase("posting");
  };
  const unlocked = async () => {
    setFinished(true);
    setPhase("done");
    setTimeout(leave, LINGER);
    await invalidate("link");
  };
  const unlockIt = async (run: () => Promise<Unlocked>) => {
    const got = await run();
    if (got === "ok") return unlocked();
    if (got === "cancelled") return setPhase("idle");
    if ("backup" in got) {
      setBackup(true);
      return refuse(got.backup, true);
    }
    refuse(got.said);
  };
  // A vault that locks under the welcome asks for the unlock again, not a Continue that cannot open it.
  const was = useRef(vault);
  useEffect(() => {
    if (was.current === "unlocked" && vault === "locked") {
      setFinished(false);
      setPhase("idle");
    }
    was.current = vault;
  }, [vault]);
  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (phase === "posting" || phase === "done") return;
    if (typing && password === "") return refuse("Type your backup password");
    begin();
    if (!typing) return unlockIt(() => unlock(device!));
    const typed = password;
    setPassword("");
    const refused = await unlockBy(typed);
    if (refused === null) return unlocked();
    refuse(refused);
  };

  return (
    <div className="first warm" data-eid="first" data-stage={leaving ? "board" : "welcome"} data-state={phase}>
      <div className="first-stages">
        <form className="welcome first-stage" data-eid="first.welcome" onSubmit={submit} noValidate ref={welcome}>
          <Lead />
          <div className="entry" data-eid="first.entry">
            <div className="field">
              {typing && phase !== "done" ? (
                <>
                  {/* Names the secret for a password manager; nobody types it. Mounted with the password field:
                    Chrome's form check reads only controls it has not seen, so one mounted with the welcome reads
                    as missing once Use backup password or a lock brings the field. */}
                  <input type="text" autoComplete="username" value="taji vault" readOnly hidden />
                  <Field.Root className="pw" invalid={phase === "refused" && !note}>
                    <Field.Label>Backup password</Field.Label>
                    <Input
                      ref={field}
                      type="password"
                      name="password"
                      required
                      data-eid="first.password"
                      autoComplete="current-password"
                      spellCheck={false}
                      disabled={!ready}
                      value={password}
                      onChange={(event) => setPassword(event.target.value)}
                    />
                  </Field.Root>
                </>
              ) : (
                phase !== "done" && <div className="seg-note">{words.lede}</div>
              )}
            </div>
            <div className="foot">
              {phase === "done" ? (
                <span className="done" data-eid="first.said">
                  <span className="dot" />
                  {words.done}
                </span>
              ) : (
                <>
                  <Button block className="auth" type="submit" data-eid="first.unlock" disabled={!ready || phase === "posting"}>
                    {typing ? <KeyRound aria-hidden /> : <Fingerprint aria-hidden />}
                    {phase === "posting" ? words.busy : typing ? words.act : `${words.act} with ${device}`}
                  </Button>
                  {asks && !typing && (
                    <Button block className="auth" data-eid="first.backup" disabled={phase === "posting"} onClick={() => setBackup(true)}>
                      <KeyRound aria-hidden />
                      Use backup password
                    </Button>
                  )}
                  <Said className="refused" data-eid="first.said" said={phase === "refused" ? said : null} />
                </>
              )}
            </div>
            {phase !== "done" && <Wipe button="text-btn" eid="first.wipe" disabled={phase === "posting"} onRefused={refuse} onWiped={leave} />}
          </div>
          <Art on={!leaving} />
        </form>
      </div>
    </div>
  );
}
