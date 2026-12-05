// A pane's signals outside React: `camera` fires on a frame that moved the
// camera (pan, zoom), `cursor` on every frame, the pane's `stroke` on each move
// of a drawing gesture. Only what draws something listens, so none renders a pane.
import { useSyncExternalStore, type ReactNode } from "react";

export type Signal = { subscribe: (hear: () => void) => () => void; version: () => number; fire: () => void };

export function signal(): Signal {
  let n = 0;
  const heard = new Set<() => void>();
  return {
    subscribe: (hear) => {
      heard.add(hear);
      return () => heard.delete(hear);
    },
    version: () => n,
    fire: () => {
      n++;
      for (const hear of heard) hear();
    },
  };
}

const idle = () => () => {};

/** Re-renders the caller on each of `heard`'s fires while `on`; a server render reads it once. */
export function useSignal(heard: Signal, on: boolean): void {
  useSyncExternalStore(on ? heard.subscribe : idle, heard.version, heard.version);
}

/** `children` re-rendered on each of `heard`'s fires while `on`, without the pane. */
export function OnSignal({ signal: heard, on, children }: { signal: Signal; on: boolean; children: () => ReactNode }) {
  useSignal(heard, on);
  return children();
}

/** Re-renders the caller on each of `camera`'s frames while `on`: a mark placed in React that moves with the camera. */
export const useCamera = useSignal;

/** `children` re-rendered on each of `camera`'s frames while `on`, without the pane. */
export function OnCamera({ camera, on, children }: { camera: Signal; on: boolean; children: () => ReactNode }) {
  useCamera(camera, on);
  return children();
}
