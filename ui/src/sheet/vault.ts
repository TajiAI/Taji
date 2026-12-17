// The vault's acts that make, type, prove or change a password, or spend or write the device's slot, the sheet's alone
// (`wire/routes.rs` `SHEET`): the page's token is refused them, and nothing the page imports reaches this file
// (`ui/src/boundaries.test.ts`). Bodiless where the kernel asks the device itself (Touch ID, Windows Hello); no secret
// crosses but the backup password this view showed or was typed.
import { verb } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { refusal } from "../link/forms";
import type { Proven } from "../link/Vault";

/** 32 symbols with no 0/O/1/l/I, so a written-down password reads back unambiguously. */
const ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/** A vault password of 100 bits: 20 symbols, each a byte's low five bits (32 divides 256, so no bias), in four groups of five. */
export function generatePassword(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(20));
  const symbols = Array.from(bytes, (byte) => ALPHABET[byte & 31]).join("");
  return symbols.match(/.{5}/g)!.join("-");
}

/** `said` a refusal in the user's words, said beside the password still shown. */
export type Sealed = "ok" | { said: string };

/** One mint for both slots under `password`, the one the view showed and the user saved: `device` names the one asked
 *  first, null for the backup password alone. */
export async function seal(device: string | null, password: string): Promise<Sealed> {
  const minted = await verb("link/vault/mint", device ? { password, device: true } : { password });
  if (minted.status === 200) return "ok";
  if (errorOf(minted.body) === "device_unavailable") return { said: `${device} is unavailable. Use a backup password only, and turn ${device} on later in Connections.` };
  return { said: refusal(minted.status, minted.body) };
}

/** `backup` is the password field with its words: the device cannot open the vault now. */
export type Unlocked = "ok" | "cancelled" | { backup: string } | { said: string };

export async function unlock(device: string): Promise<Unlocked> {
  const answer = await verb("link/vault/unlock_device", {});
  if (answer.status === 200) return "ok";
  const word = errorOf(answer.body);
  if (word === "cancelled") return "cancelled";
  if (word === "device_invalid") return { backup: `${device} changed on this device. Unlock with your backup password, then turn it on again.` };
  if (word === "device_unavailable") return { backup: `${device} is unavailable. Unlock with your backup password.` };
  return { said: refusal(answer.status, answer.body) };
}

/** The backup password typed: null when it opened the vault, else the refusal in the user's words. */
export async function unlockBy(password: string): Promise<string | null> {
  const answer = await verb("link/vault/unlock", { password });
  return answer.status === 200 ? null : refusal(answer.status, answer.body);
}

/** Every key on this device deleted, the vault unsealed: null when done, else the refusal in the user's words. */
export async function forget(): Promise<string | null> {
  const answer = await verb("link/vault/forget", {});
  return answer.status === 200 ? null : refusal(answer.status, answer.body);
}

/** What forgetting deletes and keeps, as Wipe's Alert and Connections' own form say it. */
export const forgotten = () =>
  `This deletes every brokerage and data key on ${onPhone() ? "your" : "this"} device. Your desks and history stay. Next you seal a new vault and link your accounts again.`;

/** The open vault's device slot, written anew under the backup password typed now: the way back from a changed enrolment. */
export async function enroll(current: string): Promise<Proven> {
  return proven(await verb("link/vault/enroll_device", { password: current }));
}

/** Whether `current` opens the vault, before a new backup password is shown: nothing written. */
export async function prove(current: string): Promise<Proven> {
  return proven(await verb("link/vault/prove", { password: current }));
}

/** The vault re-sealed under `password`, the new backup password the view showed and the user saved; `current` the one
 *  it replaces. */
export async function rekey(current: string, password: string): Promise<Proven> {
  return proven(await verb("link/vault/rekey", { current, password }));
}

function proven(answer: { status: number; body: unknown }): Proven {
  if (answer.status === 200) return "ok";
  const word = errorOf(answer.body);
  if (word === "cancelled") return "cancelled";
  const said = refusal(answer.status, answer.body);
  return word === "wrong_password" ? { wrong: said } : { said };
}

const errorOf = (body: unknown) => (body as { error?: unknown } | null)?.error;
