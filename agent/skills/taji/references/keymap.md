# Hotkeys

Generated from `packages/kit/shell/shortcuts.ts` by `packages/kit/shell/keymap.test.ts` (`KEYMAP_WRITE=1` rewrites it).

The user's hotkeys are the window setting `taji.keys`: `{"<id>": "<chord>" | null}` over the defaults below. A chord is the table's glyphs, modifiers in the order `⌃ ⌘ ⌥ ⇧`, then the key, one space apart (`"⌘ ⇧ K"`, `"⌃ ⌥ T"`); `null` leaves the command no key. Change them only when the user asks:

1. `read {route: "read/ui/settings"}` and take `taji.keys` (absent is `{}`).
2. Post the whole map with the change merged: `call {route: "verb/ui/settings/set", body: {key: "taji.keys", value: {...}}}`. It is held for the user's approval in Taji's window; say so. `value: null` restores every default.
3. A chord another command holds: set that command to `null` in the same map and tell the user it lost its key.

An entry that cannot apply does nothing and shows as an error on its row in the window's shortcuts (⌘/): a row marked `no`, an unknown id, more than one chord, a chord a fixed row holds, Tab, ⇧ Tab, ↵, Esc, ⌘ Q, ⌘ H, ⌘ ⌥ H, ⌘ M, ⌘ ⇧ W, ⌘ \`, ⌘ Tab and ⌘ Space (reserved), a key that types without ⌘, ⌃ or ⌥, and a window command (`closePane`, `newLayout`, `splitRight`, `newConversation`, `search`, `voice`, `keep`) without ⌘, and a ⌃ chord on a command the window routes (`prompt`, `fullscreen`, `dock`, `bar`, `catalog`, `shortcutsAsk`, `newConversation`, `search`, `askPane`, `layoutNext`, `layoutPrev`, `maximize`, `closePane`, `splitRight`, `newLayout`, `chartNext`, `chartPrev`, `showTable`, `revert`, `versions`, `keep`, `indicators`, `symbol`, `undo`, `redo`, `redoY`, `alert`, `editOrder`, `ticket`, `voice`). ⌃ is Ctrl, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift off a Mac.

| Group | Id | Default | Does | Changeable |
|---|---|---|---|---|
| Window | `prompt` | ⌘ K | Ask the agent | yes |
| Window | `fullscreen` | ⇧ F | Fullscreen mode | yes |
| Window | `dock` | ⌘ ⌥ B | Show the dock | yes |
| Window | `dockApp` | ⌥ 1–9 | Open the dock's app | no: Each dock app has its own number |
| Window | `bar` | ⌘ B | Show or hide the sidebar | yes |
| Window | `settings` | ⌘ , | Open Settings | no: The app menu names it |
| Window | `catalog` | ⌘ ⇧ C | Open the catalog | yes |
| Window | `shortcuts` | ⌘ / | Keyboard shortcuts | no: The app menu names it |
| Window | `shortcutsAsk` | ? | Keyboard shortcuts | yes |
| Window | `newConversation` | ⌘ N | New conversation | yes |
| Window | `search` | ⌘ F | Search desks and conversations | yes |
| Window | `escape` | Esc | Cancel, close the topmost popup, or leave a page for the desk | no: Esc always cancels |
| Window | `askPane` | ⌘ ⇧ K | Ask the agent about the pane | yes |
| Layout | `layoutNext` | ⌘ ⌥ → | Next layout | yes |
| Layout | `layoutPrev` | ⌘ ⌥ ← | Previous layout | yes |
| Layout | `maximize` | ⌥ ↵ | Maximize the pane | yes |
| Layout | `closePane` | ⌘ W | Close pane | yes |
| Layout | `splitRight` | ⌘ \ | Split right | yes |
| Layout | `newLayout` | ⌘ T | New layout | yes |
| Layout | `chartNext` | F6 | Next chart | yes |
| Layout | `chartPrev` | ⇧ F6 | Previous chart | yes |
| Layout | `showTable` | ⌘ ⌥ G | Show the pane's stored rows as a table, or its fault | yes |
| Layout | `revert` | ⌘ ⌥ R | Go back to the previous working version of the focused pane | yes |
| Layout | `versions` | ⌘ ⌥ V | Open the focused pane's versions | yes |
| Layout | `keep` | ⌘ S | Keep the answer on the desk | yes |
| Layout | `layoutMenu` | ↓ | Open the tab's menu | no: Its list owns its keys |
| Layout | `maximizeDouble` | Double click | Maximize the pane | no: A pointer gesture |
| Layout | `collapseDouble` | ⌘ Double click | Collapse or restore the pane | no: A pointer gesture |
| Chart | `interval` | 1–9 | Change interval | no: A digit or comma opens the interval box only on the chart |
| Chart | `intervalComma` | , | Change interval | no: A digit or comma opens the interval box only on the chart |
| Chart | `indicators` | / | Indicators | yes |
| Chart | `symbol` | ⌘ ⇧ T | Change symbol | yes |
| Chart | `undo` | ⌘ Z | Undo | yes |
| Chart | `redo` | ⌘ ⇧ Z | Redo | yes |
| Chart | `redoY` | ⌘ Y | Redo | yes |
| Chart | `alert` | ⌥ A | Create alert | yes |
| Chart | `panLeft` | ← | Scroll left a bar | yes |
| Chart | `panRight` | → | Scroll right a bar | yes |
| Chart | `panLeftFar` | ⌘ ← | Scroll left a tenth of the screen | yes |
| Chart | `panRightFar` | ⌘ → | Scroll right a tenth of the screen | yes |
| Chart | `panLeftAlt` | ⌥ ← | Scroll left a tenth of the screen | yes |
| Chart | `panRightAlt` | ⌥ → | Scroll right a tenth of the screen | yes |
| Chart | `firstBar` | ⌥ ⇧ ← | Scroll to the first bar | yes |
| Chart | `lastBar` | ⌥ ⇧ → | Scroll to the latest bar | yes |
| Chart | `heatBrighter` | ⌥ ⇧ ↑ | Heatmap brighter | yes |
| Chart | `heatDimmer` | ⌥ ⇧ ↓ | Heatmap dimmer | yes |
| Chart | `zoomIn` | ⌘ ↑ | Zoom in | yes |
| Chart | `zoomOut` | ⌘ ↓ | Zoom out | yes |
| Chart | `crossLeft` | ⇧ ← | Crosshair one bar left | yes |
| Chart | `crossRight` | ⇧ → | Crosshair one bar right | yes |
| Chart | `crossFirst` | Home | Crosshair to the first bar on screen | yes |
| Chart | `crossLast` | End | Crosshair to the last bar on screen | yes |
| Chart | `resetView` | ⌥ R | Reset chart view | yes |
| Chart | `resetTime` | ⌘ ⌥ Q | Reset the time scale | yes |
| Chart | `goTo` | ⌥ G | Go to date | yes |
| Chart | `note` | ⌥ N | Add text note | yes |
| Chart | `watch` | ⌥ W | Add to watchlist | yes |
| Chart | `session` | ⌥ ⇧ E | Switch session | yes |
| Chart | `percentScale` | ⌥ P | Percentage scale | yes |
| Chart | `logScale` | ⌥ L | Log scale | yes |
| Chart | `invertScale` | ⌥ I | Invert scale | yes |
| Chart | `starIndicator` | ⇧ ↵ | Add to or remove from favorites | no: Its list owns its keys |
| Chart | `autoTimeframe` | ⌘ Double tap | Auto timeframe | no: A pointer gesture |
| Chart | `scrollZoom` | ⌥ Scroll | Zoom across timeframes (auto timeframe) | no: A pointer gesture |
| Drawing | `trendTool` | ⌥ T | Trendline | yes |
| Drawing | `fibTool` | ⌥ F | Fib retracement | yes |
| Drawing | `rectTool` | ⌥ ⇧ R | Rectangle | yes |
| Drawing | `hline` | ⌥ H | Horizontal line | yes |
| Drawing | `hray` | ⌥ J | Horizontal ray | yes |
| Drawing | `vline` | ⌥ V | Vertical line | yes |
| Drawing | `crossline` | ⌥ C | Crossline | yes |
| Drawing | `hideDrawings` | ⌃ ⌥ H | Hide drawings | yes |
| Drawing | `remove` | ⌫ | Remove the selected drawing | yes |
| Drawing | `removeDel` | Del | Remove the selected drawing | yes |
| Drawing | `copy` | ⌘ C | Copy drawing | yes |
| Drawing | `cut` | ⌘ X | Cut drawing | yes |
| Drawing | `paste` | ⌘ V | Paste drawing | yes |
| Drawing | `cloneDrag` | ⌘ Drag | Clone the drawing | no: A pointer gesture |
| Trading | `editOrder` | ⌘ E | Edit the order awaiting approval in the ticket | yes |
| Trading | `ticket` | ⇧ T | Order ticket | yes |
| Trading | `dom` | ⇧ D | Depth of market | yes |
| Trading | `buy` | ⇧ B | Buy at market | yes |
| Trading | `sell` | ⇧ S | Sell at market | yes |
| Trading | `buyLimit` | ⌥ ⇧ B | Buy limit at the crosshair | yes |
| Trading | `sellLimit` | ⌥ ⇧ S | Sell limit at the crosshair | yes |
| Trading | `track` | ⌥ Q | Track the quote on or off | no: Its list owns its keys |
| Watchlist | `listNext` | ↓ | Next symbol | no: Its list owns its keys |
| Watchlist | `listPrev` | ↑ | Previous symbol | no: Its list owns its keys |
| Watchlist | `listExtendDown` | ⇧ ↓ | Extend the selection down | no: Its list owns its keys |
| Watchlist | `listExtendUp` | ⇧ ↑ | Extend the selection up | no: Its list owns its keys |
| Watchlist | `listAll` | ⌘ A | Select all symbols | no: Its list owns its keys |
| Watchlist | `listNone` | Esc | Clear the selection | no: Its list owns its keys |
| Watchlist | `listFlag` | ⌥ ↵ | Flag or unflag | no: Its list owns its keys |
| Watchlist | `listRemove` | ⌫ | Remove the selected symbols | no: Its list owns its keys |
| Watchlist | `watchlists` | ⇧ W | Watchlists | no: Its list owns its keys |
| Watchlist | `addAndClose` | ⇧ Click | Add the symbol and close the search | no: Its list owns its keys |
| Watchlist | `addAndCloseEnter` | ⇧ ↵ | Add the symbol and close the search | no: Its list owns its keys |
| Agent | `stopTurn` | Esc | Stop the agent's turn | no: Its list owns its keys |
| Agent | `steer` | Tab | Send after the running turn | no: Its list owns its keys |
| Agent | `mode` | ⇧ Tab | Next mode | no: Its list owns its keys |
| Agent | `allowOnce` | ⌘ Y | Allow | no: Its list owns its keys |
| Agent | `allowAlways` | ⌘ ⌥ Y | Always allow | no: Its list owns its keys |
| Agent | `reject` | ⌘ ⌥ Z | Reject | no: Its list owns its keys |
| Agent | `voice` | ⌘ ⇧ V | Voice on or off | yes |
| Agent | `voiceMic` | ⌥ M | Mute or unmute the microphone | no: Its list owns its keys |
| Agent | `voiceSound` | ⌥ ⇧ M | Mute or unmute the voice | no: Its list owns its keys |
| Agent | `agentLens` | ⌘ ⇧ A | Show what your agent reads | no: Its list owns its keys |
