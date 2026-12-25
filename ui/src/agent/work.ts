// A Taji tool call in the words of the work it does, read off its route: "Building Gap scanner", "Reading bars".
/** `now` while it runs, `done` once it has: an act a venue hears is only asked for, since the kernel alone says what became of it. */
export type Work = { now: string; done: string };

/** The bridge's nine tools before their route is known (`agent/src/mcp/catalog.ts` `TOOL_OF`). */
const TOOLS: Record<string, Work> = {
  read: { now: "Reading from Taji", done: "Read from Taji" },
  describe: { now: "Looking up what Taji can do", done: "Looked up what Taji can do" },
  wait: { now: "Waiting for a change in Taji", done: "Waited for a change in Taji" },
  link_choose: { now: "Reading your accounts", done: "Read your accounts" },
  ui_open: { now: "Opening Taji's window", done: "Opened Taji's window" },
  ...Object.fromEntries(["call", "commit", "stage", "order"].map((name) => [name, { now: "Working in Taji", done: "Worked in Taji" }])),
};

/** What a read's last word reads as, where the word alone would not say. */
const READS: Record<string, string> = {
  book: "your positions",
  chains: "option chains",
  depth: "order book depth",
  details: "instrument details",
  economic: "economic events",
  executive_comp: "executive pay",
  imbalance: "auction imbalances",
  index_daily: "index history",
  instrument: "order rules",
  ipos: "IPOs",
  link: "your accounts",
  meta: "the desk",
  objects: "drawings",
  openapi: "Taji's routes",
  routes: "Taji's routes",
  screener: "screener results",
  search: "symbols",
  status: "trading status",
  ticket: "the order ticket",
  view: "the chart",
};

/** A posted route's last word, or the word before its `_`, as it runs and once done. */
const VERBS: Record<string, [string, string]> = {
  add: ["Adding", "Added"],
  arm: ["Arming", "Armed"],
  cancel: ["Cancelling", "Cancelled"],
  check: ["Checking", "Checked"],
  clear: ["Clearing", "Cleared"],
  clone: ["Copying", "Copied"],
  close: ["Closing", "Closed"],
  compare: ["Comparing", "Compared"],
  copy: ["Copying", "Copied"],
  create: ["Creating", "Created"],
  delete: ["Deleting", "Deleted"],
  disable: ["Turning off", "Turned off"],
  dismiss: ["Dismissing", "Dismissed"],
  edit: ["Editing", "Edited"],
  enable: ["Turning on", "Turned on"],
  focus: ["Focusing", "Focused"],
  install: ["Installing", "Installed"],
  keep: ["Keeping", "Kept"],
  link: ["Linking", "Linked"],
  move: ["Moving", "Moved"],
  new: ["Creating", "Created"],
  open: ["Opening", "Opened"],
  order: ["Reordering", "Reordered"],
  pause: ["Pausing", "Paused"],
  pick: ["Opening", "Opened"],
  popup: ["Opening", "Opened"],
  provisional: ["Building", "Built"],
  redo: ["Redoing", "Redid"],
  remove: ["Removing", "Removed"],
  rename: ["Renaming", "Renamed"],
  resize: ["Resizing", "Resized"],
  run: ["Running", "Ran"],
  seat: ["Updating", "Updated"],
  set: ["Changing", "Changed"],
  switch: ["Opening", "Opened"],
  undo: ["Undoing", "Undid"],
  uninstall: ["Removing", "Removed"],
  unlink: ["Unlinking", "Unlinked"],
  update: ["Updating", "Updated"],
  write: ["Writing", "Wrote"],
};

/** Posts whose words are not their verb over what holds them, by the route's end. */
const POSTS: [RegExp, Work][] = [
  [/\/chart\/(\d+\/)?undo$/, { now: "Undoing a chart change", done: "Undid a chart change" }],
  [/\/chart\/(\d+\/)?redo$/, { now: "Redoing a chart change", done: "Redid a chart change" }],
  [/\/watchlist\/add$/, { now: "Adding to the watchlist", done: "Added to the watchlist" }],
  [/\/watchlist\/remove$/, { now: "Removing from the watchlist", done: "Removed from the watchlist" }],
  [/\/layout\/keep$/, { now: "Keeping the answer", done: "Kept the answer" }],
  [/\/desk\/[^/]+\/write$/, { now: "Writing a desk file", done: "Wrote a desk file" }],
  [/\/ui\/takeaway$/, { now: "Writing the takeaway", done: "Wrote the takeaway" }],
  [/\/ui\/sources$/, { now: "Showing its sources", done: "Showed its sources" }],
  [/\/ui\/point$/, { now: "Pointing at the chart", done: "Pointed at the chart" }],
  [/\/ui\/(open|sheet)$/, { now: "Opening a page in Taji", done: "Opened a page in Taji" }],
  [/\/settings\/set$/, { now: "Changing a setting", done: "Changed a setting" }],
];

/** Posts a member of their body turns around, by the route's end, that member and its value. */
const TURNED: [RegExp, string, unknown, Work][] = [
  [/\/positions\/[^/]+\/exercise$/, "action", "do_not_exercise", { now: "Asking not to exercise an option", done: "Asked not to exercise an option" }],
  [/\/data\/cache\/set$/, "dry_run", true, { now: "Checking what keeping more data takes", done: "Checked what keeping more data takes" }],
  [/\/desks\/new$/, "dry", true, { now: "Checking a new desk", done: "Checked a new desk" }],
];

/** An account's acts, asked for in these words. */
const ASKS: Record<string, string> = {
  adopt: "adopt a position",
  arm: "arm a plan",
  cancel: "cancel an order",
  cancel_all: "cancel every order",
  close: "close a position",
  disarm: "disarm a plan",
  exercise: "exercise an option",
  market: "place a market order",
  open: "open a plan",
  place: "place an order",
  reprice: "reprice an order",
  reverse: "reverse a position",
};
/** An account's acts no venue hears. */
const DRAFTS: Record<string, Work> = {
  clear: { now: "Clearing the order draft", done: "Cleared the order draft" },
  discard: { now: "Discarding a plan", done: "Discarded a plan" },
  draft: { now: "Drafting a plan", done: "Drafted a plan" },
  edit: { now: "Editing the order draft", done: "Edited the order draft" },
  preview: { now: "Previewing an order", done: "Previewed an order" },
  route: { now: "Choosing an account for an order", done: "Chose an account for an order" },
  stage: { now: "Drafting an order", done: "Drafted an order" },
};

const spaced = (word: string) => word.replace(/[-_.]+/g, " ").trim();
/** A route segment that names one thing and says nothing: a number, a uuid, a `kind:key`. */
const opaque = (segment: string) => /^\d+$|^[0-9a-f]{8}-|:/i.test(segment);
const word = (segments: string[]) => segments.findLast((segment) => !opaque(segment));
const singular = (noun: string) => (noun === "series" ? noun : noun.replace(/ies$/, "y").replace(/([cs]h)es$/, "$1").replace(/([^s])s$/, "$1"));
const a = (noun: string) => `${/^[aeiou]/i.test(noun) ? "an" : "a"} ${noun}`;
const titled = (id: string) => spaced(id).replace(/^./, (first) => first.toUpperCase());
/** What an agent names as it writes it, by its id in the route or its body's own word. */
const NAMED = /^(plugins|playbooks|indicators)$/;

/** What holds a verb: the thing its id names (`plugins/gap-scanner` "Gap scanner"), one of its collection (`watches` "a watch"), else the one there is (`watchlist` "the watchlist"). */
function held(verb: string, segments: string[], body: Record<string, unknown>): string {
  const [collection = "", id = ""] = segments.slice(-2);
  const noun = word(segments)!;
  const said = [body.title, body.name, body.id].find((one): one is string => typeof one === "string" && one.trim() !== "");
  if (NAMED.test(collection) && id && !opaque(id)) return typeof body.title === "string" && said ? said : titled(id);
  if (NAMED.test(noun) && said) return titled(said);
  if (verb === "order" || verb === "compare") return spaced(noun);
  return singular(noun) === noun && noun !== "series" ? `the ${spaced(noun)}` : a(singular(spaced(noun)));
}

/** `route` as `read`, `call`, `commit`, `stage` and `order` take it, with a posted `body`; null for one these words do not cover. */
function routed(route: string, body: Record<string, unknown>): Work | null {
  const [door, ...segments] = route.replace(/^\//, "").split("?")[0]!.split("/");
  const last = segments.at(-1);
  if (last === undefined) return null;
  if (door === "get" || door === "read") {
    // A plugin's product is `<plugin>.<name>`.
    const read = word(segments)?.replace(/^.*\./, "") ?? "Taji";
    const what = READS[read] ?? spaced(read);
    return { now: `Reading ${what}`, done: `Read ${what}` };
  }
  if (door !== "verb") return null;
  const path = `/${segments.join("/")}`;
  const turned = TURNED.find(([end, member, value]) => end.test(path) && body[member] === value);
  if (turned) return turned[3];
  const said = POSTS.find(([end]) => end.test(path));
  if (said) return said[1];
  if (segments[0] === "strategies") return { now: `Asking to ${last} a strategy`, done: `Asked to ${last} a strategy` };
  if (segments[0] === "trading") {
    const asks = segments.includes("draft") && last !== "place" ? undefined : ASKS[last];
    return asks ? { now: `Asking to ${asks}`, done: `Asked to ${asks}` } : (DRAFTS[last] ?? null);
  }
  // `set_symbol` sets the symbol, `add_pane` adds a pane; `watches/add` adds one of what holds it.
  const [verb, ...rest] = last.split("_") as [string, ...string[]];
  const object = rest.join(" ");
  const holder = segments.slice(0, -1);
  // A plugin written whole is built.
  const words = verb === "write" && holder.at(-2) === "plugins" ? VERBS.provisional : VERBS[verb];
  if (!words || !(object || word(holder))) return null;
  const pane = typeof body.kind === "string" ? `the ${spaced(body.kind.replace(/^.*\./, ""))} pane` : "a pane";
  const what = verb === "popup" || last === "add_pane" ? pane : object ? (verb === "add" ? a(object) : `the ${object}`) : held(verb, holder, body);
  return { now: `${words[0]} ${what}`, done: `${words[1]} ${what}` };
}

/** The work of a call of tool `name` with `input`, its own arguments; null for a tool that is not Taji's. */
export function workOf(name: string, input: Record<string, unknown> | null): Work | null {
  const body = input?.body;
  const work = typeof input?.route === "string" ? routed(input.route, body && typeof body === "object" && !Array.isArray(body) ? (body as Record<string, unknown>) : {}) : null;
  return work ?? (Object.hasOwn(TOOLS, name) ? TOOLS[name]! : null);
}
