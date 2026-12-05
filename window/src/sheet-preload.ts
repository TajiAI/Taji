// The sheet's whole bridge (`sheet.ts`): close itself, say it has drawn (the view shows only then), ask the Agent out
// into its own window, bring the window forward, and how long since the main process last moved, showed or hid the view.
import { contextBridge, ipcRenderer } from "electron";

let placed = performance.now();
ipcRenderer.on("sheet.placed", () => void (placed = performance.now()));

contextBridge.exposeInMainWorld("taji", {
  close: (): Promise<void> => ipcRenderer.invoke("sheet.close"),
  /** The page has bought its token and drawn its first reads: the view shows and takes the keys. */
  ready: (): Promise<void> => ipcRenderer.invoke("sheet.ready"),
  /** Pops the Agent out into its own window, past the sheet's scrim. */
  agent: (): Promise<void> => ipcRenderer.invoke("sheet.agent"),
  /** Brings Taji's window to the front, from the browser a step was done in. */
  front: (): Promise<void> => ipcRenderer.invoke("front"),
  /** Milliseconds since the view last moved, showed or hid. */
  placed: (): number => performance.now() - placed,
});
