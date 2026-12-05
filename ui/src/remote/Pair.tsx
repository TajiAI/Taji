// The phone's pair page, public on the internet (`unbooted.ts` opens it); it never names the device it pairs with.
import { Lock } from "lucide-react";
import { useState, type SubmitEvent } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { Field, Input } from "@taji/kit/liquikit/field";
import Card from "@taji/kit/ui/Card";
import { beginPair, pair, useHeld } from "./passkey";
import Unlock from "./Unlock";
import "./phone.css";

/** What the page names this phone, which the user may change. */
function phoneName(agent: string): string {
  if (agent.includes("iPhone")) return "iPhone";
  if (agent.includes("iPad")) return "iPad";
  if (agent.includes("Android")) return "Android phone";
  return "Phone";
}

/** A ceremony's line by how it ended (`passkey.ts`); an ending with none leaves "Try again" on the button. */
export const LINES: Record<string, string> = {
  code: "That code doesn't match. Check it on your device.",
  lapsed: "That code expired. Show a new code on your device.",
  paired: "This phone is already paired.",
  unknown: "This phone isn't paired. Pair it from your device.",
  offline: "Taji didn't answer. Try again.",
  cancelled: "The passkey didn't finish. Try again.",
};

export function Host() {
  return (
    <p className="ph-host">
      <Lock size={16} strokeWidth={1.75} aria-hidden="true" />
      {location.hostname}
    </p>
  );
}

const CODE = /^[a-km-z]{8}$/;
/** The refusals of a begun ceremony that Pair shows at once, before any tap: the code's. */
const CODE_WORDS = new Set(["code", "lapsed", "no_code"]);

export default function Pair({ code, entered }: { code: string | null; entered: (token: string) => void }) {
  const [typed, setTyped] = useState("");
  const [name, setName] = useState(() => phoneName(navigator.userAgent));
  const [refused, setRefused] = useState<string | null>(null);
  const [posting, setPosting] = useState(false);
  // The browser floor: the passkey's options parse in the browser (iOS 18.4, Chrome 129, Firefox 119).
  const floor = typeof PublicKeyCredential !== "undefined" && "parseCreationOptionsFromJSON" in PublicKeyCredential;

  const current = code ?? typed;
  const asked = name.trim();
  // The options are fetched before the tap (`passkey.ts`), with the code and name as they stand; a refusal other than
  // the code's is held silently and the tap reports it.
  const { held, renew } = useHeld(
    () => (CODE.test(current) && asked && refused !== "paired" && refused !== "no_code" ? beginPair(current, asked) : null),
    (begun) => {
      const word = begun && "refused" in begun.ceremony ? begun.ceremony.refused : "";
      setRefused((was) => (CODE_WORDS.has(word) ? word : was !== null && CODE_WORDS.has(was) ? null : was));
    },
  );
  /** A field that lost focus holding another code or name than the held ceremony's begins it again. */
  const settled = () => {
    if (held.current?.code !== current || held.current.name !== asked) void renew();
  };

  if (refused === "paired") return <Unlock entered={entered} first="paired" />;
  // No code is live: a stale QR, or a paired phone back on the typed code's page.
  if (refused === "no_code") return <Unlock entered={entered} />;
  const line = refused === null ? null : (LINES[refused] ?? null);
  const wrong = refused === "code" || refused === "lapsed";

  const go = async (event: SubmitEvent) => {
    event.preventDefault();
    setPosting(true);
    try {
      const ended = await pair(current, asked, held.current);
      if ("token" in ended) return entered(ended.token);
      setRefused(ended.refused);
      if (ended.refused !== "paired") void renew();
    } finally {
      setPosting(false);
    }
  };

  return (
    <main className="phone">
      <Host />
      <Card className="ph-card" data-eid="phone.pair">
        <form className="ph-form" onSubmit={(event) => void go(event)}>
          <h1>Pair this phone with Taji?</h1>
          {floor ? (
            <>
              <p className="ph-line">Saves a passkey. Your keys stay on your device.</p>
              {code === null && (
                <Field.Root className="ph-field" invalid={wrong}>
                  <Field.Label>Code</Field.Label>
                  <Field.Description className="ph-note">The code is on your device, under Pair your phone.</Field.Description>
                  <Input
                    className="ph-code"
                    name="code"
                    required
                    pattern="[a-km-z]{8}"
                    maxLength={8}
                    autoCapitalize="none"
                    autoComplete="one-time-code"
                    inputMode="text"
                    spellCheck={false}
                    value={typed}
                    onChange={(event) => setTyped(event.target.value.trim().toLowerCase())}
                    onBlur={settled}
                    data-eid="phone.pair.code"
                  />
                  <Field.Error className="ph-err" match={wrong}>
                    {line}
                  </Field.Error>
                </Field.Root>
              )}
              <Field.Root className="ph-field">
                <Field.Label>Name</Field.Label>
                <Input name="name" required autoComplete="off" value={name} onChange={(event) => setName(event.target.value)} onBlur={settled} data-eid="phone.pair.name" />
              </Field.Root>
              {line !== null && !(code === null && wrong) && (
                <p className="ph-err" role="alert">
                  {line}
                </p>
              )}
              <Button variant="prominent" block type="submit" className="ph-go" disabled={posting} data-eid="phone.pair.go">
                {refused !== null && line === null ? "Try again" : "Pair"}
              </Button>
            </>
          ) : (
            <div className="ph-update" data-eid="phone.pair.update">
              <p className="ph-say">Update your phone to pair</p>
              <p className="ph-line">Passkeys need iOS 18.4 or Chrome 129 or later.</p>
            </div>
          )}
        </form>
      </Card>
    </main>
  );
}
