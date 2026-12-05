// The phone's two ceremonies, the only place its page fetches before it holds a token (the routes are tokenless, bar the
// step-up's challenge, which carries the held token to name its device). Native WebAuthn, no client library, `rpId`
// only ever the server's; no `mediation`: each is a button press. A ceremony's options are fetched before the tap
// (`begin*`, held by the page: `useHeld`), so the tap's first await is the browser's own call: over a relay the POST
// can outlast WebKit's user activation.
import { useCallback, useEffect, useRef } from "react";
import { holdFrames } from "@taji/plugin/host";
import { installed } from "./unbooted";

/** A device token, or why not: the kernel's refusal word, `cancelled` (the sheet was dismissed or timed out), `paired`
 *  (this phone already holds a passkey here) or `offline` (no answer from the kernel). */
export type Ended = { token: string } | { refused: string };

type Begun<Options> = { id: string; publicKey: Options };
type Signed = { token: string; rp_id: string; user_id: string; accepted: string[]; frames: string };

const SHEET: Record<string, string> = { NotAllowedError: "cancelled", InvalidStateError: "paired" };

/** A post's body, or its refusal: a fetch that throws, or a refusal without the kernel's word, is `offline`. */
async function post(path: string, body: object, token?: string): Promise<{ body: unknown } | { refused: string }> {
  try {
    const headers = { "content-type": "application/json", ...(token === undefined ? {} : { "x-taji-token": token }) };
    const answer = await fetch(path, { method: "POST", headers, body: JSON.stringify(body) });
    const read = (await answer.json().catch(() => null)) as { error?: string } | null;
    return answer.ok ? { body: read } : { refused: read?.error ?? "offline" };
  } catch {
    return { refused: "offline" };
  }
}

async function sheet(asked: () => Promise<Credential | null>): Promise<PublicKeyCredential | { refused: string }> {
  try {
    return (await asked()) as PublicKeyCredential;
  } catch (error) {
    const word = error instanceof DOMException ? SHEET[error.name] : undefined;
    if (!word) throw error;
    return { refused: word };
  }
}

/** A Signal API call where the browser has it (iOS 26, Chrome 132; not Firefox); its failure is the console's alone. */
function signal<K extends "signalUnknownCredential" | "signalAllAcceptedCredentials">(method: K, options: Parameters<(typeof PublicKeyCredential)[K]>[0]): void {
  if (!(method in PublicKeyCredential)) return;
  (PublicKeyCredential[method] as (options: object) => Promise<void>).call(PublicKeyCredential, options).catch((error: unknown) => console.warn(`${method}:`, error));
}

/** The kernel's accepted list feeds the managers, so a forgotten phone's passkey leaves them; the frame key is held for `pluginUrl`. */
function signed(answer: Signed): Ended {
  holdFrames(answer.frames);
  signal("signalAllAcceptedCredentials", { rpId: answer.rp_id, userId: answer.user_id, allAcceptedCredentialIds: answer.accepted });
  return { token: answer.token };
}

type Ceremony<Options> = Begun<Options> | { refused: string };
/** A begun ceremony: the kernel's options (or its refusal) and when they were asked. Single use: `spent` once finished. */
export type Held<Options> = { at: number; spent: boolean; ceremony: Ceremony<Options> };
export type PairHeld = Held<PublicKeyCredentialCreationOptionsJSON> & { code: string; name: string };

/** The kernel's ceremony lives 300 s; a held one is asked again past this. */
export const STALE_MS = 240_000;

async function begin<Options>(path: string, body: object, token?: string): Promise<Held<Options>> {
  const answer = await post(path, body, token);
  return { at: Date.now(), spent: false, ceremony: "refused" in answer ? answer : (answer.body as Begun<Options>) };
}

export async function beginPair(code: string, name: string): Promise<PairHeld> {
  return { ...(await begin<PublicKeyCredentialCreationOptionsJSON>("/verb/remote/pair/options", { code, name })), code, name };
}

export const beginUnlock = () => begin<PublicKeyCredentialRequestOptionsJSON>("/verb/remote/challenge", {});

/** The step-up: with a device token the kernel asks that device's passkey alone, so no other paired passkey answers. */
export const beginStepUp = (token: string) => begin<PublicKeyCredentialRequestOptionsJSON>("/verb/remote/challenge", {}, token);

const usable = <Options>(held: Held<Options> | null): held is Held<Options> => held !== null && !held.spent && !("refused" in held.ceremony) && Date.now() - held.at < STALE_MS;

/**
 * The page's held ceremony, begun on mount and again when the page turns visible past `STALE_MS` or holds none; `renew`
 * begins it again (after an attempt, a changed field). `begin` may answer null (nothing to begin); the newest begin wins;
 * `begun` hears each answer.
 */
export function useHeld<H extends { at: number }>(begin: () => Promise<H> | null, begun?: (held: H | null) => void) {
  const held = useRef<H | null>(null);
  const latest = useRef({ begin, begun });
  latest.current = { begin, begun };
  const run = useRef(0);
  const renew = useCallback(async () => {
    const mine = ++run.current;
    const next = (await latest.current.begin()) ?? null;
    if (mine !== run.current) return;
    held.current = next;
    latest.current.begun?.(next);
  }, []);
  useEffect(() => {
    void renew();
    const seen = () => {
      if (document.visibilityState === "visible" && !(held.current && Date.now() - held.current.at < STALE_MS)) void renew();
    };
    document.addEventListener("visibilitychange", seen);
    return () => {
      document.removeEventListener("visibilitychange", seen);
      run.current++;
    };
  }, [renew]);
  return { held, renew };
}

/** Pair with the code the device shows: a new platform passkey, then its token. `held` is used when it was begun with this code and name. */
export async function pair(code: string, name: string, held: PairHeld | null = null): Promise<Ended> {
  // With a usable `held` nothing is awaited before `create`: the tap's activation is still live.
  const begun = usable(held) && held.code === code && held.name === name ? held : await beginPair(code, name);
  if ("refused" in begun.ceremony) return begun.ceremony;
  begun.spent = true;
  const { id, publicKey } = begun.ceremony;
  const made = await sheet(() => navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(publicKey) }));
  if ("refused" in made) return made;
  const credential = made.toJSON();
  const answer = await post("/verb/remote/pair", { code, id, credential });
  if ("body" in answer) return signed(answer.body as Signed);
  // The kernel refused the passkey the phone just saved: the manager drops it.
  if (answer.refused !== "offline") signal("signalUnknownCredential", { rpId: publicKey.rp.id!, credentialId: credential.id });
  return answer;
}

/** Sign in with this phone's passkey, discoverable, for a token; with `stepUp` (the held device token), that device's passkey alone. */
export async function unlock(held: Held<PublicKeyCredentialRequestOptionsJSON> | null = null, stepUp?: string): Promise<Ended> {
  const begun = usable(held) ? held : await (stepUp === undefined ? beginUnlock() : beginStepUp(stepUp));
  if ("refused" in begun.ceremony) return begun.ceremony;
  begun.spent = true;
  const { id, publicKey } = begun.ceremony;
  const got = await sheet(() => navigator.credentials.get({ publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(publicKey) }));
  if ("refused" in got) return got;
  const credential = got.toJSON();
  const answer = await post("/app/token", { id, credential, app: installed() });
  if ("body" in answer) return signed(answer.body as Signed);
  if (answer.refused === "unknown") signal("signalUnknownCredential", { rpId: publicKey.rpId!, credentialId: credential.id });
  return answer;
}
