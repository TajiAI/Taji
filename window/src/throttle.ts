type Contents = {
  setBackgroundThrottling(allowed: boolean): void;
  on(event: "audio-state-changed", listener: (e: { audible: boolean }) => void): unknown;
};

/** A hidden page is throttled, so an idle one costs no energy, except while it sounds (a spoken reply or cue plays on with the window behind)
 *  or is `awake`, as the returned function says: a throttled one paints no frame, so a capture of it would never come. */
export function throttled(contents: Contents): (awake: boolean) => void {
  const now = { audible: false, awake: false };
  const say = (is: Partial<typeof now>) => {
    Object.assign(now, is);
    contents.setBackgroundThrottling(!now.audible && !now.awake);
  };
  contents.on("audio-state-changed", ({ audible }) => say({ audible }));
  return (awake) => say({ awake });
}
