// The page's doors out of its sandbox: a capture PNG for the Agent, and the
// sound cues the main process decides (`cues.ts`), on a Mac the trackpad's haptic tap (`haptic.ts`), the Agent's own window,
// a pane's mini-monitor, the link sheet over the page's pane (`sheet.ts`), a reopen after the page threw (`recover()`), and a hung plugin's frames
// stopped (`stop`).
import { contextBridge, ipcRenderer, type IpcRendererEvent } from "electron";
import type { ChatAsk } from "./agent";
import type { MonitorAsk } from "./monitor";

type Rect = { x: number; y: number; width: number; height: number };
type Cue = { sound: string; volume: number; file?: string };

// A Mac menu item clicked (`main.ts`): its key, pressed where the page's focus is.
ipcRenderer.on("key", (_e, init: KeyboardEventInit) => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true })));

contextBridge.exposeInMainWorld("taji", {
  /** Taji's window holds an installed plugin's frames to no host (`main.ts`): the page mounts them here and on a paired phone. */
  frames: true,
  /** Whether this app can register itself to open at login (`login.ts`): a packaged one. The page then offers `taji.open_at_login`. */
  openAtLogin: process.argv.includes("--open-at-login"),
  /** Stops the kernel, `stopExits` the exits it holds too, and closes the window without re-asking what the page already confirmed; the kernel's held exits instead when it refused over them. */
  quit: (stopExits: boolean): Promise<string[] | null> => ipcRenderer.invoke("quit", stopExits),
  /** Reopens the page, the Agent's own window's and a mini-monitor's too, on a fresh nonce (`recover()`, `loadAgent()`, `loadMonitor()` in `main.ts`), for a page that threw while drawing. */
  recover: (): Promise<void> => ipcRenderer.invoke("recover"),
  /** Kills hung `plugin`'s frames process (`stopFrames` in `hung.ts`); the plugins whose frames it held. */
  stop: (plugin: string): Promise<string[]> => ipcRenderer.invoke("frames.stop", plugin),
  ...(process.platform === "darwin" && {
    /** Taps the trackpad, felt under a finger; absent off macOS. */
    haptic: (kind: "alignment" | "level" | "generic"): Promise<void> => ipcRenderer.invoke("haptic", kind),
  }),
  snapshot: {
    /** The rectangle's PNG as base64 (null rect: the whole page), its long edge at most `maxEdge`; null when refused. */
    png: (rect: Rect | null, opts?: { maxEdge?: number }): Promise<string | null> => ipcRenderer.invoke("snapshot.png", rect, opts),
    /** `on` while a capture is taken: the page paints even with its window hidden. */
    awake: (on: boolean): Promise<void> => ipcRenderer.invoke("snapshot.awake", on),
  },
  agent: {
    /** Opens the Agent's own window, or fronts it. */
    open: (): Promise<void> => ipcRenderer.invoke("agent.open"),
    /** Closes it: `dock` puts the Agent back in the main window, else its chat has ended. */
    close: (dock: boolean): Promise<void> => ipcRenderer.invoke("agent.close", dock),
    /** Calls `back` as that window closes, with whether the Agent docks; the returned function stops it. */
    on: (back: (docked: boolean) => void) => {
      const listener = (_e: IpcRendererEvent, docked: boolean) => back(docked);
      ipcRenderer.on("agent.back", listener);
      return () => void ipcRenderer.off("agent.back", listener);
    },
    /** Calls `back` when the link sheet asks the Agent out into its own window; the returned function stops it. */
    out: (back: () => void) => {
      const listener = () => back();
      ipcRenderer.on("agent.out", listener);
      return () => void ipcRenderer.off("agent.out", listener);
    },
    /** The main page says where it can take the Agent (`"desk"` or `null`). */
    docks: (at: "desk" | null): Promise<void> => ipcRenderer.invoke("agent.docks", at),
    /** Calls `heard` with where the main page can take the Agent, now and on each change; the returned function stops it. */
    canDock: (heard: (at: "desk" | null) => void) => {
      const listener = (_e: IpcRendererEvent, at: "desk" | null) => heard(at);
      ipcRenderer.on("agent.docks", listener);
      void ipcRenderer.invoke("agent.canDock").then((at: "desk" | null) => heard(at));
      return () => void ipcRenderer.off("agent.docks", listener);
    },
    /** Opens or fronts the Agent window and hands it `ask` to start. */
    ask: (ask: ChatAsk): Promise<void> => ipcRenderer.invoke("agent.ask", ask),
    /** Calls `heard` with any pending ask now and on each later `agent.ask`; the returned function stops it. */
    asked: (heard: (ask: ChatAsk) => void) => {
      let stopped = false;
      const pull = () => {
        void ipcRenderer.invoke("agent.asked").then((ask: ChatAsk | null) => {
          if (!stopped && ask !== null) heard(ask);
        });
      };
      ipcRenderer.on("agent.ask", pull);
      pull();
      return () => {
        stopped = true;
        ipcRenderer.off("agent.ask", pull);
      };
    },
  },
  monitor: {
    /** Opens the pane's mini-monitor, or fronts it; why not, else null. */
    open: (ask: MonitorAsk): Promise<string | null> => ipcRenderer.invoke("monitor.open", ask),
    /** Keeps the pane's mini-monitor above other windows, or lets it under them. */
    setOnTop: (pane: number, onTop: boolean): Promise<void> => ipcRenderer.invoke("monitor.setOnTop", pane, onTop),
  },
  sheet: {
    /** Opens the link sheet over the page's pane; a second ask replaces it. Answers nothing: a failed open is a close. */
    open: (ask: { form: string; target?: string; again?: true }): Promise<void> => ipcRenderer.invoke("sheet.open", ask),
    /** The pane's padding box in CSS px; null hides the view. */
    place: (rect: Rect | null): Promise<void> => ipcRenderer.invoke("sheet.place", rect),
    close: (): Promise<void> => ipcRenderer.invoke("sheet.close"),
    /** Calls `heard(false)` as the view closes; the returned function stops it. */
    on: (heard: (open: boolean) => void) => {
      const listener = (_e: IpcRendererEvent, open: boolean) => heard(open);
      ipcRenderer.on("sheet", listener);
      return () => void ipcRenderer.off("sheet", listener);
    },
  },
  cue: {
    /** Calls `play` with each cue to sound; the returned function stops it. */
    on: (play: (cue: Cue) => void) => {
      const listener = (_e: IpcRendererEvent, cue: Cue) => play(cue);
      ipcRenderer.on("cue", listener);
      return () => void ipcRenderer.off("cue", listener);
    },
    /** The page's own act refused, which the kernel frames nothing of. */
    refused: (): Promise<void> => ipcRenderer.invoke("cue.refused"),
  },
});
