// What the link sheet shows and what it posts, as pure functions of the `link` node and the served forms
// (`GET /read/link/forms`, `entitlements/forms.rs`): the sheet itself holds only the typed values and the phase of a post.
import type { LinkNode } from "@taji/plugin";
import { provider, type Form } from "@taji/kit/link/forms";
import type { components } from "@taji/wire";
import { devicePlace } from "./device";

type Schemas = components["schemas"];
/** What a form posts: its fixed arguments, the typed fields joined (named as the plugin declares them). */
type Post = Omit<Schemas["LinkPost"], "body"> & { body: Record<string, unknown> };
/** One served link form: its plugin's declaration (`taji_plugin::LinkDecl`) and what the kernel seats it on. */
export type LinkForm = Schemas["LinkForm"];
export type FormsNode = Schemas["Forms"];

/** The fields the form's `type` step asks: those no other step asks aside. */
export const typedOf = (form: LinkForm) => form.fields.filter((one) => !one.on);

/** Rows whose name carries a muted "(Free)": a plugin row declaring `free`, a key that costs nothing. */
export const isFree = (row: string): boolean => provider(row)?.free === true;

/** What only the device Taji runs on can do for `form`: a sign-in that returns to its browser, or pairing a phone. */
export const deviceOnly = (form: LinkForm): "sign_in" | "pair" | null =>
  form.post?.route === "remote/link" ? "pair" : form.opens.length > 0 || form.handoff ? "sign_in" : null;

/** A board row's door: its plugin's first served form, or null for a row this window cannot link. */
export const formOf = (row: string, forms: LinkForm[]): Form | null => forms.find((one) => one.plugin === row)?.form ?? null;

export type Vault = "unsealed" | "locked" | "unlocked";
export type Step = "mint" | "unlock" | "rekey" | "provider";

/**
 * The steps left for `form` on a vault in `vault`. A provider on a closed vault
 * opens it first — the key is never posted to a vault that cannot take it.
 */
export function steps(form: Form, vault: Vault): Step[] {
  const opening: Step[] = vault === "unsealed" ? ["mint"] : vault === "locked" ? ["unlock"] : [];
  if (form === "vault") return opening.length > 0 ? opening : ["rekey"];
  return [...opening, "provider"];
}

/** When the vault locks: `vault.rs`'s TTL. */
const LOCKS = "after a restart and, unless you turn it off, 12 hours after you unlock";

/** The open vault's lede while its 12-hour lock is off. */
export const LOCK_OFF = "The vault locks after a restart.";

/** The vault's own steps: title, lede, the footer's truth, the act (`by` with ` with <device>` where one asks), and what
 *  done says; `saved` the backup password the seal minted, shown once, `by` the device it sealed with. */
export const vaultCopy = (link: LinkNode | undefined) => {
  const place = devicePlace(link);
  return {
    mint: {
      title: "Seal your vault",
      lede: `Every key you link is encrypted on ${place}. Only you can open it.`,
      facts: [`Never leaves ${place}`, "Never sent to your agent"],
      foot: null,
      act: "Seal vault",
      by: "Seal",
      busy: "Sealing…",
      done: null,
    },
    unlock: {
      title: "Unlock the vault",
      lede: `The vault locks ${LOCKS}. Your backup password always opens it.`,
      foot: "A lost backup password means a new vault and re-linked keys.",
      act: "Unlock",
      by: "Unlock",
      busy: "Unlocking…",
      done: "The vault is unlocked.",
    },
    rekey: {
      title: "The vault",
      lede: `The vault locks ${LOCKS}.`,
      foot: "Taji cannot recover the backup password.",
      act: "New backup password",
      by: "New backup password",
      busy: "Changing…",
      done: "The backup password is changed.",
    },
    saved: (by: string | null) => ({
      title: "Save your backup password",
      lede: `Shown once. It opens your vault ${by === null ? "every time" : `without ${by}`}.`,
      fact: "Taji cannot recover it",
    }),
  };
};

/** The vault the kernel reports, with anything else read as the closed case it most resembles. */
export const vaultOf = (link: LinkNode | undefined): Vault => {
  const state = link?.vault?.state;
  return state === "unlocked" || state === "locked" ? state : "unsealed";
};

/** What `form` posts off the typed fields: a field with a default posts it when left empty; a typed field never
 *  overrides a fixed argument. `again` is the re-link off what the vault holds, nothing typed. */
export function linkPost(form: LinkForm, typed: Record<string, string>, again = false): Post {
  if (again) return form.again!;
  const fields = typedOf(form).map(({ name, default: fallback }) => [name, fallback === null ? (typed[name] ?? "") : typed[name]?.trim() || fallback]);
  // An aside field is optional: a blank one is not posted.
  const aside = form.fields.filter((one) => one.on && typed[one.name]?.trim()).map((one) => [one.name, typed[one.name]!.trim()]);
  return { route: form.post!.route, body: { ...Object.fromEntries(fields), ...Object.fromEntries(aside), ...form.post!.body } };
}

/**
 * The verdict `link.last` holds for the link posted at `since` (epoch ms) that seals `record`, once it is no longer in
 * flight; null before, and for a form with no record (a data key, whose answer is its verdict). A handoff's post only
 * starts `link.ts`, which posts what it captures, so `link.last` is its only verdict; for the others, the verdict of a
 * post whose fetch dropped while the kernel still linked. The kernel stamps to the second, so the post's own second counts.
 */
export function settled(
  record: string | null,
  link: LinkNode | undefined,
  since: number,
): { ok: boolean; err: string | null } | null {
  const last = link?.last;
  if (record === null || link?.linking?.record === record || last?.record !== record || last.at_utc === null || last.ok === null) return null;
  const at = Date.parse(last.at_utc);
  if (!Number.isFinite(at) || at < Math.floor(since / 1000) * 1000) return null;
  return { ok: last.ok, err: last.err };
}

/** The kernel's refusal as the sheet prints it: the word, sentence-cased. */
export function refusal(status: number, body: unknown): string {
  const { error: word, record, reason } = (body as { error?: unknown; record?: unknown; reason?: unknown } | null) ?? {};
  if (status === 409 && word === "linking") return `Another link is in flight: ${String(record)}`;
  if (typeof reason === "string" && reason !== "") return reason[0]!.toUpperCase() + reason.slice(1);
  if (typeof word === "string" && word !== "") return word[0]!.toUpperCase() + word.slice(1);
  return `HTTP ${status}`;
}

/** A live link's refusal by `device`, which the kernel asks before it dials or seals anything; null for a word that is not the device's. */
export function deviceRefused(body: unknown, device: string): string | null {
  const word = (body as { error?: unknown } | null)?.error;
  if (word === "cancelled") return `${device} was cancelled. Nothing was linked.`;
  if (word === "device_unavailable") return `${device} isn't available now. Try again.`;
  if (word === "device_invalid") return `${device} changed on this device. Turn it on again in the vault, then try again.`;
  return null;
}

/** A link verb's refusal: a tagged 409 `{error, reason, record}` is the flow's `at` to say, on its step (null here);
 *  any other (a link in flight, a malformed ask, a channel's 502) as `refusal` prints it. */
export function linkFailed(status: number, body: unknown): string | null {
  const word = (body as { error?: unknown } | null)?.error;
  return status === 409 && typeof word === "string" && word !== "linking" ? null : refusal(status, body);
}
