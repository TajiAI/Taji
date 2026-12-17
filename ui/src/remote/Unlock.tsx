// The phone's open, the host's bare address included: one act, whose system sheet asks Face ID, Touch ID or the passcode (the page does not guess which);
// a phone not yet paired follows Pair a new phone to the typed code's page.
import { useState } from "react";
import { Button } from "@taji/kit/liquikit/button";
import Card from "@taji/kit/ui/Card";
import { Host, LINES } from "./Pair";
import { beginUnlock, unlock, useHeld } from "./passkey";
import "./phone.css";

/** `first`: how Pair ended when it sends the phone here (`paired`). */
export default function Unlock({ entered, first = null }: { entered: (token: string) => void; first?: string | null }) {
  const [refused, setRefused] = useState(first);
  const [posting, setPosting] = useState(false);
  const line = refused === null ? null : (LINES[refused] ?? null);

  // The options are fetched before the tap (`passkey.ts`); a refused begin is held silently and the tap reports it.
  const { held, renew } = useHeld(beginUnlock);

  const go = async () => {
    setPosting(true);
    try {
      const ended = await unlock(held.current);
      if ("token" in ended) return entered(ended.token);
      setRefused(ended.refused);
      void renew();
    } finally {
      setPosting(false);
    }
  };

  return (
    <main className="phone">
      <Host />
      <Card className="ph-card" data-eid="phone.unlock">
        <div className="ph-form">
          <h1>Taji</h1>
          {line !== null && (
            <p className="ph-err" role="alert">
              {line}
            </p>
          )}
          <Button variant="prominent" block type="button" className="ph-go" disabled={posting} onClick={() => void go()} data-eid="phone.unlock.go">
            {refused !== null && line === null ? "Try again" : "Unlock"}
          </Button>
          {first !== "paired" && (
            <a className="ph-alt" href="/app/pair" data-eid="phone.unlock.pair">
              Pair a new phone
            </a>
          )}
        </div>
      </Card>
    </main>
  );
}
