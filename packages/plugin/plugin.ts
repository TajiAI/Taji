// A plugin's UI: what it adds to the window, one `definePlugin` value its `plugin.tsx` default-exports. The window finds
// each by `ui/plugins.vite.ts` and `register`s them (`host.ts`) before its first
// render. A pane is a grid pane's body, by the kernel's pane kind; a page an entry in the left bar: a view `?view=<id>`
// lands on, or the opener of a pane of the plugin's. A fill is a body the host or another plugin embeds in a named slot (`Slot`); a command a plugin other
// plugins `run`; a form the link sheet draws for its word; an item data a host surface draws (a chart menu's row, a composer `/` command). An installed plugin's contributions (`setInstalled`) are
// framed, replaced whole while the window runs, and listed after every compiled-in one.
import { useSyncExternalStore, type ComponentType, type ReactElement } from "react";
import type { SettingsTab } from "@taji/kit/chart/view";
import type { Shown } from "@taji/kit/filings/rows";
import type { Tab } from "@taji/kit/financials/rows";
import type { LinkNode } from "./state/account";
import { via } from "./state/transport";
import { Refused } from "./state/wire";

/** What a body is handed of the desk: `chart` is the node of the chart it follows: its link group's first chart, else the focused one. */
export type DockProps = { deskId: string | null; chart: string | null };

/** The window's view: its own words, or a page's id. */
export type View = "desk" | "connections" | "accounts" | (string & {});

/** `place` is `<desk>/<pane>`: a body keys per-pane settings by it, so two panes of one kind keep each its own. */
export type PaneProps = DockProps & { place: string; paneId: number; active: boolean; maximized: boolean; onMaximize: (() => void) | null; /** The pane is in a link group with a chart on this layout: a body's `chart` is then that group's, not the focused one; a chart pane is a member and keeps the focused chart. */ linked: boolean };
/** `bare`: the host draws no `.pane-body`, and on the phone no head; the body's elements are `.pane`'s children. `keep`: under a page the
 *  body stays mounted, hidden and inert (`usePaneShown` false), so the return costs no rebuild; any other renders nothing there. */
export type Pane = {
  kind: string; label: string;
  Icon: () => ReactElement;                 // the dock's and the gallery's glyph
  Preview?: ComponentType;                  // the gallery card's still sketch; compiled-in panes only
  size?: { w?: number; h?: number; min?: { w: number; h: number } }; // px: the popup's first size, absent 480x420; `min` the least a popup's corner leaves it, absent 200x120
  Body: ComponentType<PaneProps>;
  Tools?: ComponentType<PaneProps>;         // drawn in the host's head, after the title
  link?: true;                              // the body follows `chart`: the host's head leads with the link key
  bare?: true; keep?: true;
};
/** A left bar entry, `side.page.<id>`; `id` is `[a-z0-9_]`, never one of the shell's own views. With `Body` it is a view in the canvas's place
 *  (`?view=<id>`); with `pane`, a kind of the same plugin's `panes`, a click opens it on the active desk as a dock click does, and the entry is off while no desk is open. */
export type Page = { id: string; label: string; order: number; Icon?: () => ReactElement } & ({ Body: ComponentType<{ deskId: string | null }> } | { pane: string });
/** What a toolbar slot's body is handed. */
export type ToolbarProps = { deskId: string | null; chart: string | null; enabled: boolean; link: LinkNode | undefined; linkRefused: Error | null; onView: (view: View) => void };

/** A slot's props: each slot the platform declares, here. */
export interface Slots {
  "toolbar.left@1": ToolbarProps;
  "toolbar.center@1": ToolbarProps;
  "toolbar.right@1": ToolbarProps;
  "toolbar.trade@1": ToolbarProps;
  "details.sections@1": { item: string; keyStats: boolean; shown: ReadonlySet<string> };
  "details.news@1": { symbol: string };
}
/** A body a plugin embeds in a slot (`fills`), by `slot` and `order`. */
export type Fill = { [K in keyof Slots]: { slot: K; order: number; Body: ComponentType<Slots[K]> } }[keyof Slots];

/** The Connections entry's dot. */
export type Dot = "live" | "reconnecting" | "closed";

/** What a plugin provides for others to `run`; each takes at most one argument. The host's own acts are typed functions of this package, never commands. */
export interface Commands {
  "chart.showTable@1": () => void;
  "chart.downloadData@1": () => void;
  "chart.openSettings@1": (to: { chart: string; tab?: SettingsTab }) => void;
  "chart.wantAlert@1": (id: string | null) => void;
  "chart.wantSelected@1": (id: string | null) => void;
  "chart.autoTimeframe@1": (to: { chart: string }) => Promise<void>;
  "reference.showNews@1": (symbol: string | null) => void;
  "reference.showFilings@1": (shown: Shown | null) => void;
  "reference.showFinancials@1": (to: { item: string | null; tab?: Tab }) => void;
  "watchlist.openNotes@1": (item: string | null) => void;
}

/** What a chart menu item is run with: the menu's own chart, its symbol, the price word the menu shows and the time. */
export type MenuAt = { chart: string; symbol: string; price: string | null; time: number | null };

/** What a composer command item is run with: the open desk and its focused chart. */
export type CommandAt = { deskId: string | null; chart: string | null };

/** Slots whose fill is data the host draws. */
export interface Items {
  "chart.menu@1": { label: string; run: (at: MenuAt) => void | Promise<void> };
  "composer.command@1": { label: string; hint?: string; run: (arg: string, at: CommandAt) => void | Promise<void> };
}
/** A row of data a host surface draws (`items`), by `slot` and `order`. */
export type Item = { [K in keyof Items]: { slot: K; id: string; order: number } & Items[K] }[keyof Items];

/** One plugin's contributions to the window: what `plugin.tsx` default-exports through `definePlugin`. */
export type Plugin = {
  /** The manifest's `id`; unique among plugins. */
  id: string;
  /** Pane bodies, by the kernel's pane kind. */
  panes?: Pane[];
  /** Left bar entries. */
  pages?: Page[];
  /** Bodies embedded in a named slot. */
  fills?: Fill[];
  /** `id` is the full registered word `<plugin id>.<word>`, as a pane's `kind` is. */
  items?: Item[];
  /** Commands other plugins `run`. */
  commands?: { [K in keyof Commands]?: Commands[K] };
  /** A link form the page draws itself: `#form=<word>`, `&target=` as given. Window realm only. */
  forms?: { word: string; Body: ComponentType<{ target: string | null; close: () => void }> }[];
};

/** What an installed plugin's frame may contribute: `panes` and `items`; the host refuses the rest. `definePlugin({...} satisfies FramePlugin)` checks it. */
export type FramePlugin = Pick<Plugin, "id" | "panes" | "items">;

/** The commands a frame may `run`: each one only shows something, and `chart.openSettings@1` only on the frame's own chart (`frame/host.tsx`). */
export type FrameCommands = Pick<
  Commands,
  "reference.showNews@1" | "reference.showFilings@1" | "reference.showFinancials@1" | "watchlist.openNotes@1" | "chart.showTable@1" | "chart.openSettings@1"
>;

/** Types `p` as a `Plugin` and returns it unchanged. */
export function definePlugin(p: Plugin): Plugin {
  return p;
}

const PLUGINS: Plugin[] = [];

/** The shell's own view words, which a page may not take. */
const SHELL_VIEWS = new Set(["desk", "connections", "accounts", "first"]);

/** Adds the compiled-in plugins; throws on an id, pane kind, page, item, command or form word already taken. */
export function register(plugins: Plugin[]): void {
  for (const plugin of plugins) {
    if (PLUGINS.some((held) => held.id === plugin.id)) throw new Error(`plugin \`${plugin.id}\`: taken`);
    for (const pane of plugin.panes ?? []) {
      if (panes().some((held) => held.kind === pane.kind)) throw new Error(`plugin pane \`${pane.kind}\`: taken`);
    }
    for (const page of plugin.pages ?? []) {
      if (SHELL_VIEWS.has(page.id) || pages().some((held) => held.id === page.id)) throw new Error(`plugin page \`${page.id}\`: the view is taken`);
    }
    for (const item of plugin.items ?? []) {
      if (PLUGINS.some((held) => held.items?.some((one) => one.slot === item.slot && one.id === item.id))) throw new Error(`plugin item \`${item.slot}/${item.id}\`: taken`);
    }
    for (const id of Object.keys(plugin.commands ?? {})) {
      if (PLUGINS.some((held) => held.commands && Object.hasOwn(held.commands, id))) throw new Error(`plugin command \`${id}\`: taken`);
    }
    for (const form of plugin.forms ?? []) {
      if (formOf(form.word)) throw new Error(`plugin form \`${form.word}\`: taken`);
    }
    PLUGINS.push(plugin);
  }
}

/** The installed set, after `PLUGINS` in every list that reads it; its version moves on each `setInstalled`. */
let INSTALLED: Plugin[] = [];
let version = 0;
const heard = new Set<() => void>();

/** What `plugin` holds that a compiled-in plugin or one of `held` already holds, as the sentence; null when nothing. */
function clash(plugin: Plugin, held: Plugin[]): string | null {
  const all = [...PLUGINS, ...held];
  if (all.some((one) => one.id === plugin.id)) return `plugin \`${plugin.id}\` is taken`;
  const words: [string, (one: Plugin) => string[]][] = [
    ["pane", (one) => (one.panes ?? []).map((pane) => pane.kind)],
    ["item", (one) => (one.items ?? []).map((item) => `${item.slot}/${item.id}`)],
    ["command", (one) => Object.keys(one.commands ?? {})],
  ];
  for (const [what, of] of words) {
    const taken = of(plugin).find((word) => all.some((one) => of(one).includes(word)));
    if (taken !== undefined) return `${plugin.id}'s ${what} \`${taken}\` is taken`;
  }
  return null;
}

/** The installed plugins, replaced whole. One whose id, kind, item or command a compiled-in plugin or an earlier one holds is left out; the answer maps its id to the sentence. Never throws. */
export function setInstalled(plugins: Plugin[]): Record<string, string> {
  const left: Record<string, string> = {};
  const kept: Plugin[] = [];
  for (const plugin of plugins) {
    const said = clash(plugin, kept);
    if (said === null) kept.push(plugin);
    else left[plugin.id] = said;
  }
  INSTALLED = kept;
  version++;
  for (const tell of heard) tell();
  return left;
}

const onRegistry = (tell: () => void) => (heard.add(tell), () => void heard.delete(tell));
/** Re-renders its caller when the installed set changes. */
export function useRegistry(): number {
  return useSyncExternalStore(
    onRegistry,
    () => version,
  );
}

export const panes = (): Pane[] => [...PLUGINS, ...INSTALLED].flatMap((plugin) => plugin.panes ?? []);
export const pages = (): Page[] => PLUGINS.flatMap((plugin) => plugin.pages ?? []).sort((a, b) => a.order - b.order);
export const formOf = (word: string) => PLUGINS.flatMap((plugin) => plugin.forms ?? []).find((form) => form.word === word);
/** What `of` gives for `slot` over the compiled-in plugins, then the installed, each by `order`. */
function inSlot<T extends { slot: string; order: number }>(of: (plugin: Plugin) => T[] | undefined, slot: string): T[] {
  const at = (plugins: Plugin[]) => plugins.flatMap((plugin) => of(plugin) ?? []).filter((one) => one.slot === slot).sort((a, b) => a.order - b.order);
  return [...at(PLUGINS), ...at(INSTALLED)];
}
/** The fills of `slot`, by `order`. */
export const fills = <K extends keyof Slots>(slot: K): Extract<Fill, { slot: K }>[] => inSlot((plugin) => plugin.fills, slot) as Extract<Fill, { slot: K }>[];
/** The items of `slot`, by `order`. */
export const items = <K extends keyof Items>(slot: K): Extract<Item, { slot: K }>[] => inSlot((plugin) => plugin.items, slot) as Extract<Item, { slot: K }>[];
const slotsAt = new Map<string, { version: number; items: Item[] }>();
/** `items(slot)`, re-rendering its caller when the installed set changes: one array per registry version. */
export function useItems<K extends keyof Items>(slot: K): Extract<Item, { slot: K }>[] {
  const read = () => {
    const held = slotsAt.get(slot);
    if (held?.version === version) return held.items;
    const fresh = items(slot);
    slotsAt.set(slot, { version, items: fresh });
    return fresh;
  };
  return useSyncExternalStore(onRegistry, read) as Extract<Item, { slot: K }>[];
}

/** The registered view `view` names, if any: a page with a `Body`, never a pane's opener. */
export function pageOf(view: string | null | undefined): Extract<Page, { Body: unknown }> | undefined {
  return view ? pages().find((page): page is Extract<Page, { Body: unknown }> => page.id === view && "Body" in page) : undefined;
}

/** A plugin's command; refused `no_command` when none provides it. It calls the command before its first `await`, so an opener acts inside the click. */
export async function run<K extends keyof Commands>(id: K, ...args: Parameters<Commands[K]>): Promise<Awaited<ReturnType<Commands[K]>>> {
  if (via) return (await via.run(id, args[0])) as Awaited<ReturnType<Commands[K]>>;
  const command = PLUGINS.find((plugin) => plugin.commands && Object.hasOwn(plugin.commands, id))?.commands?.[id] as ((...args: unknown[]) => unknown) | undefined;
  if (!command) throw new Refused(`command ${id}`, 404, { error: "no_command", reason: `No plugin provides ${id}` });
  return (await command(...args)) as Awaited<ReturnType<Commands[K]>>;
}
