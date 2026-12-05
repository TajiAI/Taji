// A refusal is the kernel's or the venue's own words: the page never writes a
// message of its own for one.

/** The kernel's own words for a refusal: its `error` code, then its `reason`. */
export function words(body: unknown): string {
  const { error, reason, violations } = (body ?? {}) as { error?: unknown; reason?: unknown; violations?: { message?: unknown }[] };
  // A chart command's rejection carries its words in each violation.
  if (Array.isArray(violations) && violations.every((one) => typeof one?.message === "string"))
    return violations.map((one) => one.message).join("; ");
  if (typeof error === "string") return typeof reason === "string" && reason.trim() !== "" ? `${error}: ${reason}` : error;
  return error === undefined ? JSON.stringify(body) : JSON.stringify(error);
}

/** `409 · no bars: …` — the status and the words, side by side. */
export function refusalLine(status: number, body: unknown): string {
  return `${status} · ${words(body)}`;
}

/**
 * A refusal as the ticket says it, one sentence: its `reason`, else its code
 * spaced; the gate's `REFUSED · <reason>` chip its reason. No status, no code.
 */
export function said(body: unknown): string {
  const text =
    typeof body === "string"
      ? body.replace(/^[A-Z]+ · /, "").replace(/^[a-z]+(_[a-z]+)+(?=:|$)/, (word) => word.replace(/_/g, " "))
      : typeof (body as { reason?: unknown } | null)?.reason === "string"
        ? (body as { reason: string }).reason
        : words(body).replace(/_/g, " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}
