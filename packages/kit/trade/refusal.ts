// A refusal is the kernel's or the venue's own words: the page never writes a
// message of its own for one.

/** `body` as one sentence: its `reason`, else its code spaced; the gate's `REFUSED · <reason>` chip its reason. No status, no code. */
export function said(body: unknown): string {
  const { error, reason } = (body ?? {}) as { error?: unknown; reason?: unknown };
  const text =
    typeof body === "string"
      ? body.replace(/^[A-Z]+ · /, "").replace(/^[a-z]+(_[a-z]+)+(?=:|$)/, (word) => word.replace(/_/g, " "))
      : typeof reason === "string" && reason.trim()
        ? reason
        : typeof error === "string"
          ? error.replace(/_/g, " ")
          : "";
  return text ? text.charAt(0).toUpperCase() + text.slice(1) : "Taji gave no reason";
}

/** `said` of an answer's body; the status is a developer's and is not drawn. */
export const refusalLine = (_status: number, body: unknown): string => said(body);
