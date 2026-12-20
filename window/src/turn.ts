/** `load`, one at a time: each waits for the one before to settle, failed or not. Electron ends a `loadURL` on the page's next main-frame failure whatever URL it names, so a page begun while another still loads ends on that one's `ERR_ABORTED (-3)`. */
export function inTurn(load: (url: string) => Promise<unknown>) {
  let last: Promise<unknown> = Promise.resolve();
  return (url: string) => {
    const mine = last.then(() => load(url));
    last = mine.catch(() => {});
    return mine;
  };
}
