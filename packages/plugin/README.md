# @taji/plugin

The window's plugin layer: a plugin's `definePlugin` value, the data hooks its panes read, and the realms that split who may import what. Not published; it comes from this repository.

- `index.ts`: what a pane imports, an installed pane's sandboxed frame included.
- `window.ts`: only the window's own realm (compiled-in plugins and the page).
- `host.ts`: only the shell.

The exports a frame uses, the floor it runs under and the pack step are in [`docs/plugins/window.md`](../../docs/plugins/window.md). `entries.test.ts` lists every name of the four entries.
