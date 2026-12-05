type Contents = {
  setBackgroundThrottling(allowed: boolean): void;
  on(event: "audio-state-changed", listener: (e: { audible: boolean }) => void): unknown;
};

/** A hidden page is throttled except while it sounds: a spoken reply or cue plays on with the window behind, and an idle one costs no energy. */
export function unthrottledWhileAudible(contents: Contents) {
  contents.on("audio-state-changed", ({ audible }) => contents.setBackgroundThrottling(!audible));
}
