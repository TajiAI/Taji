/** The part of a `GET /read/link/forms` row that names a page: the hosts its sign-in opens and its `[label, https URL]` sources. */
export type FormLinks = { opens?: string[]; sources?: [string, string][] };

/** The rows of a `GET /read/link/forms` answer; anything else names no link. */
export function formRows(body: unknown): FormLinks[] {
  const forms = (body as { forms?: unknown } | null)?.forms;
  return Array.isArray(forms) ? forms : [];
}

/** What the window does with a link: hands it to the default browser if it is a host a served form's sign-in opens or a
 * source URL a served form cites; asks the user for any other https URL; refuses anything else, and a URL carrying a
 * username or password. */
export function verdict(to: string, rows: FormLinks[]): "open" | "ask" | { refused: string } {
  let url: URL;
  try {
    url = new URL(to);
  } catch {
    return { refused: "This is not a web address." };
  }
  if (url.protocol !== "https:") return { refused: `Taji opens only https links, not ${url.protocol}` };
  if (url.username || url.password) return { refused: "The link carries a user name or password." };
  const known = rows.some((row) => (row.opens ?? []).some((host) => to.startsWith(`https://${host}/`)) || (row.sources ?? []).some(([, src]) => to === src));
  return known ? "open" : "ask";
}

const PLAIN = new Set(["clipboard-sanitized-write", "fullscreen"]);

/** Whether the app's page is granted a permission: the plain ones, and `media` only for audio (the microphone) alone, never a camera. */
export function granted(permission: string, own: boolean, media: readonly string[] = []): boolean {
  if (!own) return false;
  return permission === "media" ? media.length > 0 && media.every((t) => t === "audio") : PLAIN.has(permission);
}
