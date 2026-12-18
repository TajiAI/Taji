// The sheet's plugins over the fake kernel (`ui/src/sheet/Install.tsx`): `plugins` and `plugins/index` as the kernel
// answers them, each offer's lines as `install::lines` words them, and a scene per drawn state of the consent page.
import type { Offer, PluginRow } from "../../src/sheet/Install";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { Scene, Tree } from "./scenes";
import { pluginRow } from "./manifests";
import { featureRows, NOTHING_LINKED_READINESS } from "./readiness";

const NO_ORDERS = "Places no order through Taji: orders reach your accounts only by Taji's own order path, which an installed plugin cannot call.";
const skill = (id: string, description: string, body: string) =>
  `Instructs your agent, in the taji skill (SKILL.md):\n---\nname: ${id}\ndescription: ${description}\n---\n\n${body}\n`;

const TIDE_SKILL = skill(
  "tide",
  "Tide tables for a harbour: the next high and low water, and the harbours it watches.",
  [
    "# Tide",
    "",
    "Ask `tide_next` for a harbour's next high and low water before you plan anything at the waterline.",
    "",
    "## When to use it",
    "",
    "- The user names a harbour, a marina or a beach and asks when the water turns.",
    "- The user asks whether a launch, a walk or a crossing fits a window of the day.",
    "- A chart note or a desk note mentions a harbour by name.",
    "",
    "## How to call it",
    "",
    "Call `tide_next` with `{\"harbour\": \"<name>\"}`. It answers `{high, low}`, each `{at_utc, metres}`.",
    "Read the node `tide` first: it lists the harbours tide watches, and a harbour outside it is refused.",
    "",
    "## What to say",
    "",
    "- Give both times in the user's display time zone, high water first.",
    "- Say the height in metres, one decimal.",
    "- Say when the answer was made: tide tables drift with the weather.",
    "",
    "## Never",
    "",
    "- Never say a crossing is safe. Say when the water turns and leave the judgment to the user.",
    "- Never place an order or touch an account: tide has no route to one.",
  ].join("\n"),
);

/** Tide 1.2.0: a process with a host, a read, a verb, a node and a skill; offered, not installed. */
const TIDE: Offer = {
  id: "tide",
  name: "Tide",
  description: "Tide tables for the harbours you watch: the next high and low water, and how far it turns, beside your chart and in your agent's hands.",
  version: "1.2.0",
  publisher: "Harbor Labs",
  panes: [],
  lines: [
    "Tide (tide) 1.2.0, published by Harbor Labs.",
    NO_ORDERS,
    "Runs its own program, tide, confined to its own folder.",
    "Connects to api.tides.example.",
    "Reads bars from Taji, from any source you have linked.",
    "Adds the verb tide/next, your agent's tool tide_next for local and agent; it says: “The next high and low water for a harbour.”.",
    "Adds the node tide; it says: “the harbours tide watches”.",
    TIDE_SKILL,
  ],
  added: [],
  digest: "6c0f2a1d9b7e4c3a8f5d2e1b0a9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c",
  refused: null,
  installed: null,
};

/** Ping 0.3.0: a process with nothing to read to its end, so Install is armed at once. */
const PING: Offer = {
  id: "ping",
  name: "Ping",
  description: "Checks that a host answers, and how fast.",
  version: "0.3.0",
  publisher: "Gate",
  panes: [],
  lines: [
    "Ping (ping) 0.3.0, published by Gate.",
    NO_ORDERS,
    "Runs its own program, ping, confined to its own folder.",
    "Has no network access.",
    "Adds the verb ping/say, your agent's tool ping_say for local and agent; it says: “Answers pong.”.",
  ],
  added: [],
  digest: "1f2e3d4c5b6a79881726354453627180f9e8d7c6b5a4938271605f4e3d2c1b0a",
  refused: null,
  installed: null,
};

const BRIEF_HELD = { version: "1.0.0", publisher: "Acme", enabled: true };
const BRIEF_SKILL = (body: string) => skill("brief", "A morning brief from the user's watchlist.", body);
/** Brief 1.0.0, installed and on: a skill alone, nothing that runs. */
const BRIEF: Offer = {
  id: "brief",
  name: "Brief",
  version: "1.0.0",
  publisher: "Acme",
  panes: [],
  lines: ["Brief (brief) 1.0.0, published by Acme.", NO_ORDERS, "Has no network access.", BRIEF_SKILL("Read the active watchlist and say each symbol's move since the close.")],
  added: [],
  digest: "aa01",
  refused: null,
  installed: BRIEF_HELD,
};
/** Brief 1.1.0, its update: a new skill text. */
const BRIEF_NEXT_SKILL = BRIEF_SKILL(
  "Read the active watchlist and say each symbol's move since the close.\nThen read each symbol's news since the close and say one line for each story that moved it.",
);
const BRIEF_NEXT: Offer = {
  ...BRIEF,
  version: "1.1.0",
  lines: ["Updates Brief from 1.0.0 to 1.1.0.", "Brief (brief) 1.1.0, published by Acme.", NO_ORDERS, "Has no network access.", BRIEF_NEXT_SKILL],
  added: ["Updates Brief from 1.0.0 to 1.1.0.", "Brief (brief) 1.1.0, published by Acme.", BRIEF_NEXT_SKILL],
  digest: "aa02",
};

/** Echo 0.1.0, installed and turned off. */
const ECHO: Offer = {
  id: "echo",
  name: "Echo",
  version: "0.1.0",
  publisher: "Gate",
  panes: [],
  lines: [
    "Echo (echo) 0.1.0, published by Gate.",
    NO_ORDERS,
    "Runs its own program, echo, confined to its own folder.",
    "Has no network access.",
    "Adds the verb echo/say, your agent's tool echo_say for local, agent and page; it says: “Tell the echo plugin, a process, some text: it answers `{said}` and keeps it as its node `echo`.”.",
    "Adds the node echo; it says: “the last text the echo plugin was told”.",
  ],
  added: [],
  digest: "ec01",
  refused: null,
  installed: { version: "0.1.0", publisher: "Gate", enabled: false },
};

/** Outsider 0.1.0: a data source, which this Taji refuses to install. */
const OUTSIDER: Offer = {
  id: "outsider",
  name: "Outsider",
  version: "0.1.0",
  publisher: "Gate",
  panes: [],
  lines: [
    "Outsider (outsider) 0.1.0, published by Gate.",
    NO_ORDERS,
    "Runs its own program, outsider, confined to its own folder.",
    "Has no network access.",
    "Serves index_daily for index (history) as the data source outsider.",
    "Serves quotes for index (live, declared live) as the data source outsider.",
    "Defines the data product outsider.levels (ts_utc int, price decimal, size float); it says: “A toy ladder: three resting sizes around $TOY's last close.”.",
    "Adds the verb outsider/ask for local; it says: “Asks the kernel `get` of `product` with `query` and answers what it was answered: `{ok: {status, content_type, body_b64}}` or `{refusal}`.”.",
  ],
  added: [],
  digest: "0a01",
  refused: { error: "unsupported", reason: "outsider: a data source installs once the hub follows the registry" },
  installed: null,
};

/** Solo 0.1.0: two framed panes, offered to show the consent page's pane lines and the card's pane labels. */
const SOLO: Offer = {
  id: "solo",
  name: "Solo",
  description: null,
  version: "0.1.0",
  publisher: "Gate",
  panes: ["Hello", "Board"],
  lines: [
    "Solo (solo) 0.1.0, published by Gate.",
    NO_ORDERS,
    "Has no network access.",
    "Adds to Taji's window, drawn by its own code in frames with no network and no token.",
    "Adds the pane “Hello” (solo.hello).",
    "Adds the pane “Board” (solo.board).",
    "Its panes place no orders.",
    "Its panes can draw anything inside their own frame, including a form that looks like Taji's: Taji asks for a password or a key only while the title bar of its window reads “Taji is asking”.",
  ],
  added: [],
  digest: "5010",
  refused: null,
  installed: null,
};

/** Order flow and Dark pool, installed and on, and their offers, each layer with its readiness with nothing linked but the
 *  keyless sources: `held` installs them, else Order flow is offered and Dark pool is not listed. */
export function featureSheet(held: boolean): Tree {
  const rows = featureRows(NOTHING_LINKED_READINESS).filter((row) => row.id === "taji-orderflow" || row.id === "taji-darkpool");
  const offerOf = (row: (typeof rows)[number]): Offer => {
    const labels = row.layers.map((layer) => layer.label);
    return {
      id: row.id,
      name: row.name,
      version: row.version,
      publisher: "Taji",
      panes: [],
      lines: [
        `${row.name} (${row.id}) ${row.version}, published by Taji.`,
        NO_ORDERS,
        `Runs its own program, ${row.id}, confined to its own folder.`,
        "Has no network access.",
        `Adds the chart layers ${labels.slice(0, -1).join(", ")} and ${labels.at(-1)}.`,
      ],
      added: [],
      digest: `${row.id}-01`,
      refused: null,
      installed: held ? { version: row.version, publisher: "Taji", enabled: true } : null,
      layers: row.layers,
    };
  };
  return held
    ? { plugins: [...PLUGIN_ROWS, ...rows.map((row) => ({ ...row, source: "installed", publisher: "Taji" }))], "plugins/index": [...OFFERS, ...rows.map(offerOf)] }
    : { plugins: PLUGIN_ROWS, "plugins/index": [...OFFERS, offerOf(rows[0]!)] };
}

/** The index, in the registry's order: an offer's update after it. */
export const OFFERS: Offer[] = [BRIEF, BRIEF_NEXT, ECHO, TIDE, PING, OUTSIDER];

/** An installed row as `GET /read/plugins` lists it: seated, or a record not seated. */
const installedRow = (offer: Offer, enabled: boolean): PluginRow & Tree => ({
  id: offer.id,
  version: offer.version,
  source: "installed",
  publisher: offer.publisher,
  enabled,
  reason: enabled ? null : "disabled",
  consent: null,
  relaunch: null,
  live: false,
  orders: false,
  written: null,
  name: offer.name,
  free: false,
  kind: "data",
  mark: null,
  card: null,
  claims: [],
  verbs: [],
  nodes: [], fields: [],
  skill: enabled ? ["SKILL.md"] : [],
  indicators: [],
  products: [],
  layers: [],
  panes: [],
  sidecars: [], data_budget: "0", spent_usd: "0", desk_records: false, notices: false,
});
/** The build's plugins, then Brief on and Echo off. */
export const PLUGIN_ROWS = [...root.plugins.filter((row) => row.source === "build"), installedRow(BRIEF, true), installedRow(ECHO, false)];

/** The Plugins dialog's rows: the build's, the four shipped beside it, Brief installed with a pane, and Hello from a development directory. */
const UI = (id: string, name: string, panes: { kind: string; label: string }[]) => ({ frame: `/plugin/${id}/frame`, name, panes: panes.map((pane) => ({ ...pane, icon: null })), items: [], reads: [] });
/** A plugin shipped beside the build (`TAJI_BUNDLED`): a `build` row with the manifest's `layers` named, or its pane, and its `[card]`. */
const shipped = (id: string, layers: string[], ui: ReturnType<typeof UI> | null = null) => {
  const manifest = pluginRow(id, { layers });
  const { publisher: _, ...row } = installedRow({ id, name: manifest.name, version: manifest.version, publisher: "" } as Offer, true);
  return { ...row, source: "build", card: manifest.card, mark: manifest.mark, layers: manifest.layers, ...(ui ? { ui } : {}) };
};
export const APPS_ROWS = [
  ...root.plugins.filter((row) => row.source === "build"),
  shipped("taji-gex", ["taji-gex.walls", "taji-gex.profile", "taji-gex.curve"]),
  shipped("taji-orderflow", ["taji-orderflow.liquidity", "taji-orderflow.prints", "taji-orderflow.bbo", "taji-orderflow.footprint", "taji-orderflow.book"]),
  shipped("taji-darkpool", ["taji-darkpool.prints", "taji-darkpool.levels"]),
  shipped("taji-sectors", [], UI("taji-sectors", "Sector heatmap", [{ kind: "taji-sectors.map", label: "Sector heatmap" }])),
  { ...installedRow(BRIEF, true), ui: UI("brief", "Brief", [{ kind: "brief.today", label: "Today's brief" }]) },
  (({ publisher: _, ...rest }) => ({ ...rest, id: "hello", name: "Hello", source: "dev", version: "0.1.0", ui: UI("hello", "Hello", [{ kind: "hello.hello", label: "Hello" }]) }))(installedRow(PING, true)),
];
/** `APPS_ROWS` with Brief opted in to trade live and granted trades, and Echo installed, off, with one pane. */
export const APPS_STATES = [
  ...APPS_ROWS.map((row) => (row.id === "brief" && "ui" in row ? { ...row, live: true, ui: { ...row.ui, trades: true } } : row)),
  { ...installedRow(ECHO, false), ui: UI("echo", "Echo", [{ kind: "echo.said", label: "Echo" }]) },
];
/** Levels, a source the agent wrote, as `GET /read/plugins` lists it: on, its version `seated` reaching `hosts`, `added` by that seat. */
export const writtenRow = (seated: number, hosts: string[], added: string[] = []) => {
  const { publisher: _, ...row } = installedRow({ id: "levels", name: "Levels", version: "0.1.0", publisher: "" } as Offer, true);
  return { ...row, source: "written", layers: [{ id: "levels", label: "Levels" }], written: { head: seated, seated, follow: true, hosts, added } };
};
/** Three offers: Tide and Ping, and Solo with two panes. */
export const APPS_OFFERS: Offer[] = [TIDE, PING, SOLO];

/** One refusal as the kernel answers it. */
const refused = (status: number, error: string, reason: string) => ({ status, body: { error, reason } });

/** The sheet's plugin scenes over `base`, and Connections' refused link forms over `connections`. */
export function pluginScenes(base: Tree, connections: Tree): Scene[] {
  const tree = { ...base, plugins: PLUGIN_ROWS, "plugins/index": OFFERS };
  const install = (target: string) => `sheet/?form=install&target=${target}`;
  // Each refusal a post of Install answers, on Ping's page, where Install is armed at once.
  const posted: [string, number, string][] = [
    ["not_found", 404, "the registry offers no ping 0.3.0"],
    ["claim", 409, "plugin ping: claims `ping`, which the build's plugin ping holds"],
    ["manifest", 409, "ping: [process] run names no file in its package"],
    ["unsupported", 409, "ping: [[kernel.nodes]] needs a [process]"],
    ["artifact", 502, "artifacts/ping-0.3.0.tar.gz's sha256 is 9f3c…; the index says 1f2e…"],
    ["start", 502, "ping exited before its hello: exit status 1"],
    ["installed", 409, "Ping 0.3.0 is installed"],
  ];
  const read: [string, number, string][] = [
    ["no_registry", 503, "the setting taji.plugins.registry names no registry"],
    ["signature", 502, "index.json.sig does not verify index.json under this build's registry key"],
    ["registry", 502, "the entry ping 0.3.0 names version 0.2.0 in its manifest"],
  ];
  return [
    { id: "sheet-plugins", title: "Plugins in the sheet: Brief on with its update, Echo off, then Tide, Ping and Outsider offered, Outsider refused", url: "sheet/?form=plugins", tree },
    { id: "sheet-install", title: "Tide's consent page: every line it gets, its skill in a box not yet read to its end, Install disabled", url: install("tide"), tree },
    {
      id: "sheet-install-read",
      title: "Tide's consent page, its skill scrolled to its end: Install armed",
      url: install("tide"),
      tree,
      click: { at: "pre.in-text" },
      key: "End",
    },
    { id: "sheet-install-update", title: "Brief's update: the lines new since 1.0.0 first, the new skill whole, then what was agreed to", url: install("brief"), tree },
    { id: "sheet-install-refused", title: "Outsider's page: the kernel refuses it (a data source), its reason drawn, Install disabled", url: install("outsider"), tree },
    { id: "sheet-install-panes", title: "Solo's consent page, its last line the title-bar warning", url: install("solo"), tree: { ...tree, "plugins/index": [...OFFERS, SOLO] } },
    { id: "sheet-install-done", title: "Ping installed: the page says it is installed and on, Done", url: install("ping"), tree, press: ["Install"] },
    {
      id: "sheet-install-consent",
      title: "Install answered 409 consent: the lines the kernel answers redrawn, a new host and a skill unread, Install disabled until it is read",
      url: install("ping"),
      tree,
      press: ["Install"],
      answers: {
        "plugins/install": {
          status: 409,
          body: {
            error: "consent",
            reason: "This plugin's permissions changed since you read them. Read them again to install.",
            lines: [...PING.lines.slice(0, 3), "Connects to api.tides.example.", ...PING.lines.slice(4), TIDE_SKILL],
            digest: "1f2e3d4c5b6a79881726354453627180f9e8d7c6b5a4938271605f4e3d2c1b0b",
          },
        },
      },
    },
    ...posted.map(
      ([error, status, reason]): Scene => ({
        id: `sheet-install-${error}`,
        title: `Install answered ${status} ${error}: its title and the kernel's sentence over the lines`,
        url: install("ping"),
        tree,
        press: ["Install"],
        answers: { "plugins/install": refused(status, error, reason) },
      }),
    ),
    ...read.map(
      ([error, status, reason]): Scene => ({
        id: `sheet-plugins-${error}`,
        title: `The registry's index read ${status} ${error}: the installed rows, then the refusal where the offers stand`,
        url: "sheet/?form=plugins",
        tree,
        unread: { "plugins/index": refused(status, error, reason) },
      }),
    ),
    {
      id: "sheet-plugins-not_installed",
      title: "Turn on answered 409 not_installed (another sheet uninstalled Echo): said under its row",
      url: "sheet/?form=plugins",
      tree,
      press: ["Turn on"],
      answers: { "plugins/enable": refused(409, "not_installed", "echo is not an installed plugin") },
    },
    { id: "sheet-uninstall", title: "Uninstall Brief? what goes with it, Keep focused", url: "sheet/?form=plugins", tree, press: ["Uninstall…"] },
    {
      id: "connections-forms-refused",
      title: "Connections over a refused link/forms read: each class panel says why, never an empty frame",
      url: "?view=connections",
      tree: connections,
      unread: { "link/forms": refused(500, "io", "the link forms could not be read") },
    },
  ];
}
