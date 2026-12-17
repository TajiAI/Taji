// The page's `/ws/market` for the state tests: auth answered `hello`, every
// later message kept in `sent`. One class for a test file, since the page holds
// one socket (`market.ts`) whichever test opens it first; each file has its own
// (`bun test --parallel`, package.json), so one that closes it for good (4401)
// leaves the next file a live one. `install` before each test, so a reconnect
// opens this class whatever the file put in `WebSocket`.
export type Ask = {
  type: string;
  id: string;
  product?: string;
  symbols?: string[];
  timeframe?: string;
  from?: number;
  adjustment?: string;
  session?: string;
  ticks?: number;
  expiry?: string;
  strike_min?: string;
  strike_max?: string;
  provider?: string;
  query?: string;
  accounts?: string[];
  chart?: string;
};

export class Fake {
  binaryType = "blob";
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  private seq = 0;
  constructor(readonly url: string) {
    sockets.push(this);
    queueMicrotask(() => this.onopen?.());
  }
  send(text: string) {
    const ask = JSON.parse(text) as Ask;
    if (ask.type === "auth") this.frame({ type: "hello" });
    else sent.push(ask);
  }
  close() {}
  frame(header: object, arrow: Uint8Array = new Uint8Array()) {
    const json = new TextEncoder().encode(JSON.stringify({ ...header, seq: this.seq++ }));
    const out = new Uint8Array(4 + json.length + arrow.length);
    new DataView(out.buffer).setUint32(0, json.length, true);
    out.set(json, 4);
    out.set(arrow, 4 + json.length);
    this.onmessage?.({ data: out.buffer });
  }
}
export const sockets: Fake[] = [];
export const sent: Ask[] = [];
export const live = () => sockets.at(-1)!;
export const install = () => Object.assign(globalThis, { WebSocket: Fake, location: { host: "127.0.0.1:7891" } });
install();
