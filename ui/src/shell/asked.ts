// The asks that open the page or reach it later: `taji ui --form` and the agent's opens, as the query the page opened
// on and each later `#form=…`, read before `open()` drops them from the address.
import type { Form } from "@taji/kit/link/forms";

let form: Form | null = null;
let target: string | null = null;
let reads: string | null = null;
let opening = new URLSearchParams();

/** The opening ask: the query, then a hash the page opened on; each later hash is heard in place. */
export function readOpening(): void {
  opening = new URLSearchParams(location.search);
  asked(opening);
  if (location.hash.length > 1) asked(new URLSearchParams(location.hash.slice(1)));
  addEventListener("hashchange", heard);
}

/** The form an ask names: the opening query, or a later `#form=…` from the window. */
function asked(query: URLSearchParams) {
  const words = query.get("form");
  target = query.get("target");
  reads = query.get("reads");
  // Any word goes to the sheet, which answers "No such form" for one it does not serve.
  form = words || null;
}

const askedListeners = new Set<() => void>();

/**
 * A second `taji ui --form` while this page is open: the window navigates to
 * `/app/#form=…`, a same-document navigation, so the page keeps its state and
 * its token.
 */
function heard() {
  const query = new URLSearchParams(location.hash.slice(1));
  history.replaceState(null, "", "/app/");
  closing = query.get("close") === "once";
  asked(query);
  for (const hear of askedListeners) hear();
}

/** Runs on every later ask; the opening one is read through `opened*()`. */
export function onAsked(hear: () => void): () => void {
  askedListeners.add(hear);
  return () => askedListeners.delete(hear);
}

let closing = false;
/** Whether the latest ask is the window's first close, `#close=once` (window/src/main.ts). */
export function askedClose(): boolean {
  return closing;
}

/** The link form the latest ask named (`&form=` or `#form=`). */
export function openedForm(): Form | null {
  return form;
}

/** The query the page opened on, for a body loaded on first use, after `open()` has dropped it. */
export function openedQuery(): URLSearchParams {
  return opening;
}

/** `&target=`, as given: what a targeted form acts on. */
export function openedTarget(): string | null {
  return target;
}

let apps = false;
/** Connections' agent apps asked from inside the page (the desk's first prompts): Connections opens scrolled to them. */
export const askAgentApps = (): void => void (apps = true);
/** Whether Connections' agent apps were asked since this was last read. */
export function agentAppsAsked(): boolean {
  const was = apps;
  apps = false;
  return was;
}

/** `#reads=<desk_id>`: the desk whose Plan the latest ask opens. */
export function openedReads(): string | null {
  return reads;
}
