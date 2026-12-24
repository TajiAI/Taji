// Every first-party key, by id: the defaults, the one place a chord's glyphs and words are written. The dispatchers
// (`keys.ts`'s `route`, `plugins/chart/ui/gesture.ts`'s `keyAct` and `editAct`) ask `keymap.ts`'s `is` per row, a
// component's own handler keeps its code, and `shortcuts.test.ts` holds each to its rows in both directions. A chip or a menu row reads `keymap.ts`'s `keysOf`, never a literal.
export type Via = "route" | "keyAct" | "editAct" | "local" | "gesture";
export type Group = "Window" | "Layout" | "Chart" | "Drawing" | "Trading" | "Watchlist" | "Agent";
export type Shortcut = {
  /** The chord in Mac glyphs, as `keyText` takes it: modifiers (⌘ ⌥ ⇧) then one key ("1–9" is nine). */
  keys: string;
  label: string;
  group: Group;
  /** The dispatchers that act on it: a chord two take (⌥A, ⇧F, Esc) names both. `gesture` is shown, never fired. */
  via: Via | readonly Via[];
  /** No control shows it: none runs it, or the one that does shows no tip (the dock's handle shows the dock on arrival). */
  unhinted?: true;
};

export const SHORTCUTS = {
  // keys.ts route
  interval: { keys: "1–9", label: "Change interval", group: "Chart", via: "route", unhinted: true },
  intervalComma: { keys: ",", label: "Change interval", group: "Chart", via: "route", unhinted: true },
  indicators: { keys: "/", label: "Indicators", group: "Chart", via: "route" },
  symbol: { keys: "⌘ ⇧ T", label: "Change symbol", group: "Chart", via: "route" },
  prompt: { keys: "⌘ K", label: "Ask the agent", group: "Window", via: "route" },
  undo: { keys: "⌘ Z", label: "Undo", group: "Chart", via: "route" },
  redo: { keys: "⌘ ⇧ Z", label: "Redo", group: "Chart", via: "route" },
  redoY: { keys: "⌘ Y", label: "Redo", group: "Chart", via: "route", unhinted: true },
  fullscreen: { keys: "⇧ F", label: "Fullscreen mode", group: "Window", via: ["route", "keyAct"] },
  alert: { keys: "⌥ A", label: "Create alert", group: "Chart", via: ["route", "keyAct"] },
  dock: { keys: "⌘ ⌥ B", label: "Show the dock", group: "Window", via: "route", unhinted: true },
  dockApp: { keys: "⌥ 1–9", label: "Open the dock's app", group: "Window", via: "route" },
  bar: { keys: "⌘ B", label: "Show or hide the sidebar", group: "Window", via: "route" },
  layoutNext: { keys: "⌘ ⌥ →", label: "Next layout", group: "Layout", via: "route", unhinted: true },
  layoutPrev: { keys: "⌘ ⌥ ←", label: "Previous layout", group: "Layout", via: "route", unhinted: true },
  maximize: { keys: "⌥ ↵", label: "Maximize the pane", group: "Layout", via: "route" },
  closePane: { keys: "⌘ W", label: "Close pane", group: "Layout", via: "route" },
  splitRight: { keys: "⌘ \\", label: "Split right", group: "Layout", via: "route" },
  newLayout: { keys: "⌘ T", label: "New layout", group: "Layout", via: "route" },
  settings: { keys: "⌘ ,", label: "Open Settings", group: "Window", via: "route" },
  catalog: { keys: "⌘ ⇧ C", label: "Open the catalog", group: "Window", via: "route" },
  shortcuts: { keys: "⌘ /", label: "Keyboard shortcuts", group: "Window", via: "route" },
  shortcutsAsk: { keys: "?", label: "Keyboard shortcuts", group: "Window", via: "route", unhinted: true },
  newConversation: { keys: "⌘ N", label: "New conversation", group: "Window", via: "route" },
  search: { keys: "⌘ F", label: "Search desks and conversations", group: "Window", via: "route" },
  chartNext: { keys: "F6", label: "Next chart", group: "Layout", via: "route", unhinted: true },
  chartPrev: { keys: "⇧ F6", label: "Previous chart", group: "Layout", via: "route", unhinted: true },
  escape: { keys: "Esc", label: "Cancel, close the topmost popup, or leave a page for the desk", group: "Window", via: ["route", "editAct"] },

  // keys.ts route: the focused pane's Ask
  askPane: { keys: "⌘ ⇧ K", label: "Ask the agent about the pane", group: "Window", via: "route" },
  // keys.ts route: the focused pane's written tool's (ui/src/shell/Frame.tsx writtenTarget; versions, its trigger)
  showTable: { keys: "⌘ ⌥ G", label: "Show the pane's stored rows as a table, or its fault", group: "Layout", via: "route" },
  revert: { keys: "⌘ ⌥ R", label: "Go back to the previous working version of the focused pane", group: "Layout", via: "route" },
  versions: { keys: "⌘ ⌥ V", label: "Open the focused pane's versions", group: "Layout", via: "route" },

  // keys.ts route: the open approval's (ui/src/shell/ApprovalCard.tsx)
  editOrder: { keys: "⌘ E", label: "Edit the order awaiting approval in the ticket", group: "Trading", via: "route" },

  // keys.ts route: the answers (ui/src/shell/Answers.tsx)
  keep: { keys: "⌘ S", label: "Keep the answer on the desk", group: "Layout", via: "route" },

  // plugins/chart/ui/gesture.ts keyAct
  panLeft: { keys: "←", label: "Scroll left a bar", group: "Chart", via: "keyAct", unhinted: true },
  panRight: { keys: "→", label: "Scroll right a bar", group: "Chart", via: "keyAct", unhinted: true },
  panLeftFar: { keys: "⌘ ←", label: "Scroll left a tenth of the screen", group: "Chart", via: "keyAct" },
  panRightFar: { keys: "⌘ →", label: "Scroll right a tenth of the screen", group: "Chart", via: "keyAct" },
  panLeftAlt: { keys: "⌥ ←", label: "Scroll left a tenth of the screen", group: "Chart", via: "keyAct", unhinted: true },
  panRightAlt: { keys: "⌥ →", label: "Scroll right a tenth of the screen", group: "Chart", via: "keyAct", unhinted: true },
  firstBar: { keys: "⌥ ⇧ ←", label: "Scroll to the first bar", group: "Chart", via: "keyAct", unhinted: true },
  lastBar: { keys: "⌥ ⇧ →", label: "Scroll to the latest bar", group: "Chart", via: "keyAct", unhinted: true },
  heatBrighter: { keys: "⌥ ⇧ ↑", label: "Heatmap brighter", group: "Chart", via: "keyAct", unhinted: true },
  heatDimmer: { keys: "⌥ ⇧ ↓", label: "Heatmap dimmer", group: "Chart", via: "keyAct", unhinted: true },
  zoomIn: { keys: "⌘ ↑", label: "Zoom in", group: "Chart", via: "keyAct" },
  zoomOut: { keys: "⌘ ↓", label: "Zoom out", group: "Chart", via: "keyAct" },
  crossLeft: { keys: "⇧ ←", label: "Crosshair one bar left", group: "Chart", via: "keyAct", unhinted: true },
  crossRight: { keys: "⇧ →", label: "Crosshair one bar right", group: "Chart", via: "keyAct", unhinted: true },
  crossFirst: { keys: "Home", label: "Crosshair to the first bar on screen", group: "Chart", via: "keyAct", unhinted: true },
  crossLast: { keys: "End", label: "Crosshair to the last bar on screen", group: "Chart", via: "keyAct", unhinted: true },
  resetView: { keys: "⌥ R", label: "Reset chart view", group: "Chart", via: "keyAct" },
  resetTime: { keys: "⌘ ⌥ Q", label: "Reset the time scale", group: "Chart", via: "keyAct" },
  goTo: { keys: "⌥ G", label: "Go to date", group: "Chart", via: "keyAct" },
  note: { keys: "⌥ N", label: "Add text note", group: "Chart", via: "keyAct" },
  watch: { keys: "⌥ W", label: "Add to watchlist", group: "Chart", via: "keyAct", unhinted: true },
  session: { keys: "⌥ ⇧ E", label: "Switch session", group: "Chart", via: "keyAct", unhinted: true },
  percentScale: { keys: "⌥ P", label: "Percentage scale", group: "Chart", via: "keyAct" },
  logScale: { keys: "⌥ L", label: "Log scale", group: "Chart", via: "keyAct" },
  invertScale: { keys: "⌥ I", label: "Invert scale", group: "Chart", via: "keyAct" },
  trendTool: { keys: "⌥ T", label: "Trendline", group: "Drawing", via: "keyAct" },
  fibTool: { keys: "⌥ F", label: "Fib retracement", group: "Drawing", via: "keyAct" },
  rectTool: { keys: "⌥ ⇧ R", label: "Rectangle", group: "Drawing", via: "keyAct" },
  hline: { keys: "⌥ H", label: "Horizontal line", group: "Drawing", via: "keyAct" },
  hray: { keys: "⌥ J", label: "Horizontal ray", group: "Drawing", via: "keyAct" },
  vline: { keys: "⌥ V", label: "Vertical line", group: "Drawing", via: "keyAct" },
  crossline: { keys: "⌥ C", label: "Crossline", group: "Drawing", via: "keyAct" },
  hideDrawings: { keys: "⌃ ⌥ H", label: "Hide drawings", group: "Drawing", via: "keyAct" },
  ticket: { keys: "⇧ T", label: "Order ticket", group: "Trading", via: ["route", "keyAct"] },
  dom: { keys: "⇧ D", label: "Depth of market", group: "Trading", via: "keyAct", unhinted: true },
  buy: { keys: "⇧ B", label: "Buy at market", group: "Trading", via: "keyAct", unhinted: true },
  sell: { keys: "⇧ S", label: "Sell at market", group: "Trading", via: "keyAct", unhinted: true },
  buyLimit: { keys: "⌥ ⇧ B", label: "Buy limit at the crosshair", group: "Trading", via: "keyAct" },
  sellLimit: { keys: "⌥ ⇧ S", label: "Sell limit at the crosshair", group: "Trading", via: "keyAct" },
  track: { keys: "⌥ Q", label: "Track the quote on or off", group: "Trading", via: "local" },

  // plugins/chart/ui/gesture.ts editAct
  remove: { keys: "⌫", label: "Remove the selected drawing", group: "Drawing", via: "editAct" },
  removeDel: { keys: "Del", label: "Remove the selected drawing", group: "Drawing", via: "editAct", unhinted: true },
  copy: { keys: "⌘ C", label: "Copy drawing", group: "Drawing", via: "editAct" },
  cut: { keys: "⌘ X", label: "Cut drawing", group: "Drawing", via: "editAct", unhinted: true },
  paste: { keys: "⌘ V", label: "Paste drawing", group: "Drawing", via: "editAct" },

  // a component's own key handler
  layoutMenu: { keys: "↓", label: "Open the tab's menu", group: "Layout", via: "local", unhinted: true },
  starIndicator: { keys: "⇧ ↵", label: "Add to or remove from favorites", group: "Chart", via: "local" },
  listNext: { keys: "↓", label: "Next symbol", group: "Watchlist", via: "local", unhinted: true },
  listPrev: { keys: "↑", label: "Previous symbol", group: "Watchlist", via: "local", unhinted: true },
  listExtendDown: { keys: "⇧ ↓", label: "Extend the selection down", group: "Watchlist", via: "local", unhinted: true },
  listExtendUp: { keys: "⇧ ↑", label: "Extend the selection up", group: "Watchlist", via: "local", unhinted: true },
  listAll: { keys: "⌘ A", label: "Select all symbols", group: "Watchlist", via: "local", unhinted: true },
  listNone: { keys: "Esc", label: "Clear the selection", group: "Watchlist", via: "local", unhinted: true },
  listFlag: { keys: "⌥ ↵", label: "Flag or unflag", group: "Watchlist", via: "local" },
  listRemove: { keys: "⌫", label: "Remove the selected symbols", group: "Watchlist", via: "local", unhinted: true },
  watchlists: { keys: "⇧ W", label: "Watchlists", group: "Watchlist", via: "local" },
  // The symbol search's Add symbol.
  addAndClose: { keys: "⇧ Click", label: "Add the symbol and close the search", group: "Watchlist", via: "local" },
  addAndCloseEnter: { keys: "⇧ ↵", label: "Add the symbol and close the search", group: "Watchlist", via: "local" },
  stopTurn: { keys: "Esc", label: "Stop the agent's turn", group: "Agent", via: "local" },
  steer: { keys: "Tab", label: "Send after the running turn", group: "Agent", via: "local", unhinted: true },
  mode: { keys: "⇧ Tab", label: "Next mode", group: "Agent", via: "local" },
  allowOnce: { keys: "⌘ Y", label: "Allow", group: "Agent", via: "local" },
  allowAlways: { keys: "⌘ ⌥ Y", label: "Always allow", group: "Agent", via: "local" },
  reject: { keys: "⌘ ⌥ Z", label: "Reject", group: "Agent", via: "local" },
  voice: { keys: "⌘ ⇧ V", label: "Voice on or off", group: "Agent", via: "route" },
  voiceMic: { keys: "⌥ M", label: "Mute or unmute the microphone", group: "Agent", via: "local" },
  voiceSound: { keys: "⌥ ⇧ M", label: "Mute or unmute the voice", group: "Agent", via: "local" },
  agentLens: { keys: "⌘ ⇧ A", label: "Show what your agent reads", group: "Agent", via: "local" },

  // pointer gestures
  cloneDrag: { keys: "⌘ Drag", label: "Clone the drawing", group: "Drawing", via: "gesture" },
  maximizeDouble: { keys: "Double click", label: "Maximize the pane", group: "Layout", via: "gesture" },
  collapseDouble: { keys: "⌘ Double click", label: "Collapse or restore the pane", group: "Layout", via: "gesture" },
  autoTimeframe: { keys: "⌘ Double tap", label: "Auto timeframe", group: "Chart", via: "gesture" },
  scrollZoom: { keys: "⌥ Scroll", label: "Zoom across timeframes (auto timeframe)", group: "Chart", via: "gesture" },
} as const satisfies Record<string, Shortcut>;

export type ShortcutId = keyof typeof SHORTCUTS;

export type Chord = { ctrl: boolean; meta: boolean; alt: boolean; shift: boolean; key: string };

const MODS = { "⌃": "ctrl", "⌘": "meta", "⌥": "alt", "⇧": "shift" } as const;
/** The glyph each named key is written as, to the key `KeyboardEvent.key` spells it. */
export const NAMED: Record<string, string> = { Space: " ", "↵": "Enter", Esc: "Escape", "←": "ArrowLeft", "→": "ArrowRight", "↑": "ArrowUp", "↓": "ArrowDown", "⌫": "Backspace", Del: "Delete", Home: "Home", End: "End", Tab: "Tab" };

/** The chords a `keys` string names, the key as `KeyboardEvent.key` spells it (a letter upper case); none for a pointer gesture ("⌘ Drag"). */
export function chords(keys: string): Chord[] {
  const tokens = keys.split(" ");
  const last = tokens.pop()!;
  if (!tokens.every((token) => Object.hasOwn(MODS, token))) return [];
  const mods = { ctrl: tokens.includes("⌃"), meta: tokens.includes("⌘"), alt: tokens.includes("⌥"), shift: tokens.includes("⇧") };
  const range = /^(\d)–(\d)$/.exec(last);
  const names = range ? Array.from({ length: Number(range[2]) - Number(range[1]) + 1 }, (_, i) => String(Number(range[1]) + i)) : Object.hasOwn(NAMED, last) ? [NAMED[last]!] : /^F\d{1,2}$/.test(last) || (last.length === 1 && !Object.hasOwn(MODS, last)) ? [last] : [];
  return names.map((key) => ({ ...mods, key }));
}
