// A guided flow as `GET /read/flows` serves it (`entitlements/flows.rs`), and where the sheet stands on it.

export type FlowStep = {
  id: string;
  /** `do` is the manifest's; the kernel adds `vault` before them, `type`, `pair` and `sign_in` after. */
  kind: "do" | "vault" | "type" | "pair" | "sign_in";
  title: string;
  say: string;
  open: { to: string; label: string } | null;
  /** The refusal words that land on this step. */
  fails: string[];
  done: boolean;
  /** The form's fields this step asks aside (a `do` step's); the act posts them. */
  fields?: { name: string; label: string; help: string | null }[];
  /** The user's own to do, never an agent's (an agent reads it; the sheet draws nothing of it). */
  yours: boolean;
};
/**
 * Where the flow stands: a link in flight names its step alone; a kept failure adds its word, its sentence and the
 * vendor's own words (`detail`). `until_utc` (epoch seconds) is advice: when the step is usually ready, or a failure may be tried again.
 */
export type FlowAt = { step: string; word: string | null; say: string | null; detail: string | null; until_utc: number | null };
/** What a done flow's plan holds per class (`Grants::words`); a class it says nothing of is `null`. */
export type Can = Record<string, "realtime" | "delayed" | "history" | "refused" | null>;
/** What a plan holds per class in the user's words, said in this order: what it serves, then what it delays, then what it lacks. */
export const CAN_LINES: [Can[string], string][] = [
  ["realtime", "Real-time"],
  ["history", "History"],
  ["delayed", "Delayed"],
  ["refused", "Not on your plan"],
];
/** A state in the user's words, the same on every surface. */
export const STATE_LABEL: Record<Hand["state"], string> = {
  working: "Working",
  asking: "Needs approval",
  needs_you: "Waiting on you",
  stopped: "Stopped",
  failed: "Failed",
  done: "Done",
};
/**
 * A panel chat's standing: `flow.hand` and each of `read/agent`'s `hands`.
 * `why` the sentence behind `asking`, `needs_you` or `failed`; `last` the running turn's newest act in words.
 */
export type Hand = {
  session: string;
  agent: string;
  name: string;
  state: "working" | "asking" | "needs_you" | "stopped" | "failed" | "done";
  why: string | null;
  last: { text: string; at_utc: number } | null;
  flow: string | null;
};
/** `carried`: the names of the fields an agent filled through `flow/secret`; their values stay in the kernel's memory. */
export type Flow = {
  title: string;
  /** `null` on the kernel's own flows (`vault`, `agent`, `first`). */
  plugin: string | null;
  form: string;
  prompt: string | null;
  steps: FlowStep[];
  carried: string[];
  done: boolean;
  at: FlowAt | null;
  /** What the user does once it is linked (the manifest's `after`), and the page it opens for it (`flow/open` step `after`). */
  after: string | null;
  after_open: { to: string; label: string } | null;
  /** On a done flow serving bars: what its plan holds per class; else null. */
  can: Can | null;
  hand: Hand | null;
};
/** Every flow by its form's id. */
export type FlowsNode = Record<string, Flow>;

/** The step the sheet stands on: `at`'s (the kernel's, after a mark), else on a `done` flow the first step whose `kind` is not `do` (or its last step), else the first step where it has no `fails` or asks a field aside; else none: the act's post checks a first step that can fail, and the kernel's `at` moves it on. */
export const standing = (flow: Flow): FlowStep | null => {
  if (flow.at !== null) {
    const at = flow.steps.find((step) => step.id === flow.at!.step);
    if (at) return at;
  }
  if (flow.done) return flow.steps.find((step) => step.kind !== "do") ?? flow.steps[flow.steps.length - 1] ?? null;
  const first = flow.steps[0];
  return first && (first.fails.length === 0 || (first.fields?.length ?? 0) > 0) ? first : null;
};

/** The steps as the rail draws them: a linked flow with no `at` is being linked again, so its steps from the standing one on are not done. */
export const walked = (flow: Flow, stand: FlowStep | null): FlowStep[] => {
  if (!flow.done || flow.at !== null || stand === null) return flow.steps;
  const idx = flow.steps.findIndex((step) => step.id === stand.id);
  return idx < 0 ? flow.steps : flow.steps.map((step, i) => ({ ...step, done: i < idx }));
};

/** The flow of `plugin` an agent is linking: the first with a hand. */
export const handedOf = (flows: FlowsNode | undefined, plugin: string): Flow | null =>
  flows === undefined ? null : (Object.values(flows).find((flow) => flow.plugin === plugin && flow.hand !== null) ?? null);

/** Whether a step ends in the user's own hand: the kernel's `yours`, and `type`, whose press is the user's alone. */
export const yoursOf = (step: FlowStep): boolean => step.yours || step.kind === "type";

/** `until_utc` as a clock line says it, read at draw: the weekday and time, the day added past six days. */
export const when = (utc: number): string =>
  new Intl.DateTimeFormat(undefined, {
    weekday: "long",
    hour: "numeric",
    minute: "2-digit",
    ...(utc * 1000 - Date.now() > 6 * 24 * 3600 * 1000 ? { month: "short", day: "numeric" } : {}),
  }).format(utc * 1000);
