// `Framed` in a DOM over a fake frame: the props the host hands it as it mounts.
import { expect, test } from "bun:test";
import { setProviders } from "@taji/kit/link/forms";
import { holdWire, mountIn, registerDom } from "@taji/kit/test/dom";

registerDom();
holdWire();
const { act, useLayoutEffect, useMemo, useState } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("../state/store");
const { API, connect } = await import("./channel");
const { Framed } = await import("./host");

/** A port whose peer hears each message before the post returns, so a test says between which two effects it lands. */
class Port {
  peer!: Port;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  postMessage(data: unknown) {
    this.peer.onmessage?.({ data });
  }
  close() {}
}
class Joined {
  port1 = new Port();
  port2 = new Port();
  constructor() {
    this.port1.peer = this.port2;
    this.port2.peer = this.port1;
  }
}

test("props that change as the frame says hello are handed to it once, with the provider names held and the tapes of its reads, handed again as they change", async () => {
  const real = globalThis.MessageChannel;
  const providers = [{ id: "acme", name: "Acme Data" }];
  // As the `plugins` node carries it: a mark's address on a phone holds the frame's key.
  const rows = (name = "Acme Data") => [{ id: "acme", name, free: true, mark: { src: "/plugin/acme/mark?k=1", optical: null } }];
  setProviders(rows());
  const tape = (product: string, spans: string[]) => ({ product, shape: "marks", spans });
  queryClient.setQueryData(["read", "plugins"], [{ id: "acme", products: [tape("acme.prints", ["live"]), tape("acme.kept", ["live", "history"]), tape("acme.unread", ["live"])] }]);
  const tapes = ["acme.prints"];
  Object.assign(globalThis, { MessageChannel: Joined });
  try {
    const offer = { id: "p", panes: ["p.pane"], items: [] };
    const grant = { name: "P", verbs: [], claims: [], reads: ["acme.prints", "acme.kept"], offer, written: false, trades: false };
    const told: [string, unknown][] = [];
    let hello = () => {};
    // A parent's layout effect runs once the change is drawn and before the frame's own effects.
    const Host = ({ n }: { n: number }) => {
      useLayoutEffect(() => void (n === 2 && hello()), [n]);
      return <Framed src="/plugin/p/frame" plugin="p" region="panes" id="p.pane" props={useMemo(() => ({ n }), [n])} grant={grant} seat="1" />;
    };
    let draw!: (n: number) => void;
    const Page = () => {
      const [n, set] = useState(1);
      draw = set;
      return (
        <QueryClientProvider client={queryClient}>
          <Host n={n} />
        </QueryClientProvider>
      );
    };
    const page = await mountIn(<Page />);
    const frame = page.querySelector("iframe")!;
    let port!: MessagePort;
    Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
    await act(async () => frame.dispatchEvent(new Event("load")));
    const host = connect(port, { mount: (_region: string, _id: string, props: unknown) => void told.push(["mount", props]), props: (props: unknown) => void told.push(["props", props]), ping: () => {} });
    hello = () => void host.call("hello", { api: API, offer });
    await act(async () => draw(2));
    expect(told).toEqual([["mount", { n: 2, providers, tapes }]]);
    await act(async () => draw(3));
    expect(told.slice(1)).toEqual([["props", { n: 3, providers, tapes }]]);
    await act(async () => setProviders(rows()));
    expect(told).toHaveLength(2);
    await act(async () => setProviders(rows("Acme")));
    expect(told.slice(2)).toEqual([["props", { n: 3, providers: [{ id: "acme", name: "Acme" }], tapes }]]);
  } finally {
    await act(async () => setProviders([]));
    Object.assign(globalThis, { MessageChannel: real });
  }
});
