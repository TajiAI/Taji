// The phone's step-up: past five minutes of its last Face ID a by-hand act is refused 401 `passkey`, and `wire.ts` asks
// here. The Unlock ceremony runs again, on this device's passkey alone, for a fresh device token, then the act is sent
// once more. Open, it holds a history
// entry over whatever sheet it rises over (its depth kept), so Back cancels it and leaves the sheet, an order's review, as it was.
import { useEffect, useId, useRef, useState } from "react";
import { holdToken, wireToken } from "@taji/plugin/host";
import { Button } from "@taji/kit/liquikit/button";
import Card from "@taji/kit/ui/Card";
import { LINES } from "./Pair";
import { beginStepUp, unlock, useHeld } from "./passkey";
import "./phone.css";

let show: ((answer: (yes: boolean) => void) => void) | null = null;

/** The asker `askPasskey` registers: true once a fresh token is held. With no `StepUp` mounted, false. */
export function stepUp(): Promise<boolean> {
  return new Promise((answer) => (show ? show(answer) : answer(false)));
}

/** Mounted only while asked: no other modal's `aria-hidden` sweep catches it at rest. */
export default function StepUp() {
  const [asked, setAsked] = useState<((yes: boolean) => void) | null>(null);
  useEffect(() => {
    show = (answer) => setAsked(() => answer);
    return () => {
      show = null;
    };
  }, []);
  if (!asked) return null;
  return (
    <Ask
      done={(yes) => {
        setAsked(null);
        asked(yes);
      }}
    />
  );
}

function Ask({ done }: { done: (yes: boolean) => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const go = useRef<HTMLButtonElement>(null);
  const yes = useRef(false);
  const title = useId();
  const [refused, setRefused] = useState<string | null>(null);
  const [posting, setPosting] = useState(false);
  const line = refused === null ? null : (LINES[refused] ?? null);

  // Begun as it opens (`passkey.ts`), so Unlock's first await is the browser's own call.
  const { held, renew } = useHeld(() => beginStepUp(wireToken()));

  useEffect(() => {
    dialog.current!.showModal();
    go.current!.focus();
    history.pushState({ ...history.state, stepUp: true }, "");
    const back = () => !history.state?.stepUp && dialog.current?.open && finish(false);
    addEventListener("popstate", back);
    return () => {
      removeEventListener("popstate", back);
      if (history.state?.stepUp) history.back();
    };
  }, []);

  const finish = (answer: boolean) => {
    yes.current = answer;
    dialog.current!.close();
  };

  const unlockAgain = async () => {
    setPosting(true);
    try {
      const ended = await unlock(held.current, wireToken());
      if ("token" in ended) {
        holdToken(ended.token);
        return finish(true);
      }
      // A forgotten phone, or a lapsed token: no Face ID buys this act.
      if (ended.refused === "unknown" || ended.refused === "token") return finish(false);
      setRefused(ended.refused);
      void renew();
    } finally {
      setPosting(false);
    }
  };

  return (
    <dialog
      ref={dialog}
      className="step-up"
      aria-labelledby={title}
      onClose={() => done(yes.current)}
      // The link sheet open under it is a Base UI modal that closes on a bubbling Escape: this one cancels alone.
      onKeyDown={(event) => event.key === "Escape" && event.stopPropagation()}
      data-eid="phone.step-up"
    >
      <Card className="ph-card">
        <div className="ph-form">
          <h1 id={title}>Confirm it's you</h1>
          <p className="ph-line">Taji asks again for an order (when approvals are on), an approval, a link or the vault, five minutes after the last.</p>
          {line !== null && (
            <p className="ph-err" role="alert">
              {line}
            </p>
          )}
          <div className="su-acts">
            <Button type="button" onClick={() => finish(false)} data-eid="phone.step-up.cancel">
              Cancel
            </Button>
            <Button ref={go} variant="prominent" type="button" disabled={posting} onClick={() => void unlockAgain()} data-eid="phone.step-up.go">
              Continue
            </Button>
          </div>
        </div>
      </Card>
    </dialog>
  );
}
